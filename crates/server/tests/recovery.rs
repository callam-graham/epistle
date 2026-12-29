//! Exercise a real loopback server with three local clients.
use epistle_client::Session;
use epistle_protocol::{Command::*, Kind};
use serde_json::json;
use std::{
    net::{TcpListener, TcpStream},
    path::PathBuf,
    process::{Child, Command},
    thread::sleep,
    time::Duration,
};
use uuid::Uuid;

struct Lab {
    root: PathBuf,
    addr: String,
    server: Option<Child>,
}
impl Lab {
    fn stop(&mut self) {
        if let Some(mut server) = self.server.take() {
            server.kill().unwrap();
            server.wait().unwrap();
        }
    }
    fn start(&mut self) {
        self.server = Some(
            Command::new(env!("CARGO_BIN_EXE_epistle-server"))
                .arg("--data")
                .arg(&self.root)
                .args(["--listen", &self.addr])
                .spawn()
                .unwrap(),
        );
        for _ in 0..200 {
            if TcpStream::connect(&self.addr).is_ok() {
                return;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("server failed to start")
    }
    fn admin(&self, args: &[&str]) -> String {
        let output = Command::new(env!("CARGO_BIN_EXE_epistlectl"))
            .arg(&self.root)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{:?}", output.stderr);
        String::from_utf8(output.stdout).unwrap().trim().into()
    }
    fn pair(&self, user: &str) -> String {
        let code = self.admin(&["pair", user]);
        let redeem = || {
            reqwest::blocking::Client::new()
                .post(format!("http://{}/v2/pair", self.addr))
                .json(&json!({"code":code}))
                .send()
                .unwrap()
        };
        let token = redeem()
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .unwrap()["token"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(redeem().status(), 401);
        token
    }
    fn session(&self, token: &str) -> Session {
        Session::open(
            format!("http://{}", self.addr),
            token.into(),
            &self.root.join("cache"),
        )
        .unwrap()
    }
}
impl Drop for Lab {
    fn drop(&mut self) {
        self.stop();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn recovery() {
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .to_string();
    let mut lab = Lab {
        root: std::env::temp_dir().join(Uuid::new_v4().to_string()),
        addr,
        server: None,
    };
    lab.admin(&["user-add", "Alice"]);
    lab.admin(&["user-add", "Bob"]);
    lab.start();
    let a1 = lab.pair("Alice");
    let a2 = lab.pair("Alice");
    let b = lab.pair("Bob");
    let desktop = lab.session(&a1);
    let phone = lab.session(&a2);
    let bob = lab.session(&b);
    let send = |chat, reply_to| Send {
        chat,
        body: "Hello".into(),
        reply_to,
    };
    bob.request(&send(1, None)).unwrap();
    phone.request(&Sync).unwrap();
    desktop.request(&Sync).unwrap();
    lab.stop();
    let queued = phone.request(&send(1, Some(2))).unwrap();
    assert!(queued.offline);
    assert_eq!(queued.pending, 1);
    drop(phone);
    let phone = lab.session(&a2);
    assert_eq!(phone.request(&Sync).unwrap().pending, 1);
    lab.start();
    for client in [&phone, &desktop, &bob] {
        let inbox = client.request(&Sync).unwrap();
        assert_eq!(inbox.pending, 0);
        assert_eq!(inbox.chats[0].messages.len(), 2);
        assert_eq!(inbox.chats[0].messages[1].reply_to, Some(2));
    }
    desktop
        .request(&Read {
            chat: 1,
            through: 3,
        })
        .unwrap();
    assert_eq!(phone.request(&Sync).unwrap().chats[0].read["Alice"], 3);
    bob.request(&DeleteMessage {
        chat: 1,
        message: 2,
    })
    .unwrap();
    assert!(
        phone.request(&Sync).unwrap().chats[0].messages[0]
            .body
            .is_empty()
    );
    desktop
        .request(&Create {
            kind: Kind::Room,
            title: "Private".into(),
            members: vec!["Alice".into()],
        })
        .unwrap();
    desktop.request(&send(4, None)).unwrap();
    desktop
        .request(&Invite {
            chat: 4,
            user: "Bob".into(),
            history: false,
        })
        .unwrap();
    assert!(
        bob.request(&Accept { chat: 4 }).unwrap().chats[1]
            .messages
            .is_empty()
    );
    assert_eq!(bob.request(&send(4, Some(5))).unwrap().failed, 1);
    lab.stop();
    assert_eq!(bob.request(&send(4, None)).unwrap().pending, 1);
    lab.start();
    desktop
        .request(&Remove {
            chat: 4,
            user: "Bob".into(),
        })
        .unwrap();
    let removed = bob.request(&Retry).unwrap();
    assert_eq!(removed.chats.len(), 1);
    assert_eq!(desktop.request(&Sync).unwrap().chats[1].messages.len(), 1);
    use tungstenite::client::IntoClientRequest;
    let mut req = format!("ws://{}/v2/live", lab.addr)
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("authorization", format!("Bearer {b}").parse().unwrap());
    let stream = TcpStream::connect(&lab.addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let (mut live, _) = tungstenite::client(req, stream).unwrap();
    assert_eq!(live.read().unwrap().into_text().unwrap(), "sync");
    desktop.request(&send(1, None)).unwrap();
    assert_eq!(live.read().unwrap().into_text().unwrap(), "sync");
    let id = lab
        .admin(&["devices"])
        .lines()
        .find(|l| l.ends_with(" Bob"))
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_owned();
    lab.admin(&["revoke", &id]);
    assert!(live.read().unwrap().is_close());
    assert_eq!(bob.request(&Sync).unwrap_err(), "Device unauthorized");
    lab.stop();
    lab.start();
    assert!(bob.request(&Sync).is_err());
}
