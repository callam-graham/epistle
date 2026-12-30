//! Policy boundary for a future chat-only Wheatley adapter.
//! Inputs must come from the server's authenticated state, never from a message body.
use epistle_protocol::{Chat, Kind, Message};

#[derive(Clone, Copy)]
pub enum Access<'u> {
    Disabled,
    Quick { owner: &'u str },
    MentionOnly { joined_after: u64 },
    Conversational { joined_after: u64 },
}

/// Select a bounded suffix of a single audience's messages. A None result
/// means no request should be sent. Recheck access before posting a response.
pub fn context<'a>(
    chat: &'a Chat,
    access: Access<'_>,
    addressed: bool,
    mut byte_budget: usize,
) -> Option<Vec<&'a Message>> {
    if chat.archived {
        return None;
    }
    let after = match access {
        Access::Quick { owner } if chat.kind.assistant() && chat.members == [owner] => 0,
        Access::MentionOnly { joined_after } if addressed && chat.kind == Kind::Room => {
            joined_after
        }
        Access::Conversational { joined_after } if chat.kind == Kind::Room => joined_after,
        _ => return None,
    };
    let mut selected = Vec::new();
    for m in chat.messages.iter().rev().take(24) {
        if m.id <= after || m.body.len() > byte_budget {
            break;
        }
        byte_budget -= m.body.len();
        selected.push(m);
    }
    selected.reverse();
    (!selected.is_empty()).then_some(selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn chat() -> Chat {
        Chat {
            access: Default::default(),
            id: 1,
            title: "Question".into(),
            kind: Kind::Quick,
            members: vec!["alice".into()],
            archived: false,
            read: Default::default(),
            messages: (1..=3)
                .map(|id| Message {
                    id,
                    author: "alice".into(),
                    body: "hello".into(),
                    reply_to: None,
                    rich: Default::default(),
                    sent_at: 0,
                })
                .collect(),
        }
    }
    #[test]
    fn restrict_quick_context() {
        let mut c = chat();
        let access = Access::Quick { owner: "alice" };
        assert_eq!(context(&c, access, false, 9).unwrap()[0].id, 3);
        assert!(context(&c, Access::Quick { owner: "bob" }, true, 99).is_none());
        c.archived = true;
        assert!(context(&c, access, true, 99).is_none());
        c.archived = false;
        c.messages.clear();
        assert!(context(&c, access, true, 99).is_none());
    }
    #[test]
    fn membership_and_mentions() {
        let mut c = chat();
        c.kind = Kind::Room;
        let access = Access::MentionOnly { joined_after: 2 };
        assert!(context(&c, access, false, 99).is_none());
        assert_eq!(context(&c, access, true, 99).unwrap().len(), 1);
        assert!(context(&c, Access::Disabled, true, 99).is_none());
    }
}

use epistle_protocol::Mode;
pub const ACCOUNT: &str = "Wheatley";

/// Only the bounded, authorized transcript crosses this boundary. No tools,
/// registry credentials, room roster, or access to other sessions.
#[derive(Debug, PartialEq)]
pub struct Request {
    pub session: u64,
    pub generation: u64,
    pub trigger: Option<u64>,
    pub transcript: Vec<(String, String)>,
    pub intent: Intent,
}
#[derive(Debug, PartialEq)]
pub enum Intent {
    Chat,
    Help,
    Denied,
    ConfirmSearch,
    ConfirmCloud,
    Search(String),
    Cloud(String),
    Introduction,
}

pub fn prepare(c: &Chat, introduction: bool, now: u64) -> Option<Request> {
    if c.archived || c.access.expires.is_some_and(|t| t <= now) {
        return None;
    }
    let mut req = Request {
        session: c.id,
        generation: c.access.generation,
        trigger: None,
        transcript: vec![],
        intent: Intent::Introduction,
    };
    if introduction {
        return (c.kind == Kind::Room && c.access.mode == Mode::Proactive).then_some(req);
    }
    let last = c.messages.last()?;
    if last.author == ACCOUNT || !c.visible(&last.author) || last.body.is_empty() {
        return None;
    }
    let mut words = last.body.split_whitespace();
    let addressed = words.next().and_then(|w| w.strip_prefix('@')) == Some(ACCOUNT);
    let access = if c.kind.assistant() {
        Access::Quick {
            owner: &last.author,
        }
    } else {
        let joined_after = c.access.joined_after;
        match c.access.mode {
            Mode::Disabled => return None,
            Mode::Mentions => Access::MentionOnly { joined_after },
            Mode::Conversational | Mode::Proactive => Access::Conversational { joined_after },
        }
    };
    let history = context(c, access, addressed, 32768)?;
    req.trigger = Some(last.id);
    let input = if addressed {
        last.body.trim_start().strip_prefix("@Wheatley")?.trim()
    } else {
        last.body.trim()
    };
    let (command, arg) = input
        .split_once(char::is_whitespace)
        .map_or((input, ""), |(k, v)| (k, v.trim()));
    req.intent = match command {
        "/help" => Intent::Help,
        "/search" if c.kind.assistant() => Intent::ConfirmSearch,
        "/cloud" if c.kind.assistant() => Intent::ConfirmCloud,
        "/allow-search" if c.kind.assistant() && !arg.is_empty() => Intent::Search(arg.into()),
        "/allow-cloud" if c.kind.assistant() && !arg.is_empty() => Intent::Cloud(arg.into()),
        cmd if cmd.starts_with('/') => Intent::Denied,
        _ => {
            req.transcript = history
                .into_iter()
                .filter(|m| !m.body.is_empty())
                .map(|m| (m.author.clone(), m.body.clone()))
                .collect();
            Intent::Chat
        }
    };
    Some(req)
}

pub trait Adapter {
    fn respond(&self, request: &Request) -> String;
}

/// Deterministic fixture. Never contacts a provider or persists a transcript.
pub struct Fake;
impl Adapter for Fake {
    fn respond(&self, r: &Request) -> String {
        use Intent::*;
        let answer = match r.intent {
            Chat => {
                return format!(
                    "Simulation · Received {} messages in this session.",
                    r.transcript.len()
                );
            }
            Introduction => "Proactive mode enabled. I can initiate messages in this room.",
            Help => {
                "Chat only. In private, /search and /cloud explain one-request consent. Memory, code and project tools are disabled."
            }
            Denied => "Command unavailable here. Try /help.",
            ConfirmSearch => {
                "Only the query would leave Epistle. To authorize one simulated search, send /allow-search followed by your query."
            }
            ConfirmCloud => {
                "Only the prompt would leave Epistle. To authorize one simulated cloud request, send /allow-cloud followed by your prompt."
            }
            Search(_) => {
                "Example result · Source https://example.org/ (fixture only, no web request)"
            }
            Cloud(_) => "One prompt authorized. No cloud request was made.",
        };
        format!("Simulation · {answer}")
    }
}

#[cfg(test)]
mod policy_tests {
    use super::*;
    fn session(id: u64, kind: Kind, body: &str) -> Chat {
        Chat {
            id,
            kind,
            access: Default::default(),
            archived: false,
            members: vec!["alice".into()],
            title: String::new(),
            read: Default::default(),
            messages: vec![Message {
                id: id + 1,
                author: "alice".into(),
                body: body.into(),
                reply_to: None,
                rich: Default::default(),
                sent_at: 0,
            }],
        }
    }
    #[test]
    fn adapter_inputs_are_isolated() {
        let mut original = session(1, Kind::Quick, "isolated phrase");
        original.archived = true;
        assert!(prepare(&original, false, 0).is_none());
        let mut room = session(7, Kind::Room, "before join");
        room.access.mode = Mode::Mentions;
        room.access.joined_after = 8;
        room.messages.push(Message {
            id: 9,
            body: "@Wheatley hello".into(),
            ..room.messages[0].clone()
        });
        for c in [
            session(3, Kind::Quick, "second"),
            session(5, Kind::Assistant, "ongoing"),
            room,
        ] {
            let r = prepare(&c, false, 0).unwrap();
            assert_eq!(r.session, c.id);
            assert_eq!(
                r.transcript,
                vec![("alice".into(), c.messages.last().unwrap().body.clone())]
            );
        }
        original.archived = false;
        assert_eq!(
            prepare(&original, false, 0).unwrap().transcript[0].1,
            "isolated phrase"
        );
        original.access.expires = Some(10);
        assert!(prepare(&original, false, 10).is_none());
    }
    #[test]
    fn consent_is_per_request_and_private() {
        for (text, intent) in [
            ("/search secret", Intent::ConfirmSearch),
            ("/cloud secret", Intent::ConfirmCloud),
            ("/allow-search cats", Intent::Search("cats".into())),
            ("/allow-cloud hello", Intent::Cloud("hello".into())),
            ("/remember this", Intent::Denied),
            ("/exec", Intent::Denied),
        ] {
            let mut c = session(1, Kind::Assistant, "private history");
            c.messages.push(Message {
                id: 3,
                body: text.into(),
                ..c.messages[0].clone()
            });
            let r = prepare(&c, false, 0).unwrap();
            assert!(r.transcript.is_empty());
            assert_eq!(r.intent, intent);
            c.kind = Kind::Room;
            c.access.mode = Mode::Conversational;
            assert_eq!(prepare(&c, false, 0).unwrap().intent, Intent::Denied);
        }
    }
}
