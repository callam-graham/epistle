use epistle_protocol::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Store {
    next: u64,
    chats: Vec<Chat>,
}
impl Store {
    pub fn inbox(&self, user: &str) -> Inbox {
        Inbox {
            user: user.into(),
            chats: self
                .chats
                .iter()
                .filter(|c| c.visible(user))
                .cloned()
                .collect(),
        }
    }
    pub fn apply(&mut self, user: &str, cmd: Command, now: u64) -> Result<(), &'static str> {
        use Command::*;
        let id = match &cmd {
            Sync => return Ok(()),
            Create { .. } => 0,
            Send { chat, .. } | Read { chat, .. } | Archive { chat, .. } | DeleteQuick { chat } => {
                *chat
            }
        };
        if let Create {
            kind,
            title,
            mut members,
        } = cmd
        {
            let title = title.trim();
            if title.is_empty() || title.len() > 120 {
                return Err("invalid title");
            }
            if kind == Kind::Quick {
                members.clear()
            }
            if kind != Kind::Room || !members.is_empty() {
                members.push(user.into())
            }
            members.sort();
            members.dedup();
            if (kind == Kind::Direct && members.len() != 2)
                || (kind == Kind::Group && members.len() < 2)
            {
                return Err("invalid membership");
            }
            self.next += 1;
            self.chats.push(Chat {
                id: self.next,
                title: title.into(),
                kind,
                members,
                archived: false,
                messages: vec![],
                read: Default::default(),
            });
            return Ok(());
        }
        let c = self
            .chats
            .iter_mut()
            .find(|c| c.id == id && c.visible(user))
            .ok_or("unknown chat")?;
        match cmd {
            Send { body, reply_to, .. } if !c.archived => {
                if body.trim().is_empty() || body.len() > 16384 {
                    return Err("invalid message");
                }
                if reply_to.is_some_and(|id| !c.messages.iter().any(|m| m.id == id)) {
                    return Err("unknown reply");
                }
                if c.kind == Kind::Quick && c.messages.is_empty() {
                    c.title = body
                        .trim()
                        .lines()
                        .next()
                        .unwrap()
                        .chars()
                        .take(42)
                        .collect();
                }
                self.next += 1;
                c.messages.push(Message {
                    id: self.next,
                    author: user.into(),
                    body,
                    reply_to,
                    sent_at: now,
                });
            }
            Read { through, .. } if c.messages.iter().any(|m| m.id == through) => {
                let last = c.read.entry(user.into()).or_default();
                *last = (*last).max(through);
            }
            Archive { archived, .. } if c.kind == Kind::Quick => c.archived = archived,
            DeleteQuick { .. } if c.kind == Kind::Quick => self.chats.retain(|c| c.id != id),
            _ => return Err("invalid operation"),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Command::*;
    fn create(kind: Kind) -> Command {
        Create {
            kind,
            title: "test".into(),
            members: vec!["bob".into()],
        }
    }
    fn send(chat: u64, reply_to: Option<u64>) -> Command {
        Send {
            chat,
            body: "hello".into(),
            reply_to,
        }
    }
    #[test]
    fn private_sessions() {
        let mut s = Store::default();
        s.apply("a", create(Kind::Quick), 0).unwrap();
        s.apply("a", send(1, None), 0).unwrap();
        s.apply("a", create(Kind::Quick), 0).unwrap();
        assert!(s.inbox("bob").chats.is_empty());
        assert!(s.apply("bob", send(1, None), 0).is_err());
        assert!(s.apply("a", send(3, Some(2)), 0).is_err());
        s.apply(
            "a",
            Archive {
                chat: 1,
                archived: true,
            },
            0,
        )
        .unwrap();
        assert!(s.apply("a", send(1, None), 0).is_err());
        s.apply("a", DeleteQuick { chat: 1 }, 0).unwrap();
        assert!(s.inbox("a").chats[0].messages.is_empty());
    }
    #[test]
    fn read_position_never_regresses() {
        let mut s = Store::default();
        s.apply("a", create(Kind::Direct), 0).unwrap();
        s.apply("a", send(1, None), 0).unwrap();
        s.apply("bob", send(1, Some(2)), 0).unwrap();
        for through in [3, 2] {
            s.apply("a", Read { chat: 1, through }, 0).unwrap();
        }
        assert_eq!(s.inbox("bob").chats[0].read["a"], 3);
        assert!(s.apply("bob", DeleteQuick { chat: 1 }, 0).is_err());
    }
}
