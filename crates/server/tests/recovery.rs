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
        self.launch(base, false)
    }
    fn launch(&mut self, base: Option<&str>, simulated: bool) {
        let mut server = Command::new(env!("CARGO_BIN_EXE_epistle-server"));
        if simulated {
            server.arg("--fake-wheatley");
        }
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

#[test]
fn assistant_sessions() {
    use epistle_protocol::{Command, Mode};
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut lab = Lab {
        root,
        addr: TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string(),
        server: None,
    };
    lab.admin(&["user-add", "Alice"]);
    lab.admin(&["user-add", "Bob"]);
    lab.launch(None, true);
    let alice = lab.session(&lab.pair("Alice"));
    let bob = lab.session(&lab.pair("Bob"));
    let run = |cmd| alice.request(&cmd).unwrap();
    let create = |kind| {
        run(Create {
            kind,
            title: "Test".into(),
            members: vec![],
        })
        .created
        .unwrap()
    };
    let send = |chat, body: &str| {
        run(Send {
            chat,
            body: body.into(),
            reply_to: None,
        })
    };
    let get = |id| run(Sync).chats.into_iter().find(|c| c.id == id).unwrap();
    let dm = run(Command::assistant()).created.unwrap();
    assert_eq!(run(Command::assistant()).created, Some(dm));
    assert!(run(Sync).simulated);
    let q = create(Kind::Quick);
    assert_eq!(get(q).access.expires, None);
    run(Expiry {
        chat: q,
        enabled: true,
    });
    assert!(get(q).access.expires.is_some());
    run(Expiry {
        chat: q,
        enabled: false,
    });
    send(q, "private canary");
    run(Archive {
        chat: q,
        archived: true,
    });
    run(Archive {
        chat: q,
        archived: false,
    });
    let room = create(Kind::Room);
    let set = |mode| Wheatley { chat: room, mode };
    assert!(bob.request(&set(Mode::Proactive)).is_err());
    send(room, "before join");
    run(set(Mode::Mentions));
    send(room, "@Wheatley cancelled");
    run(set(Mode::Disabled));
    run(set(Mode::Mentions));
    send(room, "@WheatleyFake");
    let other = create(Kind::Quick);
    send(other, "Question");
    send(dm, "hello");
    sleep(Duration::from_millis(900));
    assert_eq!(get(q).messages.len(), 1);
    assert_eq!(get(room).messages.len(), 3);
    for id in [dm, other] {
        let c = get(id);
        assert_eq!(c.messages.len(), 2);
        assert_eq!(c.messages[1].author, "Wheatley");
        assert_eq!(c.messages[1].reply_to, Some(c.messages[0].id));
        assert!(c.messages[1].body.contains("Received 1 "));
    }
    send(q, "resume");
    send(room, "@Wheatley hello");
    sleep(Duration::from_millis(900));
    for id in [q, room] {
        assert!(
            get(id)
                .messages
                .last()
                .unwrap()
                .body
                .contains("Received 2 ")
        );
    }
    assert!(
        !bob.request(&Sync)
            .unwrap()
            .chats
            .iter()
            .any(|c| c.kind.assistant())
    );
    send(q, "delete me");
    run(DeleteQuick { chat: q });
    run(set(Mode::Proactive));
    sleep(Duration::from_millis(900));
    assert!(
        get(room)
            .messages
            .last()
            .unwrap()
            .body
            .contains("Proactive")
    );
    assert!(!run(Sync).chats.iter().any(|c| c.id == q));
    lab.stop();
    lab.launch(None, true);
    assert_eq!(run(Command::assistant()).created, Some(dm));
    assert_eq!(get(dm).messages.len(), 2);
}

#[test]
fn rich_messages_and_resumable_media() {
    use epistle_protocol::{CHUNK, MAX_MEDIA};
    use image::{DynamicImage, ImageFormat};
    let mut lab = Lab {
        root: std::env::temp_dir().join(Uuid::new_v4().to_string()),
        addr: TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string(),
        server: None,
    };
    for user in ["Alice", "Bob"] {
        lab.admin(&["user-add", user]);
    }
    lab.start();
    let a = lab.pair("Alice");
    let b = lab.pair("Bob");
    let alice = lab.session(&a);
    let bob = lab.session(&b);
    let chat = alice
        .request(&Create {
            kind: Kind::Room,
            title: "Media".into(),
            members: vec!["Alice".into(), "Bob".into()],
        })
        .unwrap()
        .created
        .unwrap();
    let get = |s: &Session| {
        s.request(&Sync)
            .unwrap()
            .chats
            .into_iter()
            .find(|c| c.id == chat)
            .unwrap()
    };
    alice
        .request(&Send {
            chat,
            body: "first".into(),
            reply_to: None,
        })
        .unwrap();
    let first = get(&bob).messages[0].id;
    bob.request(&Send {
        chat,
        body: "reply".into(),
        reply_to: Some(first),
    })
    .unwrap();
    let edit = Edit {
        chat,
        message: first,
        body: "corrected".into(),
    };
    assert!(bob.request(&edit).is_err());
    alice.request(&edit).unwrap();
    assert_eq!(get(&bob).messages[0].body, "corrected");
    let react = React {
        chat,
        message: first,
        emoji: "🎉".into(),
    };
    bob.request(&react).unwrap();
    assert_eq!(get(&alice).messages[0].rich.reactions["Bob"], "🎉");
    bob.request(&react).unwrap();
    assert!(get(&alice).messages[0].rich.reactions.is_empty());
    alice
        .request(&DeleteMessage {
            chat,
            message: first,
        })
        .unwrap();
    let history = get(&bob);
    assert!(history.messages[0].body.is_empty());
    assert_eq!(history.messages[1].reply_to, Some(first));
    assert!(alice.request(&edit).is_err());

    let id = Uuid::new_v4().to_string();
    let mut buf = std::io::Cursor::new(Vec::new());
    DynamicImage::new_rgb8(80, 60)
        .write_to(&mut buf, ImageFormat::Png)
        .unwrap();
    let mut bytes = buf.into_inner();
    bytes.resize(CHUNK + 8, 0);
    let total = bytes.len();
    let upload = |offset: usize| {
        alice.upload_chunk(
            chat,
            &id,
            offset,
            total,
            bytes[offset..(offset + CHUNK).min(total)].to_vec(),
        )
    };
    assert_eq!(upload(0).unwrap(), CHUNK);
    lab.stop();
    assert!(upload(CHUNK).is_err());
    lab.start();
    assert_eq!(upload(0).unwrap(), CHUNK);
    assert_eq!(upload(CHUNK).unwrap(), total);
    assert_eq!(upload(CHUNK).unwrap(), total);
    let history = get(&bob);
    assert_eq!(history.messages.len(), 3);
    let message = history.messages[2].id;
    assert_eq!(bob.media(chat, message, true).unwrap(), bytes);
    let thumb = bob.media(chat, message, false).unwrap();
    assert_eq!(image::guess_format(&thumb).unwrap(), ImageFormat::Png);
    drop(bob);
    lab.stop();
    let bob = lab.session(&b);
    assert_eq!(bob.media(chat, message, true).unwrap(), bytes);
    assert_eq!(bob.media(chat, message, false).unwrap(), thumb);
    lab.start();
    alice
        .request(&Remove {
            chat,
            user: "Bob".into(),
        })
        .unwrap();
    assert!(
        !bob.request(&Sync)
            .unwrap()
            .chats
            .iter()
            .any(|c| c.id == chat)
    );
    assert!(bob.media(chat, message, true).is_err());
    let client = reqwest::blocking::Client::new();
    for variant in ["thumb", "original"] {
        let url = format!("http://{}/v2/media/{chat}/{message}/{variant}", lab.addr);
        assert_eq!(
            client.get(&url).bearer_auth(&b).send().unwrap().status(),
            403
        );
        assert_eq!(client.get(&url).send().unwrap().status(), 401);
    }
    assert!(bob.upload_chunk(chat, &id, 0, 1, vec![1]).is_err());
    assert!(alice.upload_chunk(chat, &id, 0, 3, vec![1, 2, 3]).is_err());
    let url = format!(
        "http://{}/v2/upload/{chat}/{id}/0/{}",
        lab.addr,
        MAX_MEDIA + 1
    );
    assert_eq!(
        client
            .post(url)
            .bearer_auth(&a)
            .body("x")
            .send()
            .unwrap()
            .status(),
        400
    );
    alice.request(&DeleteMessage { chat, message }).unwrap();
    assert!(alice.media(chat, message, true).is_err());
}
