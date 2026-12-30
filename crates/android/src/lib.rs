//! Typed boundary shared by the foreground activity and notification workers.
use epistle_client::Session;
use epistle_protocol::{Command, Kind};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum MobileError {
    #[error("{reason}")]
    Failure { reason: String },
}
fn fail(e: impl ToString) -> MobileError {
    MobileError::Failure {
        reason: e.to_string(),
    }
}
#[derive(uniffi::Enum)]
pub enum Action {
    Edit {
        chat: u64,
        message: u64,
        body: String,
    },
    React {
        chat: u64,
        message: u64,
        emoji: String,
    },
    DeleteMessage {
        chat: u64,
        message: u64,
    },
    Sync,
    Retry,
    Direct {
        user: String,
    },
    Group {
        title: String,
        members: Vec<String>,
    },
    Room {
        title: String,
        public: bool,
    },
    Quick,
    Assistant,
    Expiry {
        chat: u64,
        enabled: bool,
    },
    Wheatley {
        chat: u64,
        mode: u8,
    },
    Invite {
        chat: u64,
        user: String,
        history: bool,
    },
    Accept {
        chat: u64,
    },
    Remove {
        chat: u64,
        user: String,
    },
    Moderator {
        chat: u64,
        user: String,
        enabled: bool,
    },
    Send {
        chat: u64,
        body: String,
        reply: u64,
    },
    Read {
        chat: u64,
        through: u64,
    },
    Archive {
        chat: u64,
        archived: bool,
    },
    Delete {
        chat: u64,
    },
}
#[derive(uniffi::Record)]
pub struct Line {
    pub id: u64,
    pub author: String,
    pub body: String,
    pub mime: Option<String>,
    pub edited: bool,
    pub reactions: HashMap<String, String>,
    pub quote: Option<String>,
    pub readers: Vec<String>,
    pub time: u64,
}
#[derive(uniffi::Record)]
pub struct ThreadView {
    pub id: u64,
    pub title: String,
    pub category: String,
    pub quick: bool,
    pub assistant: bool,
    pub simulated: bool,
    pub expires: Option<u64>,
    pub mode: String,
    pub archived: bool,
    pub messages: Vec<Line>,
    pub unread: u64,
    pub members: Vec<String>,
    pub moderators: Vec<String>,
    pub owner: String,
    pub manage: bool,
}
#[derive(uniffi::Record)]
pub struct Snapshot {
    pub user: String,
    pub chats: Vec<ThreadView>,
    pub invitations: HashMap<u64, String>,
    pub created: Option<u64>,
    pub offline: bool,
    pub pending: u64,
    pub failed: u64,
}
#[derive(Default, Serialize, Deserialize, uniffi::Record)]
pub struct Draft {
    pub body: String,
    pub reply: u64,
}
type Drafts = HashMap<u64, Draft>;
#[derive(uniffi::Object)]
pub struct Mobile {
    session: Session,
}
#[uniffi::export]
pub fn pair(server: String, code: String) -> Result<String, MobileError> {
    Session::pair(server.trim(), &code).map_err(fail)
}

#[uniffi::export]
impl Mobile {
    #[uniffi::constructor]
    pub fn new(
        server: String,
        token: String,
        directory: String,
        live: bool,
    ) -> Result<Arc<Self>, MobileError> {
        Ok(Arc::new(Self {
            session: Session::open_with_live(server, token, directory.as_ref(), live)
                .map_err(fail)?,
        }))
    }
    pub fn needs_sync(&self) -> bool {
        self.session.needs_sync()
    }
    pub fn notification(
        &self,
        chat: u64,
        through: u64,
        reply: Option<String>,
    ) -> Result<(), MobileError> {
        self.session
            .queue_notification(chat, through, reply)
            .map_err(fail)
    }
    pub fn upload(
        &self,
        chat: u64,
        id: String,
        offset: u32,
        total: u32,
        bytes: Vec<u8>,
    ) -> Result<u32, MobileError> {
        self.session
            .upload_chunk(chat, &id, offset as usize, total as usize, bytes)
            .map(|n| n as u32)
            .map_err(fail)
    }
    pub fn media(&self, chat: u64, message: u64, original: bool) -> Result<Vec<u8>, MobileError> {
        self.session.media(chat, message, original).map_err(fail)
    }
    pub fn register_push(&self, endpoint: String) -> Result<(), MobileError> {
        self.session.register_push(&endpoint).map_err(fail)
    }
    pub fn draft(&self, chat: u64) -> Result<Draft, MobileError> {
        Ok(self
            .session
            .preferences::<Drafts>()
            .map_err(fail)?
            .remove(&chat)
            .unwrap_or_default())
    }
    pub fn save_draft(&self, chat: u64, draft: Draft) -> Result<(), MobileError> {
        let mut drafts = self.session.preferences::<Drafts>().map_err(fail)?;
        if draft.body.is_empty() && draft.reply == 0 {
            drafts.remove(&chat);
        } else {
            drafts.insert(chat, draft);
        }
        self.session.save_preferences(&drafts).map_err(fail)
    }
    pub fn execute(&self, action: Action) -> Result<Snapshot, MobileError> {
        use Action::*;
        let cmd = match action {
            Edit {
                chat,
                message,
                body,
            } => Command::Edit {
                chat,
                message,
                body,
            },
            React {
                chat,
                message,
                emoji,
            } => Command::React {
                chat,
                message,
                emoji,
            },
            DeleteMessage { chat, message } => Command::DeleteMessage { chat, message },
            Sync => Command::Sync,
            Retry => Command::Retry,
            Direct { user } => Command::Create {
                kind: Kind::Direct,
                title: format!("{} & {user}", self.session.cached_user().map_err(fail)?),
                members: vec![user],
            },
            Group { title, members } => Command::Create {
                kind: Kind::Group,
                title,
                members,
            },
            Room { title, public } => {
                let members = if public {
                    vec![]
                } else {
                    vec![self.session.cached_user().map_err(fail)?]
                };
                Command::Create {
                    kind: Kind::Room,
                    title,
                    members,
                }
            }
            Assistant => Command::assistant(),
            Expiry { chat, enabled } => Command::Expiry { chat, enabled },
            Wheatley { chat, mode } => Command::Wheatley {
                chat,
                mode: *epistle_protocol::Mode::ALL
                    .get(mode as usize)
                    .ok_or_else(|| fail("Unknown mode"))?,
            },
            Quick => Command::Create {
                kind: Kind::Quick,
                title: "New question".into(),
                members: vec![],
            },
            Invite {
                chat,
                user,
                history,
            } => Command::Invite {
                chat,
                user,
                history,
            },
            Accept { chat } => Command::Accept { chat },
            Remove { chat, user } => Command::Remove { chat, user },
            Moderator {
                chat,
                user,
                enabled,
            } => Command::Moderator {
                chat,
                user,
                enabled,
            },
            Send { chat, body, reply } => Command::Send {
                chat,
                body,
                reply_to: (reply != 0).then_some(reply),
            },
            Read { chat, through } => Command::Read { chat, through },
            Archive { chat, archived } => Command::Archive { chat, archived },
            Delete { chat } => Command::DeleteQuick { chat },
        };
        let inbox = self.session.request(&cmd).map_err(fail)?;
        let user = inbox.user;
        let mut drafts = self.session.preferences::<Drafts>().map_err(fail)?;
        let count = drafts.len();
        drafts.retain(|id, _| inbox.chats.iter().any(|c| c.id == *id));
        if drafts.len() != count {
            self.session.save_preferences(&drafts).map_err(fail)?
        }
        let mut chats = Vec::new();
        for c in inbox.chats {
            let through = c.read.get(&user).copied().unwrap_or_default();
            let unread = c
                .messages
                .iter()
                .filter(|m| m.id > through && m.author != user && !m.body.is_empty())
                .count() as u64;
            let messages = c
                .messages
                .iter()
                .map(|m| {
                    let quote = m
                        .reply_to
                        .and_then(|id| c.messages.binary_search_by_key(&id, |v| v.id).ok())
                        .map(|i| {
                            let q = &c.messages[i];
                            format!(
                                "{} · {}",
                                q.author,
                                if q.body.is_empty() {
                                    "Deleted".into()
                                } else {
                                    q.body.chars().take(90).collect::<String>()
                                }
                            )
                        });
                    let readers = if m.author == user {
                        c.read
                            .iter()
                            .filter(|(u, id)| **id >= m.id && **u != user)
                            .map(|(u, _)| u.clone())
                            .collect()
                    } else {
                        vec![]
                    };
                    Line {
                        id: m.id,
                        author: m.author.clone(),
                        body: m.body.clone(),
                        edited: m.rich.edited,
                        reactions: m.rich.reactions.clone().into_iter().collect(),
                        mime: m.rich.media.as_ref().map(|a| a.mime.clone()),
                        quote,
                        readers,
                        time: m.sent_at,
                    }
                })
                .collect();
            let manage = c.kind == Kind::Room
                && !c.access.public
                && (c.access.owner == user || c.access.moderators.contains(&user));
            let title = if c.kind == Kind::Direct {
                c.members
                    .iter()
                    .find(|u| **u != user)
                    .cloned()
                    .unwrap_or(c.title)
            } else {
                c.title
            };
            chats.push(ThreadView {
                id: c.id,
                title,
                category: format!("{:?}", c.kind),
                assistant: c.kind.assistant(),
                simulated: inbox.simulated,
                expires: c.access.expires,
                mode: c.access.mode.label().into(),
                quick: c.kind == Kind::Quick,
                archived: c.archived,
                messages,
                unread,
                members: c.members,
                moderators: c.access.moderators,
                owner: c.access.owner,
                manage,
            });
        }
        chats.sort_by_key(|c| std::cmp::Reverse(c.messages.last().map_or(c.id, |m| m.id)));
        Ok(Snapshot {
            user,
            chats,
            invitations: inbox.invitations.into_iter().collect(),
            created: inbox.created,
            offline: inbox.offline,
            pending: inbox.pending as u64,
            failed: inbox.failed as u64,
        })
    }
}
