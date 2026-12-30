mod media;
mod profile;
#[cfg(test)]
mod tests;
mod view;
use epistle_client::Session;
use epistle_protocol::{Chat, Command, Inbox, Kind};
use iced::{
    Subscription, Task,
    keyboard::{self, Key, key::Named},
    widget::operation,
};
use profile::{Preferences, Profile};
use std::time::Duration;

fn main() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("Epistle")
        .theme(|_: &App| view::theme())
        .window_size((1024., 720.))
        .subscription(|app: &App| {
            Subscription::batch([
                if app.picture.as_ref().is_some_and(|p| p.playing) {
                    iced::time::every(Duration::from_millis(20))
                        .map(|_| Event::Media(media::Action::Frame))
                } else {
                    Subscription::none()
                },
                iced::time::every(Duration::from_millis(450)).map(|_| Event::Tick),
                iced::event::listen_with(|event, _, _| match event {
                    iced::Event::Window(iced::window::Event::FileDropped(path)) => {
                        Some(Event::Media(media::Action::Choose(Some(path))))
                    }
                    iced::Event::Window(iced::window::Event::Focused) => Some(Event::Focus(true)),
                    iced::Event::Window(iced::window::Event::Unfocused) => {
                        Some(Event::Focus(false))
                    }
                    iced::Event::Keyboard(keyboard::Event::KeyPressed {
                        key, modifiers, ..
                    }) => Some(Event::Key(key, modifiers)),
                    _ => None,
                }),
            ])
        })
        .run()
}
#[derive(Default, PartialEq, Clone, Copy)]
enum Page {
    #[default]
    Inbox,
    Chat,
    Create,
    Invite,
    Delete,
}
#[derive(Default)]
struct App {
    picture: Option<media::Picture>,
    transfer: Option<media::Transfer>,
    options: Option<u64>,
    editing: Option<String>,
    confirming: bool,
    session: Option<Session>,
    server: String,
    code: String,
    prefs: Preferences,
    inbox: Inbox,
    selected: u64,
    page: Page,
    archive: bool,
    query: String,
    kind: Option<Kind>,
    name: String,
    members: String,
    history: bool,
    public: bool,
    jump: Option<u64>,
    at_end: bool,
    focused: bool,
    busy: bool,
    error: String,
    notice: String,
}
#[derive(Clone)]
enum Event {
    Media(media::Action),
    Options(Option<u64>),
    Editing(String),
    Confirm,
    Tick,
    Focus(bool),
    Key(Key, keyboard::Modifiers),
    Tab(bool),
    Server(String),
    Code(String),
    Pair,
    Connected(Result<(Session, Preferences), String>),
    Select(u64),
    Back,
    New,
    Kind(Kind),
    Name(String),
    Members(String),
    Public(bool),
    History(bool),
    Submit,
    Invite,
    Delete,
    Archive,
    Search(String),
    Draft(String),
    Reply(Option<u64>),
    Jump(Option<u64>),
    End(bool),
    Mute,
    Run(Command),
    Done(Result<Inbox, String>, Command),
}
// Avoid exposing credentials or message text to debug output.
impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Epistle event")
    }
}
fn quick() -> Event {
    Event::Run(Command::Create {
        kind: Kind::Quick,
        title: "New question".into(),
        members: vec![],
    })
}
fn unread(c: &Chat, user: &str) -> usize {
    let through = c.read.get(user).copied().unwrap_or(0);
    c.messages
        .iter()
        .filter(|m| m.id > through && m.author != user && !m.body.is_empty())
        .count()
}
fn alert(previous: &Inbox, next: &Inbox, prefs: &Preferences, viewing: Option<u64>) -> Vec<String> {
    if previous.user.is_empty() {
        return vec![];
    }
    let latest = previous
        .chats
        .iter()
        .flat_map(|c| c.messages.last())
        .map(|m| m.id)
        .max()
        .unwrap_or(0);
    next.chats
        .iter()
        .filter(|c| {
            !prefs.muted.contains(&c.id)
                && Some(c.id) != viewing
                && !c.archived
                && unread(c, &next.user) > 0
                && c.messages
                    .iter()
                    .any(|m| m.id > latest && m.author != next.user && !m.body.is_empty())
        })
        .map(|c| c.title.clone())
        .collect()
}
impl App {
    fn new() -> (Self, Task<Event>) {
        let mut app = Self {
            server: std::env::var("EPISTLE_SERVER").unwrap_or("http://127.0.0.1:8484".into()),
            focused: true,
            at_end: true,
            ..Self::default()
        };
        let task = match Profile::load() {
            Ok(Some(p)) => {
                app.server = p.server.clone();
                app.connect(p, false)
            }
            Ok(None) => operation::focus("code"),
            Err(e) => {
                app.error = e;
                Task::none()
            }
        };
        (app, task)
    }
    fn connect(&mut self, p: Profile, pair: bool) -> Task<Event> {
        self.busy = true;
        self.error.clear();
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || p.connect(pair))
                    .await
                    .unwrap_or_else(|_| Err("Connection interrupted".into()))
            },
            Event::Connected,
        )
    }
    fn current(&self) -> Option<&Chat> {
        self.inbox.chats.iter().find(|c| c.id == self.selected)
    }
    fn viewing(&self) -> bool {
        self.page == Page::Chat
            && self.query.trim().is_empty()
            && self.focused
            && self.at_end
            && self.jump.is_none()
    }
    fn save(&mut self) {
        if let Some(s) = &self.session
            && let Err(e) = s.save_preferences(&self.prefs)
        {
            self.error = format!("Could not save settings: {e}")
        }
    }
    fn filtered(&self) -> Vec<&Chat> {
        let q = self.query.trim().to_lowercase();
        let mut chats: Vec<_> = self
            .inbox
            .chats
            .iter()
            .filter(|c| {
                c.archived == self.archive
                    && (q.is_empty()
                        || c.title.to_lowercase().contains(&q)
                        || c.messages
                            .iter()
                            .any(|m| m.body.to_lowercase().contains(&q)))
            })
            .collect();
        chats.sort_by_key(|c| std::cmp::Reverse(c.messages.last().map_or(c.id, |m| m.id)));
        chats
    }
    fn shortcut(&mut self, key: Key, m: keyboard::Modifiers) -> Task<Event> {
        use Event::*;
        if key == keyboard::Key::Named(Named::Tab) {
            return self.update(Tab(m.shift()));
        }
        if self.session.is_none() {
            return Task::none();
        }
        if key == keyboard::Key::Named(Named::F2) && self.page == Page::Chat {
            if let Some((message, body)) = self
                .current()
                .filter(|c| !c.archived)
                .and_then(|c| {
                    c.messages.iter().rev().find(|m| {
                        m.author == self.inbox.user && m.rich.media.is_none() && !m.body.is_empty()
                    })
                })
                .map(|m| (m.id, m.body.clone()))
            {
                self.options = Some(message);
                self.editing = Some(body);
                self.confirming = false;
                self.jump = Some(message);
                return operation::focus("edit");
            }
            return Task::none();
        }
        if key == keyboard::Key::Named(Named::F8)
            && self.transfer.as_ref().is_some_and(|t| !t.running)
        {
            return self.media(media::Action::Send);
        }
        if key == keyboard::Key::Named(Named::Escape) {
            if self.options.is_some() {
                return self.update(Options(None));
            }
            if self.transfer.as_ref().is_some_and(|t| !t.running) {
                return self.media(media::Action::Cancel);
            }
            if self.picture.is_some() {
                return self.media(media::Action::Close);
            }
            return self.update(if self.page == Page::Chat && self.jump.is_some() {
                Jump(None)
            } else if self.page == Page::Chat && self.prefs.replies.contains_key(&self.selected) {
                Reply(None)
            } else {
                Back
            });
        }
        if m.alt() && matches!(key, keyboard::Key::Named(Named::ArrowUp | Named::ArrowDown)) {
            let list = self.filtered();
            let n = list.len();
            if n > 0 {
                let pos = list.iter().position(|c| c.id == self.selected);
                let index = if key == keyboard::Key::Named(Named::ArrowDown) {
                    pos.map_or(0, |i| (i + 1) % n)
                } else {
                    pos.map_or(n - 1, |i| (i + n - 1) % n)
                };
                return self.update(Select(list[index].id));
            }
        }
        if m.control()
            && let keyboard::Key::Character(k) = key
        {
            let event = match k.to_lowercase().as_str() {
                "g" if self.page == Page::Chat
                    && self.picture.as_ref().is_some_and(|p| p.animated()) =>
                {
                    Media(media::Action::Play)
                }
                "o" if self.page == Page::Chat => {
                    if let Some(last) = self
                        .current()
                        .and_then(|c| c.messages.iter().rev().find(|m| m.rich.media.is_some()))
                    {
                        Media(media::Action::Open(last.id, true))
                    } else {
                        return Task::none();
                    }
                }
                "v" if self.page == Page::Chat && m.shift() => Media(media::Action::Choose(None)),
                "n" => New,
                "k" => quick(),
                "f" => {
                    self.page = Page::Inbox;
                    return operation::focus("search");
                }
                "i" if self.page == Page::Chat => Invite,
                "m" if self.page == Page::Chat => Mute,
                "r" if self.page == Page::Chat => {
                    if let Some(c) = self.current()
                        && !c.archived
                    {
                        let before = self.prefs.replies.get(&c.id).copied().unwrap_or(u64::MAX);
                        let mut live = c.messages.iter().rev().filter(|m| !m.body.is_empty());
                        let target = live.clone().find(|m| m.id < before).or_else(|| live.next());
                        Reply(target.map(|m| m.id))
                    } else {
                        return Task::none();
                    }
                }
                _ => return Task::none(),
            };
            return self.update(event);
        }
        Task::none()
    }
    fn update(&mut self, event: Event) -> Task<Event> {
        use Event::*;
        use epistle_protocol::Kind as ChatKind;
        match event {
            Media(a) => return self.media(a),
            Options(id) => {
                self.options = id;
                self.editing = None;
                self.confirming = false;
            }
            Editing(value) => {
                let start = self.editing.is_none();
                self.editing = Some(value);
                if start {
                    return operation::focus("edit");
                }
            }
            Confirm => self.confirming = true,
            Key(k, m) => return self.shortcut(k, m),
            Tab(back) => {
                return if back {
                    operation::focus_previous()
                } else {
                    operation::focus_next()
                };
            }
            Server(s) => self.server = s,
            Code(s) => self.code = s,
            Pair => {
                if !self.busy && !self.code.trim().is_empty() {
                    let token = std::mem::take(&mut self.code);
                    return self.connect(
                        Profile {
                            server: self.server.trim().into(),
                            token,
                        },
                        true,
                    );
                }
            }
            Connected(result) => {
                self.busy = false;
                match result {
                    Ok((s, prefs)) => {
                        self.session = Some(s);
                        self.prefs = prefs;
                        return self.update(Run(Command::Sync));
                    }
                    Err(e) => self.error = e,
                }
            }
            Focus(b) => self.focused = b,
            End(b) => self.at_end = b,
            Tick => {
                if self.busy {
                    return Task::none();
                }
                if self.session.as_ref().is_some_and(Session::needs_sync) {
                    return self.update(Run(Command::Sync));
                }
                if !self.inbox.offline
                    && self.viewing()
                    && let Some(c) = self.current()
                    && let Some(last) = c.messages.last()
                    && unread(c, &self.inbox.user) > 0
                {
                    return self.update(Run(Command::Read {
                        chat: c.id,
                        through: last.id,
                    }));
                }
            }
            Back => {
                self.picture = None;
                self.options = None;
                self.error.clear();
                self.notice.clear();
                self.page = match self.page {
                    Page::Invite | Page::Delete => Page::Chat,
                    _ => Page::Inbox,
                };
                if self.page == Page::Inbox {
                    self.selected = 0;
                    self.query.clear()
                }
            }
            Select(id) => {
                self.picture = None;
                self.options = None;
                self.notice.clear();
                self.selected = id;
                self.page = Page::Chat;
                self.jump = None;
                self.at_end = true;
                self.error.clear();
                return focus_timeline(None);
            }
            New => {
                self.page = Page::Create;
                self.kind = Some(ChatKind::Room);
                self.notice.clear();
                self.name.clear();
                self.members.clear();
                self.public = false;
                self.error.clear();
                return operation::focus("name");
            }
            Kind(k) => self.kind = Some(k),
            Name(s) => self.name = s,
            Members(s) => self.members = s,
            History(b) => self.history = b,
            Public(b) => self.public = b,
            Invite => {
                if self
                    .current()
                    .is_some_and(|c| can_invite(c, &self.inbox.user))
                {
                    self.members.clear();
                    self.history = false;
                    self.page = Page::Invite;
                    return operation::focus("people");
                }
            }
            Submit => {
                let people = self
                    .members
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect::<Vec<_>>();
                let cmd = if self.page == Page::Invite {
                    if people.len() != 1 {
                        self.error = "Enter one username".into();
                        return Task::none();
                    }
                    Command::Invite {
                        chat: self.selected,
                        user: people[0].clone(),
                        history: self.history,
                    }
                } else {
                    let kind = self.kind.clone().unwrap_or(ChatKind::Room);
                    let members = if kind == ChatKind::Room {
                        if self.public {
                            vec![]
                        } else {
                            vec![self.inbox.user.clone()]
                        }
                    } else {
                        people
                    };
                    if (kind == ChatKind::Direct && members.len() != 1)
                        || (kind == ChatKind::Group && members.is_empty())
                    {
                        self.error = "Check the member list".into();
                        return Task::none();
                    }
                    let title = if kind == ChatKind::Direct {
                        format!("{} & {}", self.inbox.user, members[0])
                    } else {
                        self.name.trim().into()
                    };
                    if title.is_empty() {
                        self.error = "Enter a conversation name".into();
                        return Task::none();
                    }
                    Command::Create {
                        kind,
                        title,
                        members,
                    }
                };
                return self.update(Run(cmd));
            }
            Archive => {
                self.archive = !self.archive;
                self.page = Page::Inbox;
                self.selected = 0;
                self.query.clear();
                return operation::focus("search");
            }
            Delete => self.page = Page::Delete,
            Search(q) => self.query = q,
            Draft(s) => {
                if s.is_empty() {
                    self.prefs.drafts.remove(&self.selected);
                } else {
                    self.prefs.drafts.insert(self.selected, s);
                }
                self.save()
            }
            Reply(id) => {
                if let Some(id) = id {
                    self.prefs.replies.insert(self.selected, id);
                } else {
                    self.prefs.replies.remove(&self.selected);
                }
                self.save();
                return operation::focus("draft");
            }
            Jump(id) => {
                self.jump = id;
                self.at_end = id.is_none();
                return focus_timeline(id);
            }
            Mute => {
                if !self.prefs.muted.remove(&self.selected) {
                    self.prefs.muted.insert(self.selected);
                }
                self.save()
            }
            Run(cmd) => {
                if !self.busy
                    && let Some(s) = self.session.clone()
                {
                    self.busy = true;
                    let c = cmd.clone();
                    return Task::perform(
                        async move {
                            tokio::task::spawn_blocking(move || s.request(&c))
                                .await
                                .unwrap_or_else(|_| Err("Sync interrupted".into()))
                        },
                        move |result| Done(result, cmd.clone()),
                    );
                }
            }
            Done(result, cmd) => {
                self.busy = false;
                match result {
                    Ok(inbox) => return self.received(inbox, cmd),
                    Err(e) => {
                        if e == "Device unauthorized" {
                            self.prefs = Preferences::default();
                            self.save();
                            self.session = None;
                            self.transfer = None;
                            self.picture = None;
                            self.editing = None;
                            self.options = None;
                            self.inbox = Inbox::default();

                            self.page = Page::Inbox;
                            self.selected = 0;
                            if std::env::var_os("EPISTLE_TOKEN_FILE").is_none() {
                                let _ =
                                    std::fs::remove_file(profile::directory().join("device.json"));
                            }
                        }
                        self.error = if e.contains("400 Bad Request") {
                            "Check the username, conversation and permissions.".into()
                        } else {
                            e
                        };
                    }
                }
            }
        }
        Task::none()
    }
    fn received(&mut self, inbox: Inbox, cmd: Command) -> Task<Event> {
        let alerts = alert(
            &self.inbox,
            &inbox,
            &self.prefs,
            self.viewing().then_some(self.selected),
        );
        if !alerts.is_empty() {
            std::thread::spawn(move || {
                for title in alerts {
                    let _ = notify_rust::Notification::new()
                        .appname("Epistle")
                        .summary("New message")
                        .body(&title)
                        .show();
                }
            });
        }
        self.inbox = inbox;
        if matches!(
            cmd,
            Command::React { .. } | Command::Edit { .. } | Command::DeleteMessage { .. }
        ) {
            self.options = None;
            self.editing = None;
        }
        if self.picture.as_ref().is_some_and(|p| {
            !self.current().is_some_and(|c| {
                c.messages
                    .iter()
                    .any(|m| m.id == p.message && m.rich.media.is_some())
            })
        }) {
            self.picture = None;
        }
        if self.transfer.as_ref().is_some_and(|t| {
            !self
                .inbox
                .chats
                .iter()
                .any(|c| c.id == t.chat && !c.archived)
        }) {
            self.transfer = None;
        }
        if !matches!(cmd, Command::Sync | Command::Read { .. }) {
            self.error.clear()
        }
        let visible = |id: &u64| self.inbox.chats.iter().any(|c| c.id == *id);
        self.prefs.drafts.retain(|id, _| visible(id));
        self.prefs.muted.retain(|id| visible(id));
        self.prefs.replies.retain(|id, msg| {
            self.inbox.chats.iter().any(|c| {
                c.id == *id
                    && c.messages
                        .iter()
                        .any(|m| m.id == *msg && !m.body.is_empty())
            })
        });
        self.save();
        if self.current().is_none() && matches!(self.page, Page::Chat | Page::Delete | Page::Invite)
        {
            self.page = Page::Inbox;
            self.selected = 0
        }
        match cmd {
            Command::Create { .. } => {
                if let Some(id) = self.inbox.created {
                    self.archive = false;
                    self.query.clear();
                    return self.update(Event::Select(id));
                }
            }
            Command::Invite { chat, user, .. } => {
                let task = self.update(Event::Select(chat));
                self.notice = format!("Invitation sent to {user}");
                return task;
            }
            Command::Accept { chat } => {
                self.archive = false;
                return self.update(Event::Select(chat));
            }
            Command::Archive { chat, archived } => {
                self.archive = archived;
                self.query.clear();
                return self.update(Event::Select(chat));
            }
            Command::Send {
                chat,
                body,
                reply_to,
            } => {
                if self.prefs.drafts.get(&chat) == Some(&body) {
                    self.prefs.drafts.remove(&chat);
                }
                if self.prefs.replies.get(&chat).copied() == reply_to {
                    self.prefs.replies.remove(&chat);
                }
                self.save();
                if self.selected == chat {
                    self.jump = None;
                    self.at_end = true;
                    return focus_timeline(None);
                }
            }
            _ => (),
        }
        Task::none()
    }
}
fn can_invite(c: &Chat, user: &str) -> bool {
    c.kind == Kind::Room
        && !c.access.public
        && (c.access.owner == user || c.access.moderators.iter().any(|u| u == user))
}

fn focus_timeline(original: Option<u64>) -> Task<Event> {
    Task::batch([
        operation::focus("draft"),
        operation::snap_to(
            if original.is_some() {
                "original"
            } else {
                "latest"
            },
            operation::RelativeOffset::START,
        ),
    ])
}
