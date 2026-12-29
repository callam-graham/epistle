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
        self.start_with_push(None)
    }
    fn start_with_push(&mut self, base: Option<&str>) {
        let mut server = Command::new(env!("CARGO_BIN_EXE_epistle-server"));
        if let Some(base) = base {
            server.args(["--push-base", base]);
        }
        self.server = Some(
            server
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
        let token = Session::pair(&format!("http://{}", self.addr), &code).unwrap();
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
    phone
        .queue_notification(1, 2, Some("Hello".into()))
        .unwrap();
    let queued = phone.request(&Sync).unwrap();
    assert!(queued.offline);
    assert_eq!(queued.pending, 2);
    drop(phone);
    let phone = lab.session(&a2);
    assert_eq!(phone.request(&Sync).unwrap().pending, 2);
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
    let created = desktop
        .request(&Create {
            kind: Kind::Room,
            title: "Private".into(),
            members: vec!["Alice".into()],
        })
        .unwrap();
    assert_eq!(created.created, Some(4));
    desktop.request(&send(4, None)).unwrap();
    desktop
        .request(&Invite {
            chat: 4,
            user: "Bob".into(),
            history: false,
        })
        .unwrap();
    assert_eq!(bob.request(&Sync).unwrap().invitations[&4], "Private");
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

#[test]
fn push_only_wakes_authorized_recipients_once() {
    use std::io::{BufRead, BufReader, Read, Write};
    let sink = TcpListener::bind("127.0.0.1:0").unwrap();
    sink.set_nonblocking(true).unwrap();
    let base = format!("http://{}/up/", sink.local_addr().unwrap());
    let mut lab = Lab {
        root: std::env::temp_dir().join(Uuid::new_v4().to_string()),
        addr: TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string(),
        server: None,
    };
    for user in ["Alice", "Bob", "Charlie"] {
        lab.admin(&["user-add", user]);
    }
    lab.start_with_push(Some(&base));
    let token = lab.pair("Alice");
    let alice = lab.session(&token);
    let bob = lab.session(&lab.pair("Bob"));
    let other = lab.session(&lab.pair("Charlie"));
    for (session, suffix) in [(&alice, "sender"), (&bob, "recipient"), (&other, "other")] {
        session.register_push(&format!("{base}{suffix}")).unwrap();
    }
    let id = alice
        .request(&Create {
            kind: Kind::Direct,
            title: "Private".into(),
            members: vec!["Bob".into()],
        })
        .unwrap()
        .created
        .unwrap();
    for _ in 0..2 {
        reqwest::blocking::Client::new()
            .post(format!("http://{}/v2/chat", lab.addr))
            .bearer_auth(&token)
            .json(&json!({"op":"send","chat":id,"body":"Private text","request_id":"one"}))
            .send()
            .unwrap()
            .error_for_status()
            .unwrap();
    }
    let (mut socket, _) = (0..100)
        .find_map(|_| {
            sleep(Duration::from_millis(20));
            sink.accept().ok()
        })
        .unwrap();
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut reader = BufReader::new(&socket);
    let mut headers = String::new();
    while !headers.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut headers).unwrap() > 0)
    }
    assert!(headers.starts_with("POST /up/recipient HTTP/1.1"));
    assert!(headers.to_lowercase().contains("content-length: 4"));
    let mut body = [0; 4];
    reader.read_exact(&mut body).unwrap();
    assert_eq!(&body, b"sync");
    socket
        .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
        .unwrap();
    sleep(Duration::from_millis(150));
    assert!(sink.accept().is_err());
}
