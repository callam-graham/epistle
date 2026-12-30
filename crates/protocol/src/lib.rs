//! Wire format shared by both clients and the server.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Room,
    Group,
    Direct,
    Quick,
    Assistant,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    #[serde(default)]
    pub rich: Rich,
    pub id: u64,
    pub author: String,
    pub body: String,
    pub reply_to: Option<u64>,
    pub sent_at: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chat {
    #[serde(default)]
    pub access: Access,
    pub id: u64,
    pub title: String,
    pub kind: Kind,
    pub members: Vec<String>,
    pub archived: bool,
    pub messages: Vec<Message>,
    pub read: BTreeMap<String, u64>,
}
impl Chat {
    pub fn visible(&self, user: &str) -> bool {
        (self.kind == Kind::Room && self.access.public) || self.members.iter().any(|m| m == user)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Inbox {
    #[serde(default)]
    pub simulated: bool,
    /// Local acknowledgement, never persisted or replayed on a later sync.
    #[serde(skip)]
    pub created: Option<u64>,
    #[serde(default)]
    pub invitations: BTreeMap<u64, String>,
    pub user: String,
    pub chats: Vec<Chat>,
    #[serde(default)]
    pub pending: usize,
    #[serde(default)]
    pub failed: usize,
    #[serde(default)]
    pub offline: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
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
    Wheatley {
        chat: u64,
        mode: Mode,
    },
    Expiry {
        chat: u64,
        enabled: bool,
    },
    Sync,
    Retry,
    Invite {
        chat: u64,
        user: String,
        #[serde(default)]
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
    DeleteMessage {
        chat: u64,
        message: u64,
    },
    Create {
        kind: Kind,
        title: String,
        #[serde(default)]
        members: Vec<String>,
    },
    Send {
        chat: u64,
        body: String,
        reply_to: Option<u64>,
    },
    Read {
        chat: u64,
        through: u64,
    },
    Archive {
        chat: u64,
        archived: bool,
    },
    DeleteQuick {
        chat: u64,
    },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Access {
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub joined_after: u64,
    #[serde(default)]
    pub generation: u64,
    #[serde(default)]
    pub expires: Option<u64>,
    pub public: bool,
    pub owner: String,
    pub moderators: Vec<String>,
    pub since: BTreeMap<String, u64>,
    pub invitations: BTreeMap<String, bool>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Delta {
    #[serde(default)]
    pub simulated: bool,
    #[serde(default)]
    pub invitations: BTreeMap<u64, String>,
    #[serde(default)]
    pub patches: Vec<Message>,
    pub deleted: Vec<u64>,
    pub user: String,
    pub cursor: u64,
    pub visible: Vec<u64>,
    pub invited: Vec<u64>,
    pub changed: Vec<Chat>,
    pub reset: bool,
    pub more: bool,
}
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Resume {
    pub cursor: u64,
    pub last: BTreeMap<u64, u64>,
}

impl Command {
    pub fn target(&self) -> Option<u64> {
        use Command::*;
        match self {
            Sync | Retry | Create { .. } => None,
            Invite { chat, .. }
            | Edit { chat, .. }
            | React { chat, .. }
            | Wheatley { chat, .. }
            | Expiry { chat, .. }
            | Accept { chat }
            | Moderator { chat, .. }
            | Remove { chat, .. }
            | Send { chat, .. }
            | Read { chat, .. }
            | DeleteMessage { chat, .. }
            | Archive { chat, .. }
            | DeleteQuick { chat } => Some(*chat),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Disabled,
    Mentions,
    Conversational,
    Proactive,
}
impl Mode {
    pub const ALL: [Mode; 4] = [
        Self::Disabled,
        Self::Mentions,
        Self::Conversational,
        Self::Proactive,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Disabled => "Off",
            Self::Mentions => "Mentions",
            Self::Conversational => "Conversational",
            Self::Proactive => "Proactive",
        }
    }
}
impl Kind {
    pub fn assistant(&self) -> bool {
        matches!(self, Self::Quick | Self::Assistant)
    }
}
impl Command {
    pub fn assistant() -> Self {
        Self::Create {
            kind: Kind::Assistant,
            title: "Wheatley".into(),
            members: vec![],
        }
    }
}
impl std::fmt::Display for Mode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

pub const MAX_MEDIA: usize = 10 * 1024 * 1024;
pub const CHUNK: usize = 256 * 1024;
pub const REACTIONS: [&str; 5] = ["👍", "❤️", "😂", "🎉", "👀"];
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Rich {
    pub revision: u64,
    pub edited: bool,
    pub reactions: BTreeMap<String, String>,
    pub media: Option<Media>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Media {
    pub key: String,
    pub mime: String,
    pub bytes: u64,
}
