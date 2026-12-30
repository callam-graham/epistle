use epistle_protocol::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Store {
    pub next: u64,
    pub chats: Vec<Chat>,
}
impl Store {
    pub fn inbox(&self, user: &str) -> Inbox {
        Inbox {
            user: user.into(),
            chats: self
                .chats
                .iter()
                .filter(|c| c.visible(user))
                .map(|c| filtered(c, user))
                .collect(),
            ..Default::default()
        }
    }
    pub fn delta(&self, user: &str, resume: Resume, events: &[u64]) -> Delta {
        let cursor = events.len() as u64;
        let reset = resume.cursor == 0 || resume.cursor > cursor;
        let changes = &events[if reset { 0 } else { resume.cursor as usize }..];
        let mut d = Delta {
            user: user.into(),
            cursor,
            reset,
            ..Default::default()
        };
        for c in &self.chats {
            if c.access.invitations.contains_key(user) {
                d.invitations.insert(c.id, c.title.clone());
                d.invited.push(c.id)
            }
            if !c.visible(user) {
                continue;
            }
            d.visible.push(c.id);
            if !reset && !changes.contains(&c.id) && resume.last.contains_key(&c.id) {
                continue;
            }
            let mut page = filtered(c, user);
            d.deleted.extend(
                page.messages
                    .iter()
                    .filter(|m| m.body.is_empty())
                    .map(|m| m.id),
            );

            let last = if resume.cursor > cursor {
                0
            } else {
                resume.last.get(&c.id).copied().unwrap_or(0)
            };
            d.patches.extend(
                page.messages
                    .iter()
                    .filter(|m| m.id <= last && m.rich.revision > resume.cursor)
                    .cloned(),
            );
            page.messages.retain(|m| m.id > last);
            if page.messages.len() > 64 {
                page.messages.truncate(64);
                d.more = true;
            }
            d.changed.push(page);
        }
        d
    }
    pub fn apply(&mut self, user: &str, cmd: Command, now: u64) -> Result<(), &'static str> {
        use Command::*;
        if matches!(cmd, Sync) {
            return Ok(());
        }
        let id = cmd.target().unwrap_or_default();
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
            if kind.assistant() {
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
                access: Access {
                    public: kind == Kind::Room && members.is_empty(),
                    owner: user.into(),
                    ..Default::default()
                },
                id: self.next,
                title: if kind == Kind::Assistant {
                    "Wheatley".into()
                } else {
                    title.into()
                },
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
            .find(|c| c.id == id && (c.visible(user) || matches!(cmd, Accept { .. })))
            .ok_or("unknown chat")?;
        let owner = c.access.owner == user;
        let admin = owner || c.access.moderators.iter().any(|u| u == user);
        let private = c.kind == Kind::Room && !c.access.public;
        let floor = c.access.since.get(user).copied().unwrap_or(0);
        if c.access.expires.is_some_and(|deadline| deadline <= now)
            && !matches!(cmd, DeleteQuick { .. })
        {
            return Err("expired");
        }
        if matches!(
            cmd,
            Edit { .. } | Archive { .. } | Remove { .. } | Wheatley { .. } | DeleteMessage { .. }
        ) {
            c.access.generation += 1;
        }
        match cmd {
            Wheatley { mode, .. } if owner && c.kind == Kind::Room => {
                if c.access.mode == Mode::Disabled {
                    c.access.joined_after = self.next;
                }
                c.access.mode = mode;
            }
            Expiry { enabled, .. } if c.kind == Kind::Quick && owner => {
                c.access.expires = enabled.then_some(now + 7 * 86400);
            }
            Invite {
                user: target,
                history,
                ..
            } if private && admin && !target.trim().is_empty() && !c.members.contains(&target) => {
                c.access.invitations.insert(target, history);
            }
            Accept { .. } if private => {
                let history = c.access.invitations.remove(user).ok_or("no invitation")?;
                c.members.push(user.into());
                c.access
                    .since
                    .insert(user.into(), if history { 0 } else { self.next });
            }
            Moderator {
                user: target,
                enabled,
                ..
            } if private && owner && c.members.contains(&target) && target != user => {
                c.access.moderators.retain(|u| u != &target);
                if enabled {
                    c.access.moderators.push(target)
                }
            }
            Remove { user: target, .. }
                if private
                    && admin
                    && target != c.access.owner
                    && (owner || !c.access.moderators.contains(&target)) =>
            {
                c.members.retain(|u| u != &target);
                c.access.moderators.retain(|u| u != &target);
                c.access.invitations.remove(&target);
                c.access.since.remove(&target);
                c.read.remove(&target);
            }
            Edit { message, body, .. }
                if !c.archived && !body.trim().is_empty() && body.len() <= 16384 =>
            {
                let m = c
                    .messages
                    .iter_mut()
                    .find(|m| {
                        m.id == message
                            && message > floor
                            && m.author == user
                            && !m.body.is_empty()
                            && m.rich.media.is_none()
                    })
                    .ok_or("cannot edit")?;
                m.body = body;
                m.rich.edited = true;
                if c.kind == Kind::Quick && c.messages.first().is_some_and(|m| m.id == message) {
                    c.title = c.messages[0]
                        .body
                        .trim()
                        .lines()
                        .next()
                        .unwrap()
                        .chars()
                        .take(42)
                        .collect();
                }
            }
            React { message, emoji, .. } if !c.archived && REACTIONS.contains(&emoji.as_str()) => {
                let m = c
                    .messages
                    .iter_mut()
                    .find(|m| m.id == message && message > floor && !m.body.is_empty())
                    .ok_or("cannot react")?;
                if m.rich.reactions.get(user) == Some(&emoji) {
                    m.rich.reactions.remove(user);
                } else {
                    m.rich.reactions.insert(user.into(), emoji);
                }
            }
            DeleteMessage { message, .. } => {
                let m = c
                    .messages
                    .iter_mut()
                    .find(|m| {
                        m.id == message
                            && message > floor
                            && (m.author == user || admin && c.kind == Kind::Room)
                    })
                    .ok_or("unknown message")?;
                m.body.clear();
                m.rich = Default::default();
                if c.kind == Kind::Quick
                    && c.messages.first().is_some_and(|first| first.id == message)
                {
                    c.title = "Quick chat".into()
                }
            }
            Send { body, reply_to, .. } if !c.archived => {
                if body.trim().is_empty() || body.len() > 16384 {
                    return Err("invalid message");
                }
                if reply_to.is_some_and(|id| {
                    !c.messages
                        .iter()
                        .any(|m| m.id == id && id > floor && !m.body.is_empty())
                }) {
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
                    rich: Default::default(),
                    sent_at: now,
                });
            }
            Read { through, .. }
                if c.messages
                    .iter()
                    .any(|m| m.id == through && through > floor) =>
            {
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

pub fn filtered(c: &Chat, user: &str) -> Chat {
    let mut result = c.clone();
    let floor = c.access.since.get(user).copied().unwrap_or(0);
    result.messages.retain(|m| m.id > floor);
    for m in &mut result.messages {
        if m.reply_to.is_some_and(|i| i <= floor) {
            m.reply_to = None
        }
    }
    result.read.retain(|_, id| *id > floor);
    result.access.invitations.clear();
    result.access.since.retain(|u, _| u == user);
    result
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
pub mod devices;

#[cfg(test)]
mod sync_tests {
    use super::*;
    use Command::*;
    #[test]
    fn pages_and_stale_cursor() {
        let mut s = Store::default();
        s.apply(
            "a",
            Create {
                kind: Kind::Room,
                title: "room".into(),
                members: vec![],
            },
            0,
        )
        .unwrap();
        for _ in 0..65 {
            s.apply(
                "a",
                Send {
                    chat: 1,
                    body: "text".into(),
                    reply_to: None,
                },
                0,
            )
            .unwrap()
        }
        let events = vec![1; 66];
        let first = s.delta("a", Resume::default(), &events);
        assert!(first.more);
        assert_eq!(first.changed[0].messages.len(), 64);
        let mut r = Resume::default();
        r.last.insert(1, 65);
        let second = s.delta("a", r, &events);
        assert!(!second.more);
        assert_eq!(second.changed[0].messages.len(), 1);
        let stale = s.delta(
            "a",
            Resume {
                cursor: 999,
                last: [(1, 999)].into(),
            },
            &events,
        );
        assert!(stale.reset);
        assert_eq!(stale.changed[0].messages[0].id, 2);
        let empty = s.delta(
            "a",
            Resume {
                cursor: 66,
                last: [(1, 66)].into(),
            },
            &events,
        );
        assert!(empty.changed.is_empty());
    }
    #[test]
    fn room_roles() {
        let mut s = Store::default();
        s.apply(
            "a",
            Create {
                kind: Kind::Room,
                title: "room".into(),
                members: vec!["b".into()],
            },
            0,
        )
        .unwrap();
        let invite = Invite {
            chat: 1,
            user: "c".into(),
            history: true,
        };
        assert!(s.apply("b", invite.clone(), 0).is_err());
        s.apply(
            "a",
            Moderator {
                chat: 1,
                user: "b".into(),
                enabled: true,
            },
            0,
        )
        .unwrap();
        s.apply("b", invite, 0).unwrap();
        assert!(
            s.apply(
                "b",
                Remove {
                    chat: 1,
                    user: "a".into()
                },
                0
            )
            .is_err()
        );
        assert_eq!(s.delta("c", Resume::default(), &[1]).invited, vec![1]);
        s.apply("c", Accept { chat: 1 }, 0).unwrap();
        assert!(s.apply("c", Accept { chat: 1 }, 0).is_err());
        s.apply(
            "b",
            Remove {
                chat: 1,
                user: "c".into(),
            },
            0,
        )
        .unwrap();
        assert!(s.inbox("c").chats.is_empty());
        s.chats[0].members.clear();
        assert!(s.inbox("stranger").chats.is_empty());
    }
}
