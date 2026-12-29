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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: u64,
    pub author: String,
    pub body: String,
    pub reply_to: Option<u64>,
    pub sent_at: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chat {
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
        (self.kind == Kind::Room && self.members.is_empty())
            || self.members.iter().any(|m| m == user)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Inbox {
    pub user: String,
    pub chats: Vec<Chat>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    Sync,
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
