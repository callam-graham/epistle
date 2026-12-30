use super::*;
use epistle_protocol::{Kind, Message as Line};
use epistle_server::{Store, devices::now};
use epistle_wheatley::{ACCOUNT, Adapter, Fake, prepare};

pub fn schedule(server: Shared, chat: u64, intro: bool, data: &storage::State) {
    if !server.simulated {
        return;
    }
    let Some(req) = data
        .store
        .chats
        .iter()
        .find(|c| c.id == chat)
        .and_then(|c| prepare(c, intro, now()))
    else {
        return;
    };
    tokio::spawn(async move {
        let body = Fake.respond(&req);
        // Exercise cancellation and out-of-order completion without holding the DB lock.
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let mut data = server.data.lock().await;
        let Some(c) = data.store.chats.iter().find(|c| c.id == chat) else {
            return;
        };
        // Validate the original prefix even if another message arrived meanwhile.
        let mut updated = c.clone();
        let later = if let Some(id) = req.trigger {
            updated
                .messages
                .split_off(updated.messages.partition_point(|m| m.id <= id))
        } else {
            vec![]
        };
        if prepare(&updated, intro, now()).as_ref() != Some(&req) {
            return;
        }
        updated.messages.extend(later);
        let next = data.store.next + 1;
        updated.messages.push(Line {
            id: next,
            author: ACCOUNT.into(),
            body,
            reply_to: req.trigger,
            rich: Default::default(),
            sent_at: now(),
        });
        if data
            .persist(
                &server.db,
                Store {
                    next,
                    chats: vec![updated],
                },
                chat,
                None,
            )
            .await
            .is_ok()
        {
            server.changes.send_replace(());
        }
    });
}

pub async fn expire(s: &Shared, timestamp: u64) {
    let mut data = s.data.lock().await;
    let due: Vec<_> = data
        .store
        .chats
        .iter()
        .filter(|c| c.kind == Kind::Quick && c.access.expires.is_some_and(|t| t <= timestamp))
        .map(|c| (c.id, c.access.owner.clone()))
        .collect();
    for (chat, owner) in due {
        if data
            .commit(&s.db, &owner, Command::DeleteQuick { chat }, None)
            .await
            .is_ok()
        {
            s.changes.send_replace(());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn expiry_removes_archived_session_from_storage() {
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let db = Surreal::new::<SurrealKv>(&root).await.unwrap();
        db.use_ns("test").use_db("chat").await.unwrap();
        let mut data = storage::State::open(&db).await.unwrap();
        let chat = data
            .commit(
                &db,
                "Alice",
                Command::Create {
                    kind: Kind::Quick,
                    title: "Temporary".into(),
                    members: vec![],
                },
                None,
            )
            .await
            .unwrap();
        for cmd in [
            Command::Expiry {
                chat,
                enabled: true,
            },
            Command::Archive {
                chat,
                archived: true,
            },
        ] {
            data.commit(&db, "Alice", cmd, None).await.unwrap();
        }
        let deadline = data.store.chats.last().unwrap().access.expires.unwrap();
        let server = Arc::new(Server {
            uploads: Default::default(),
            simulated: false,
            push: None,
            root: root.clone(),
            db,
            data: Mutex::new(data),
            changes: watch::channel(()).0,
        });
        expire(&server, deadline - 1).await;
        assert_eq!(server.data.lock().await.store.chats.len(), 2);
        expire(&server, deadline).await;
        let reopened = storage::State::open(&server.db).await.unwrap();
        assert_eq!(reopened.store.chats.len(), 1);
        assert_eq!(reopened.store.chats[0].kind, Kind::Room);
        drop(server);
        std::fs::remove_dir_all(root).unwrap();
    }
}
