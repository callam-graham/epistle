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
        Access::Quick { owner } if chat.kind == Kind::Quick && chat.members == [owner] => 0,
        Access::MentionOnly { joined_after } if addressed && chat.kind != Kind::Quick => {
            joined_after
        }
        Access::Conversational { joined_after } if chat.kind != Kind::Quick => joined_after,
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
