mod assistant;
mod media;
mod push;
mod storage;
use axum::{
    Json, Router,
    extract::{State, WebSocketUpgrade, ws::Message},
    http::{HeaderMap, StatusCode as Code},
    response::Response,
    routing::{get, post},
};
use epistle_protocol::{Command, Delta, Inbox, Resume};
use epistle_server::devices::{Registry, digest, now};
use serde_json::{Value, json};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use surrealdb::{
    Surreal,
    engine::local::{Db, SurrealKv},
};
use tokio::sync::{Mutex, watch};
struct Server {
    uploads: Mutex<()>,
    simulated: bool,
    push: Option<push::Push>,
    root: PathBuf,
    db: Surreal<Db>,
    data: Mutex<storage::State>,
    changes: watch::Sender<()>,
}
type Shared = Arc<Server>;
impl Server {
    fn identity(&self, h: &HeaderMap) -> Result<(String, String), Code> {
        let id = digest(
            h.get("authorization")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("Bearer "))
                .ok_or(Code::UNAUTHORIZED)?,
        );
        let user = Registry::load(&self.root)
            .map_err(|_| Code::SERVICE_UNAVAILABLE)?
            .devices
            .remove(&id)
            .ok_or(Code::UNAUTHORIZED)?;
        Ok((id, user))
    }
}
async fn pair(State(s): State<Shared>, Json(v): Json<Value>) -> Result<Json<Value>, Code> {
    let code = v["code"].as_str().ok_or(Code::BAD_REQUEST)?;
    Registry::update(&s.root, |r| r.redeem(code))
        .map(|token| Json(json!({"token":token})))
        .map_err(|_| Code::UNAUTHORIZED)
}
async fn sync(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(r): Json<Resume>,
) -> Result<Json<Delta>, Code> {
    let data = s.data.lock().await;
    let (_, user) = s.identity(&h)?;
    let mut delta = data.store.delta(&user, r, &data.events);
    delta.simulated = s.simulated;
    Ok(Json(delta))
}
async fn write(
    s: Shared,
    h: HeaderMap,
    cmd: Command,
    request: Option<String>,
) -> Result<(u64, String), Code> {
    // Run through publication even when the caller drops its HTTP connection.
    tokio::spawn(async move {
        let mut data = s.data.lock().await;
        let (device, user) = s.identity(&h)?;
        let registry = Registry::load(&s.root).map_err(|_| Code::SERVICE_UNAVAILABLE)?;
        match &cmd {
            Command::Invite { user, .. } if !registry.users.contains(user) => {
                return Err(Code::BAD_REQUEST);
            }
            Command::Create { members, .. }
                if members.iter().any(|u| !registry.users.contains(u)) =>
            {
                return Err(Code::BAD_REQUEST);
            }
            _ => (),
        }
        let key = request.map(|id| format!("{device}:{id}"));
        let sent = if let Command::Send { chat, .. } = &cmd {
            Some(*chat)
        } else {
            None
        };
        let intro = if let Command::Wheatley {
            chat,
            mode: epistle_protocol::Mode::Proactive,
        } = &cmd
        {
            Some(*chat)
        } else {
            None
        };
        let before = data.events.len();
        let id = data.commit(&s.db, &user, cmd, key).await?;
        if data.events.len() != before
            && let Some(push) = &s.push
            && let Some(chat) = sent
            && let Some(c) = data.store.chats.iter().find(|c| c.id == chat)
        {
            push.notify(&registry, c, &user);
        }
        if data.events.len() != before
            && let Some(chat) = sent.or(intro)
        {
            assistant::schedule(s.clone(), chat, intro.is_some(), &data);
        }
        s.changes.send_replace(());
        Ok((id, user))
    })
    .await
    .map_err(|_| Code::INTERNAL_SERVER_ERROR)?
}
async fn v2(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> Result<Json<Value>, Code> {
    let cmd: Command = serde_json::from_value(v.clone()).map_err(|_| Code::BAD_REQUEST)?;
    if matches!(cmd, Command::Sync | Command::Retry) {
        return Err(Code::BAD_REQUEST);
    }
    let request = if matches!(cmd, Command::Send { .. }) {
        Some(
            v["request_id"]
                .as_str()
                .filter(|x| !x.is_empty() && x.len() <= 128)
                .ok_or(Code::BAD_REQUEST)?
                .to_string(),
        )
    } else {
        None
    };
    let (id, _) = write(s, h, cmd, request).await?;
    Ok(Json(json!({"id":id})))
}
async fn chat(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(cmd): Json<Command>,
) -> Result<Json<Inbox>, Code> {
    if !matches!(cmd, Command::Sync) {
        write(s.clone(), h.clone(), cmd, None).await?;
    }
    let data = s.data.lock().await;
    let (_, user) = s.identity(&h)?;
    let mut inbox = data.store.inbox(&user);
    inbox.simulated = s.simulated;
    Ok(Json(inbox))
}
async fn live(
    State(s): State<Shared>,
    h: HeaderMap,
    uri: axum::http::Uri,
    ws: WebSocketUpgrade,
) -> Result<Response, Code> {
    let (_, user) = s.identity(&h)?;
    let v2 = uri.path() == "/v2/live";
    Ok(ws.on_upgrade(move |socket| stream(socket, s, h, user, v2)))
}

async fn stream(
    mut socket: axum::extract::ws::WebSocket,
    s: Shared,
    h: HeaderMap,
    user: String,
    v2: bool,
) {
    let mut changes = s.changes.subscribe();
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(1));
    let mut visible = Vec::new();
    let mut cursor = 0;
    loop {
        let value = {
            let data = s.data.lock().await;
            if s.identity(&h).is_err() {
                break;
            }
            let current = data
                .store
                .chats
                .iter()
                .filter(|c| c.visible(&user) || c.access.invitations.contains_key(&user))
                .map(|c| c.id)
                .collect::<Vec<_>>();
            let changed = cursor == 0
                || current != visible
                || data.events[cursor..].iter().any(|id| current.contains(id));
            cursor = data.events.len();
            visible = current;
            changed.then(|| {
                if v2 {
                    "sync".to_string()
                } else {
                    serde_json::to_string(&data.store.inbox(&user)).unwrap()
                }
            })
        };
        if let Some(value) = value {
            if socket.send(Message::Text(value.into())).await.is_err() {
                return;
            }
        }
        loop {
            tokio::select! {
                _=changes.changed()=>break,
                _=timer.tick()=>if s.identity(&h).is_err(){break},
                msg=socket.recv()=>if !matches!(msg,Some(Ok(Message::Ping(_)|Message::Pong(_)))){return},
            }
        }
    }
    let _ = socket.send(Message::Close(None)).await;
}
async fn shutdown() {
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    tokio::select! {_=term.recv()=>(),_=tokio::signal::ctrl_c()=>()}
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let args: Vec<_> = std::env::args().collect();
    let arg = |name: &str| {
        args.windows(2)
            .find(|a| a[0] == name)
            .map(|a| a[1].as_str())
            .ok_or("usage: epistle-server --data DIR --devices FILE --listen unix:PATH|IP:PORT")
    };

    let root = PathBuf::from(arg("--data")?);
    if !root.join("devices.json.v2").exists() {
        let devices: HashMap<String, String> =
            serde_json::from_slice(&std::fs::read(arg("--devices")?)?)?;
        Registry::update(&root, |r| {
            for (token, user) in devices {
                if token.len() < 32 || user.trim().is_empty() {
                    return Err(std::io::Error::other("invalid device"));
                }
                r.users.insert(user.clone());
                r.devices.insert(digest(&token), user);
            }
            Ok(())
        })?;
    }
    if Registry::load(&root)?
        .users
        .iter()
        .any(|u| u.trim().eq_ignore_ascii_case(epistle_wheatley::ACCOUNT))
    {
        return Err(
            "Wheatley is a reserved account. Rename the conflicting account before starting."
                .into(),
        );
    }
    std::fs::create_dir_all(root.join("media"))?;
    let db = Surreal::new::<SurrealKv>(root.join("database")).await?;
    db.use_ns("epistle").use_db("chat").await?;
    let data = Mutex::new(storage::State::open(&db).await?);
    let state = Arc::new(Server {
        uploads: Default::default(),
        simulated: args.iter().any(|v| v == "--fake-wheatley"),
        push: arg("--push-base").ok().map(push::Push::new).transpose()?,
        root,
        db,
        data,
        changes: watch::channel(()).0,
    });
    assistant::expire(&state, now()).await;
    let worker = state.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            assistant::expire(&worker, now()).await;
            media::clean(&worker).await;
        }
    });
    let app = Router::new()
        .route(
            "/v2/upload/{chat}/{id}/{offset}/{total}",
            post(media::upload),
        )
        .route("/v2/media/{chat}/{message}/{variant}", get(media::download))
        .route("/v1/chat", post(chat))
        .route("/v1/live", get(live))
        .route("/v2/live", get(live))
        .route("/v2/chat", post(v2))
        .route("/v2/sync", post(sync))
        .route("/v2/push", post(push::register))
        .route("/v2/pair", post(pair))
        .with_state(state);
    let addr = arg("--listen")?;
    if let Some(path) = addr.strip_prefix("unix:") {
        let listener = tokio::net::UnixListener::bind(path)?;
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown())
            .await?;
        std::fs::remove_file(path)?;
    } else {
        axum::serve(tokio::net::TcpListener::bind(addr).await?, app)
            .with_graceful_shutdown(shutdown())
            .await?;
    }
    Ok(())
}
