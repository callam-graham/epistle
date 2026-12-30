//! Blocking API. Call on a worker thread on all platforms.
use epistle_protocol::{Command, Delta, Inbox, Resume};
use redb::{Database, ReadableDatabase, TableDefinition};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

type Error = Box<dyn std::error::Error + Send + Sync>;
const TABLE: TableDefinition<&str, &[u8]> = TableDefinition::new("account");
#[derive(Default, Serialize, Deserialize)]
struct Cache {
    cursor: u64,
    inbox: Inbox,
    queue: Vec<Value>,
    failed: Vec<Value>,
}
impl Cache {
    fn save(&self, db: &Database) -> Result<(), Error> {
        let bytes = serde_json::to_vec(self)?;
        let tx = db.begin_write()?;
        tx.open_table(TABLE)?.insert("state", bytes.as_slice())?;
        tx.commit()?;
        Ok(())
    }
    fn load(db: &Database) -> Result<Self, Error> {
        let tx = db.begin_read()?;
        let table = match tx.open_table(TABLE) {
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Self::default()),
            other => other?,
        };
        let Some(raw) = table.get("state")? else {
            return Ok(Self::default());
        };
        Ok(serde_json::from_slice(raw.value())?)
    }
    fn resume(&self) -> Resume {
        Resume {
            cursor: self.cursor,
            last: self
                .inbox
                .chats
                .iter()
                .map(|c| (c.id, c.messages.last().map_or(0, |m| m.id)))
                .collect(),
        }
    }
    fn merge(&mut self, d: Delta) {
        self.inbox.invitations = d.invitations;
        self.inbox.simulated = d.simulated;
        self.inbox.user = d.user;
        self.inbox.chats.retain(|c| d.visible.contains(&c.id));
        // Never replay rejected writes after a later re-invitation.
        self.failed.retain(|item| {
            item["chat"]
                .as_u64()
                .is_some_and(|id| d.visible.contains(&id))
        });
        for mut page in d.changed {
            if let Some(old) = self.inbox.chats.iter_mut().find(|c| c.id == page.id) {
                let floor = page
                    .access
                    .since
                    .get(&self.inbox.user)
                    .copied()
                    .unwrap_or(0);
                old.messages.retain(|m| m.id > floor);
                for m in &mut old.messages {
                    if let Some(updated) = d.patches.iter().find(|p| p.id == m.id) {
                        *m = updated.clone();
                    }
                    if d.deleted.contains(&m.id) {
                        m.body.clear()
                    }
                    if m.reply_to.is_some_and(|id| id <= floor) {
                        m.reply_to = None
                    }
                }
                old.messages.append(&mut page.messages);
                page.messages = std::mem::take(&mut old.messages);
                *old = page;
            } else {
                self.inbox.chats.push(page)
            }
        }
        self.inbox.chats.sort_by_key(|c| c.id);
        if !d.more {
            self.cursor = d.cursor
        }
    }
}

#[derive(Clone)]
pub struct Session {
    media_root: std::path::PathBuf,
    http: Client,
    url: String,
    token: String,
    db: Arc<Database>,
    lock: Arc<Mutex<Instant>>,
    dirty: Arc<AtomicBool>,
}
impl Session {
    pub fn cached_user(&self) -> Result<String, Error> {
        let user = Cache::load(&self.db)?.inbox.user;
        if user.is_empty() {
            return Err("Sync before creating a room".into());
        }
        Ok(user)
    }
    pub fn pair(server: &str, code: &str) -> Result<String, String> {
        let client = Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        let response = client
            .post(format!("{}/v2/pair", server.trim_end_matches('/')))
            .json(&serde_json::json!({"code":code.trim()}))
            .send()
            .map_err(|_| "Could not reach the server. Check the address and connection.")?;
        if !response.status().is_success() {
            return Err("Pairing failed. Check the address and use a fresh code.".into());
        }
        response
            .json::<Value>()
            .ok()
            .and_then(|v| v["token"].as_str().map(str::to_owned))
            .filter(|t| !t.is_empty())
            .ok_or("Missing device token".into())
    }

    pub fn preferences<T: serde::de::DeserializeOwned + Default>(&self) -> Result<T, Error> {
        let tx = self.db.begin_read()?;
        let table = match tx.open_table(TABLE) {
            Err(redb::TableError::TableDoesNotExist(_)) => return Ok(T::default()),
            other => other?,
        };
        match table.get("desktop")? {
            Some(raw) => Ok(serde_json::from_slice(raw.value())?),
            None => Ok(T::default()),
        }
    }
    pub fn save_preferences(&self, value: &impl Serialize) -> Result<(), Error> {
        let tx = self.db.begin_write()?;
        tx.open_table(TABLE)?
            .insert("desktop", serde_json::to_vec(value)?.as_slice())?;
        tx.commit()?;
        Ok(())
    }

    pub fn open(server: String, token: String, root: &Path) -> Result<Self, Error> {
        Self::open_with_live(server, token, root, true)
    }
    /// Commit both notification actions before scheduling network work. A
    /// broadcast receiver must be able to finish even when the VPN is down.
    pub fn queue_notification(
        &self,
        chat: u64,
        through: u64,
        reply: Option<String>,
    ) -> Result<(), Error> {
        let _lock = self.lock.lock().map_err(|_| "sync interrupted")?;
        let mut cache = Cache::load(&self.db)?;
        let target = cache
            .inbox
            .chats
            .iter()
            .find(|c| c.id == chat && !c.archived && !c.kind.assistant())
            .ok_or("conversation unavailable")?;
        if !target.messages.iter().any(|m| {
            m.id == through
                && m.author != "Wheatley"
                && m.author != cache.inbox.user
                && !m.body.is_empty()
        }) {
            return Err("message unavailable".into());
        }
        if let Some(body) = reply {
            if body.trim().is_empty() || body.len() > 16384 {
                return Err("invalid reply".into());
            }
            let mut item = serde_json::to_value(Command::Send {
                chat,
                body,
                reply_to: Some(through),
            })?;
            item["request_id"] = Uuid::new_v4().to_string().into();
            cache.queue.push(item);
        }
        cache
            .queue
            .push(serde_json::to_value(Command::Read { chat, through })?);
        cache.save(&self.db)?;
        self.dirty.store(true, Ordering::Release);
        Ok(())
    }
    pub fn register_push(&self, endpoint: &str) -> Result<(), String> {
        self.post("push", &serde_json::json!({"endpoint":endpoint}))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
    pub fn open_with_live(
        server: String,
        token: String,
        root: &Path,
        live: bool,
    ) -> Result<Self, Error> {
        let url = server.trim_end_matches('/').to_string();
        let token = token.trim().to_string();
        if token.is_empty() {
            return Err("empty token".into());
        }
        let http = Client::builder()
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        std::fs::create_dir_all(root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let name = format!("{:x}.redb", Sha256::digest(format!("{url}\0{token}")));
            let file = std::fs::File::options()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(root.join(&name))?;
            let db = Arc::new(Database::builder().create_file(file)?);
            let dirty = Arc::new(AtomicBool::new(true));
            if live {
                live::listen(&url, &token, Arc::downgrade(&dirty));
            }
            Ok(Self {
                media_root: root.join(format!("{name}.media")),
                http,
                url,
                token,
                db,
                dirty,
                lock: Arc::new(Mutex::new(Instant::now())),
            })
        }
    }
    pub fn needs_sync(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
            || self
                .lock
                .try_lock()
                .is_ok_and(|time| time.elapsed() > Duration::from_secs(15))
    }
    pub fn request(&self, cmd: &Command) -> Result<Inbox, String> {
        self.run(cmd).map_err(|e| e.to_string())
    }
    fn post(
        &self,
        path: &str,
        v: &impl Serialize,
    ) -> Result<reqwest::blocking::Response, reqwest::Error> {
        self.http
            .post(format!("{}/v2/{path}", self.url))
            .bearer_auth(&self.token)
            .json(v)
            .send()?
            .error_for_status()
    }
    fn refresh(&self, c: &mut Cache) -> Result<(), Error> {
        loop {
            let d = self.post("sync", &c.resume())?.json::<Delta>()?;
            if !c.inbox.user.is_empty() && c.inbox.user != d.user {
                return Err("account changed".into());
            }
            // A re-invitation may grant older history. Restart that chat's page
            // sequence instead of leaving a gap before the cached messages.
            let expanded = d.changed.iter().any(|page| {
                c.inbox.chats.iter().any(|old| {
                    old.id == page.id
                        && old.access.since.get(&d.user).copied().unwrap_or(0)
                            > page.access.since.get(&d.user).copied().unwrap_or(0)
                })
            });
            if (d.reset && c.cursor != 0) || expanded {
                c.cursor = 0;
                c.inbox = Inbox::default();
                continue;
            }

            let more = d.more;
            c.merge(d);
            if !more {
                break;
            }
        }
        Ok(())
    }
    fn run(&self, cmd: &Command) -> Result<Inbox, Error> {
        let mut time = self.lock.lock().map_err(|_| "sync interrupted")?;
        self.dirty.store(false, Ordering::Release);
        let mut c = Cache::load(&self.db)?;
        if let Command::Send { body, .. } = cmd
            && (body.trim().is_empty() || body.len() > 16384)
        {
            return Err("Message must contain 1–16384 bytes".into());
        }
        let queued = matches!(
            cmd,
            Command::Send { .. } | Command::Read { .. } | Command::Retry
        );
        if matches!(cmd, Command::Retry) {
            c.queue.append(&mut c.failed)
        } else if queued {
            let mut item = serde_json::to_value(cmd)?;
            item["request_id"] = Uuid::new_v4().to_string().into();
            c.queue.push(item);
        }
        if queued {
            c.save(&self.db)?
        }
        let result = (|| -> Result<(), Error> {
            if !queued && !matches!(cmd, Command::Sync) {
                let response = self.post("chat", cmd)?;
                if matches!(cmd, Command::Create { .. }) {
                    c.inbox.created = response.json::<Value>()?["id"].as_u64();
                }
            }
            while let Some(item) = c.queue.first() {
                match self.post("chat", item) {
                    Ok(_) => {
                        c.queue.remove(0);
                    }
                    Err(e)
                        if e.status()
                            .is_some_and(|s| matches!(s.as_u16(), 400 | 403 | 409 | 413 | 422)) =>
                    {
                        c.failed.push(c.queue.remove(0))
                    }
                    Err(e) => return Err(e.into()),
                }
                c.save(&self.db)?;
            }
            self.refresh(&mut c)
        })();
        *time = Instant::now();
        c.inbox.offline = false;
        if let Err(e) = result {
            if let Some(http) = e.downcast_ref::<reqwest::Error>() {
                if http.status().is_some_and(|s| s.as_u16() == 401) {
                    Cache::default().save(&self.db)?;
                    self.trim_media(&Inbox::default());
                    return Err("Device unauthorized".into());
                }
                if (http.is_connect()
                    || http.is_timeout()
                    || http.is_request()
                    || http.status().is_some_and(|s| s.is_server_error()))
                    && (queued || matches!(cmd, Command::Sync))
                    && !c.inbox.user.is_empty()
                {
                    c = Cache::load(&self.db)?;
                    c.inbox.offline = true;
                } else {
                    return Err(e);
                }
            } else {
                return Err(e);
            }
        }
        self.trim_media(&c.inbox);
        c.inbox.pending = c.queue.len();
        c.inbox.failed = c.failed.len();
        c.save(&self.db)?;
        Ok(c.inbox)
    }
}
mod live;
mod media;
