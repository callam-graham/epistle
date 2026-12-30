use epistle_protocol::{Chat, Command, Kind};
use epistle_server::{Store, devices::digest};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use surrealdb::{Surreal, engine::local::Db};

type Error = Box<dyn std::error::Error + Send + Sync>;
#[derive(Serialize, Deserialize)]
struct Event {
    sequence: u64,
    chat: u64,
    next: u64,
    receipt: Option<(String, String, u64)>,
}
pub struct State {
    pub store: Store,
    pub events: Vec<u64>,
    pub(super) receipts: HashMap<String, (String, u64)>,
}
impl State {
    pub async fn open(db: &Surreal<Db>) -> Result<Self, Error> {
        for table in ["state", "conversation", "journal"] {
            db.query(format!("DEFINE TABLE IF NOT EXISTS {table} SCHEMALESS"))
                .await?
                .check()?;
        }
        let rows: Vec<String> = db
            .query("SELECT VALUE payload FROM journal")
            .await?
            .check()?
            .take(0)?;
        let mut events = rows
            .into_iter()
            .map(|s| serde_json::from_str::<Event>(&s))
            .collect::<Result<Vec<_>, _>>()?;
        events.sort_by_key(|e| e.sequence);
        let mut state = Self {
            store: Store::default(),
            events: vec![],
            receipts: HashMap::new(),
        };
        if events.is_empty() {
            let old: Vec<String> = db
                .query("SELECT VALUE payload FROM state")
                .await?
                .check()?
                .take(0)?;
            if let Some(raw) = old.first() {
                state.store = serde_json::from_str(raw)?;
                for c in &mut state.store.chats {
                    c.access.public = c.kind == Kind::Room && c.members.is_empty();
                    // v1 sorted membership and never recorded the creator.
                    // Do not silently give one participant control of the others.
                    if c.members.len() == 1 {
                        c.access.owner = c.members[0].clone();
                    }
                }
            } else {
                state.store.apply(
                    "",
                    Command::Create {
                        kind: Kind::Room,
                        title: "General".into(),
                        members: vec![],
                    },
                    0,
                )?;
            }
            // Atomically replace the legacy record. All values are bound, only numeric IDs enter SQL.
            let mut sql = String::from("BEGIN TRANSACTION; DELETE state:main;");
            for c in &state.store.chats {
                sql += &format!("UPSERT conversation:{} SET payload=$c{};", c.id, c.id)
            }
            sql += "CREATE journal:1 SET payload=$entry; COMMIT TRANSACTION;";
            let event = Event {
                sequence: 1,
                chat: 0,
                next: state.store.next,
                receipt: None,
            };
            let mut query = db
                .query(sql)
                .bind(("entry", serde_json::to_string(&event)?));
            for c in &state.store.chats {
                query = query.bind((format!("c{}", c.id), serde_json::to_string(c)?))
            }
            query.await?.check()?;
            events.push(event);
        } else {
            let rows: Vec<String> = db
                .query("SELECT VALUE payload FROM conversation")
                .await?
                .check()?
                .take(0)?;
            state.store.chats = rows
                .iter()
                .map(|s| serde_json::from_str::<Chat>(s))
                .collect::<Result<_, _>>()?;
            state.store.chats.sort_by_key(|c| c.id);
        }
        for e in events {
            if e.sequence != state.events.len() as u64 + 1 {
                return Err("journal gap".into());
            }
            state.store.next = e.next;
            state.events.push(e.chat);
            if let Some((key, hash, id)) = e.receipt {
                state.receipts.insert(key, (hash, id));
            }
        }
        Ok(state)
    }
    pub async fn commit(
        &mut self,
        db: &Surreal<Db>,
        user: &str,
        cmd: Command,
        key: Option<String>,
    ) -> Result<u64, axum::http::StatusCode> {
        use axum::http::StatusCode as Code;
        if matches!(
            cmd,
            Command::Create {
                kind: Kind::Assistant,
                ..
            }
        ) && let Some(dm) = self
            .store
            .chats
            .iter()
            .find(|c| c.kind == Kind::Assistant && c.visible(user))
        {
            return Ok(dm.id);
        }
        let target = cmd.target();
        let hash = digest(&serde_json::to_string(&cmd).unwrap());
        if let Some((previous, id)) = key.as_ref().and_then(|k| self.receipts.get(k)) {
            if !self
                .store
                .chats
                .iter()
                .any(|c| Some(c.id) == target && c.visible(user))
            {
                return Err(Code::FORBIDDEN);
            }
            return if previous == &hash {
                Ok(*id)
            } else {
                Err(Code::CONFLICT)
            };
        }
        let mut next = Store {
            next: self.store.next,
            chats: self
                .store
                .chats
                .iter()
                .filter(|c| Some(c.id) == target)
                .cloned()
                .collect(),
        };
        let patch = match &cmd {
            Command::Edit { message, .. }
            | Command::React { message, .. }
            | Command::DeleteMessage { message, .. } => Some(*message),
            _ => None,
        };
        next.apply(user, cmd, epistle_server::devices::now())
            .map_err(|_| Code::BAD_REQUEST)?;
        if let Some(id) = patch
            && let Some(m) = next.chats[0].messages.iter_mut().find(|m| m.id == id)
        {
            m.rich.revision = self.events.len() as u64 + 1;
        }
        let chat = target.unwrap_or(next.next);
        self.persist(db, next, chat, key.map(|k| (k, hash))).await
    }
    pub async fn persist(
        &mut self,
        db: &Surreal<Db>,
        next: Store,
        chat: u64,
        receipt: Option<(String, String)>,
    ) -> Result<u64, axum::http::StatusCode> {
        use axum::http::StatusCode as Code;
        let sequence = self.events.len() as u64 + 1;
        let event = Event {
            sequence,
            chat,
            next: next.next,
            receipt: receipt.map(|(k, hash)| (k, hash, next.next)),
        };
        let update = if next.chats.is_empty() {
            format!("DELETE conversation:{chat}")
        } else {
            format!("UPSERT conversation:{chat} SET payload=$data")
        };
        let sql = format!(
            "BEGIN TRANSACTION; {update}; CREATE journal:{sequence} SET payload=$entry; COMMIT TRANSACTION;"
        );
        db.query(sql)
            .bind(("data", serde_json::to_string(&next.chats.first()).unwrap()))
            .bind(("entry", serde_json::to_string(&event).unwrap()))
            .await
            .and_then(|r| r.check())
            .map_err(|e| {
                eprintln!("commit failed: {e}");
                Code::INTERNAL_SERVER_ERROR
            })?;
        self.store.next = next.next;
        self.store.chats.retain(|c| c.id != chat);
        self.store.chats.extend(next.chats);
        self.store.chats.sort_by_key(|c| c.id);
        self.events.push(chat);
        if let Some((k, h, id)) = event.receipt {
            self.receipts.insert(k, (h, id));
        }
        Ok(next.next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use surrealdb::engine::local::SurrealKv;
    #[tokio::test]
    async fn migrate_snapshot() -> Result<(), Error> {
        let path = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let db = Surreal::new::<SurrealKv>(&path).await?;
        db.use_ns("test").use_db("chat").await?;
        db.query("DEFINE TABLE state SCHEMALESS; CREATE state:main SET payload=$raw")
            .bind(("raw", include_str!("../../../tests/fixtures/v1.json")))
            .await?
            .check()?;
        for _ in 0..2 {
            let state = State::open(&db).await?;
            assert_eq!(state.store.next, 8);
            let inbox = state.store.inbox("Alice");
            assert_eq!(inbox.chats[1].messages[1].reply_to, Some(3));
            assert_eq!(inbox.chats[1].read["Alice"], 4);
            assert!(inbox.chats[2].archived);
            assert_eq!(state.store.inbox("Bob").chats.len(), 2);
            assert_eq!(state.store.inbox("Eve").chats.len(), 1);
        }
        drop(db);
        std::fs::remove_dir_all(path)?;
        Ok(())
    }
}
