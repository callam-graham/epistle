use axum::{
    Json, Router,
    extract::{State, WebSocketUpgrade, ws::Message},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use epistle_protocol::{Command, Inbox, Kind};
use epistle_server::Store;
use std::{collections::HashMap, sync::Arc, time::SystemTime};
use surrealdb::{
    Surreal,
    engine::local::{Db, SurrealKv},
};
use tokio::sync::{Mutex, watch};

struct Server {
    devices: HashMap<String, String>,
    db: Surreal<Db>,
    data: Mutex<Store>,
    changes: watch::Sender<()>,
}
type Shared = Arc<Server>;
impl Server {
    fn user(&self, headers: &HeaderMap) -> Result<String, StatusCode> {
        headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .and_then(|t| self.devices.get(t))
            .cloned()
            .ok_or(StatusCode::UNAUTHORIZED)
    }
}
async fn chat(
    State(s): State<Shared>,
    headers: HeaderMap,
    Json(cmd): Json<Command>,
) -> Result<Json<Inbox>, StatusCode> {
    let user = s.user(&headers)?;
    let mut store = s.data.lock().await;
    if !matches!(cmd, Command::Sync) {
        let mut next = store.clone();
        next.apply(
            &user,
            cmd,
            SystemTime::UNIX_EPOCH
                .elapsed()
                .unwrap_or_default()
                .as_secs(),
        )
        .map_err(|_| StatusCode::BAD_REQUEST)?;
        let payload =
            serde_json::to_string(&next).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        s.db.query("UPSERT state:main SET payload = $payload")
            .bind(("payload", payload))
            .await
            .and_then(|r| r.check())
            .map_err(|e| {
                eprintln!("storage failure: {e}");
                StatusCode::INTERNAL_SERVER_ERROR
            })?;
        *store = next;
        s.changes.send_replace(());
    }
    Ok(Json(store.inbox(&user)))
}

async fn live(
    State(s): State<Shared>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, StatusCode> {
    let user = s.user(&headers)?;
    Ok(ws.on_upgrade(move |mut socket| async move {
        let mut updates = s.changes.subscribe();
        let mut last = String::new();
        loop {
            let data = serde_json::to_string(&s.data.lock().await.inbox(&user)).unwrap();
            if data != last {
                if socket
                    .send(Message::Text(data.clone().into()))
                    .await
                    .is_err()
                {
                    break;
                }
                last = data;
            }
            tokio::select! {
            _=updates.changed()=>(),
            msg=socket.recv()=>if !matches!(msg,Some(Ok(Message::Ping(_)|Message::Pong(_)))){break}
            }
        }
    }))
}

async fn shutdown() {
    let mut term =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).unwrap();
    tokio::select! {_=term.recv()=>(),_=tokio::signal::ctrl_c()=>()}
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    let arg = |name: &str| {
        args.windows(2)
            .find(|a| a[0] == name)
            .map(|a| a[1].as_str())
            .ok_or("usage: epistle-server --data DIR --devices FILE --listen unix:PATH|IP:PORT")
    };
    let devices: HashMap<String, String> =
        serde_json::from_slice(&std::fs::read(arg("--devices")?)?)?;
    if devices.is_empty()
        || devices
            .iter()
            .any(|(token, user)| token.len() < 32 || user.trim().is_empty())
    {
        return Err("expected device tokens of at least 32 characters mapped to usernames".into());
    }
    let db =
        Surreal::new::<SurrealKv>(std::path::Path::new(arg("--data")?).join("database")).await?;
    db.use_ns("epistle").use_db("chat").await?;
    db.query("DEFINE TABLE IF NOT EXISTS state SCHEMALESS")
        .await?
        .check()?;
    let rows: Vec<String> = db
        .query("SELECT VALUE payload FROM state")
        .await?
        .check()?
        .take(0)?;
    let store = if let Some(raw) = rows.first() {
        serde_json::from_str(raw)?
    } else {
        let mut s = Store::default();
        s.apply(
            "",
            Command::Create {
                kind: Kind::Room,
                title: "General".into(),
                members: vec![],
            },
            0,
        )?;
        s
    };
    let state = Arc::new(Server {
        devices,
        db,
        data: Mutex::new(store),
        changes: watch::channel(()).0,
    });
    let app = Router::new()
        .route("/v1/chat", post(chat))
        .route("/v1/live", get(live))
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
