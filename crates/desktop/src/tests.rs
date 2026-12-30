use super::*;
use epistle_protocol::Message;

fn example() -> App {
    let inbox:Inbox=serde_json::from_value(serde_json::json!({
        "user":"Alice","chats":[
            {"id":1,"title":"General","kind":"room","members":[],"archived":false,"messages":[],"read":{}},
            {"id":2,"title":"Garden","kind":"room","members":["Alice","Bob"],"archived":false,"messages":[
              {"id":3,"author":"Bob","body":"Basil","reply_to":null,"sent_at":1},
              {"id":4,"author":"Alice","body":"Yes","reply_to":3,"sent_at":2}],"read":{}},
            {"id":5,"title":"Private question","kind":"quick","members":["Alice"],"archived":true,"messages":[
              {"id":6,"author":"Alice","body":"Weather forecast","reply_to":null,"sent_at":3}],"read":{}}
        ]})).unwrap();
    App {
        inbox,
        focused: true,
        ..Default::default()
    }
}
fn apply(app: &mut App, event: Event) {
    let _ = app.update(event);
}
#[test]
fn draft_reply_and_mute_survive_switching() {
    let mut app = example();
    apply(&mut app, Event::Select(2));
    apply(&mut app, Event::Draft("Saved".into()));
    apply(&mut app, Event::Reply(Some(3)));
    apply(&mut app, Event::Mute);
    apply(&mut app, Event::Select(1));
    apply(&mut app, Event::Draft("Other".into()));
    apply(&mut app, Event::Select(2));
    assert_eq!(app.prefs.drafts[&2], "Saved");
    assert_eq!(app.prefs.replies[&2], 3);
    assert!(app.prefs.muted.contains(&2));
    let mut removed = app.inbox.clone();
    removed.chats.remove(1);
    let _ = app.received(removed, Command::Sync);
    assert!(app.page == Page::Inbox);
    assert!(!app.prefs.drafts.contains_key(&2));
    assert_eq!(app.prefs.drafts[&1], "Other");
    assert!(app.prefs.replies.is_empty() && app.prefs.muted.is_empty());
}
#[test]
fn archive_search_is_scoped_and_deletion_needs_confirmation() {
    let mut app = example();
    apply(&mut app, Event::Archive);
    apply(&mut app, Event::Search("FORECAST".into()));
    assert_eq!(app.filtered()[0].id, 5);
    apply(&mut app, Event::Select(5));
    apply(&mut app, Event::Delete);
    assert!(app.page == Page::Delete);
    apply(&mut app, Event::Back);
    assert!(app.page == Page::Chat);
    assert!(app.current().unwrap().archived);
    apply(&mut app, Event::Archive);
    assert_eq!(app.filtered().len(), 2);
}
#[test]
fn reads_and_notifications_follow_visibility() {
    let mut app = example();
    let mut next = app.inbox.clone();
    next.chats[1].messages.push(Message {
        id: 7,
        author: "Bob".into(),
        body: "Hi".into(),
        reply_to: None,
        rich: Default::default(),
        sent_at: 3,
    });
    assert_eq!(unread(&next.chats[1], "Alice"), 2);
    assert_eq!(alert(&app.inbox, &next, &app.prefs, None), ["Garden"]);
    assert!(alert(&app.inbox, &next, &app.prefs, Some(2)).is_empty());
    assert!(alert(&next, &next, &app.prefs, None).is_empty());
    app.prefs.muted.insert(2);
    assert!(alert(&app.inbox, &next, &app.prefs, None).is_empty());
    next.chats[1].read.insert("Alice".into(), 7);
    assert_eq!(unread(&next.chats[1], "Alice"), 0);
    apply(&mut app, Event::Select(2));
    assert!(app.viewing());
    apply(&mut app, Event::Jump(Some(3)));
    assert!(!app.viewing());
    apply(&mut app, Event::Jump(None));
    apply(&mut app, Event::Focus(false));
    assert!(!app.viewing());
}
#[test]
fn late_send_ack_preserves_new_draft() {
    let mut app = example();
    apply(&mut app, Event::Select(2));
    apply(&mut app, Event::Draft("More".into()));
    let _ = app.received(
        app.inbox.clone(),
        Command::Send {
            chat: 2,
            body: "First".into(),
            reply_to: None,
        },
    );
    assert_eq!(app.prefs.drafts[&2], "More");
}

#[test]
fn preferences_reopen_only_for_the_paired_device() {
    let dir = std::env::temp_dir().join(format!("epistle-prefs-{}", std::process::id()));
    let open =
        |token: &str| Session::open("http://127.0.0.1:0".into(), token.into(), &dir).unwrap();
    let mut app = example();
    app.session = Some(open("test-alice"));
    apply(&mut app, Event::Select(2));
    apply(&mut app, Event::Draft("Basil pots".into()));
    apply(&mut app, Event::Reply(Some(3)));
    apply(&mut app, Event::Mute);
    drop(app);
    let restored: Preferences = open("test-alice").preferences().unwrap();
    assert_eq!(restored.drafts[&2], "Basil pots");
    assert_eq!(restored.replies[&2], 3);
    assert!(restored.muted.contains(&2));
    let other: Preferences = open("test-bob").preferences().unwrap();
    assert!(other.drafts.is_empty() && other.replies.is_empty() && other.muted.is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn edit_last_uses_own_text_and_preserves_draft() {
    let mut app = example();
    let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    app.session = Some(
        Session::open_with_live("http://127.0.0.1".into(), "test".into(), &dir, false).unwrap(),
    );
    apply(&mut app, Event::Select(2));
    apply(&mut app, Event::Draft("Unsent".into()));
    let _ = app.shortcut(Key::Named(Named::F2), keyboard::Modifiers::empty());
    assert_eq!(app.options, Some(4));
    assert_eq!(app.editing.as_deref(), Some("Yes"));
    assert_eq!(app.prefs.drafts[&2], "Unsent");
    drop(app);
    std::fs::remove_dir_all(dir).unwrap();
}
