use epistle_client::Session;
use epistle_protocol::{Command, Inbox, Kind};
use iced::{
    Color, Element, Fill, Task, Theme,
    widget::{button, column, container, row, scrollable, space, text, text_input},
};
fn main() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("Epistle")
        .theme(|_: &App| Theme::TokyoNight)
        .subscription(|_| {
            iced::time::every(std::time::Duration::from_millis(500)).map(|_| Event::Refresh)
        })
        .run()
}

struct App {
    session: Session,
    inbox: Inbox,
    selected: u64,
    draft: String,
    error: String,
    busy: bool,
    archive: bool,
}
#[derive(Clone, Debug)]
enum Event {
    Refresh,
    Select(u64),
    Draft(String),
    Run(Command),
    Done(Result<Inbox, String>, Command),
    Toggle,
}
impl App {
    fn new() -> (Self, Task<Event>) {
        let token = std::fs::read_to_string(
            std::env::var("EPISTLE_TOKEN_FILE").expect("set EPISTLE_TOKEN_FILE"),
        )
        .expect("read device token");
        let root = std::env::var_os("EPISTLE_CACHE")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
                    .join(".local/share/epistle")
            });
        let session = Session::open(
            std::env::var("EPISTLE_SERVER").unwrap_or("http://127.0.0.1:8484".into()),
            token,
            &root,
        )
        .unwrap();
        let mut app = Self {
            session,
            inbox: Inbox::default(),
            selected: 1,
            draft: String::new(),
            error: String::new(),
            busy: false,
            archive: false,
        };
        let task = app.update(Event::Refresh);
        (app, task)
    }
    fn update(&mut self, event: Event) -> Task<Event> {
        match event {
            Event::Refresh if !self.session.needs_sync() => (),
            Event::Refresh => return self.update(Event::Run(Command::Sync)),
            Event::Select(id) => {
                self.selected = id;
                self.draft.clear()
            }
            Event::Toggle => {
                self.archive = !self.archive;
                self.selected = self
                    .inbox
                    .chats
                    .iter()
                    .rev()
                    .find(|c| c.archived == self.archive)
                    .map_or(0, |c| c.id);
                self.draft.clear();
            }
            Event::Draft(d) => self.draft = d,
            Event::Run(cmd) if !self.busy => {
                self.busy = true;
                let s = self.session.clone();
                let c = cmd.clone();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || s.request(&c))
                            .await
                            .unwrap()
                    },
                    move |r| Event::Done(r, cmd.clone()),
                );
            }
            Event::Run(_) => (),
            Event::Done(result, cmd) => {
                self.busy = false;
                match result {
                    Ok(inbox) => {
                        self.error.clear();
                        match cmd {
                            Command::Create { .. } => {
                                self.selected = inbox.chats.last().map_or(1, |c| c.id);
                                self.archive = false;
                                self.draft.clear()
                            }
                            Command::Archive { .. } | Command::DeleteQuick { .. } => {
                                self.selected = 1;
                                self.archive = false;
                                self.draft.clear()
                            }
                            Command::Send { chat, body, .. }
                                if chat == self.selected && body == self.draft =>
                            {
                                self.draft.clear()
                            }
                            _ => (),
                        }
                        self.inbox = inbox
                    }
                    Err(e) => {
                        if e == "Device unauthorized" {
                            self.inbox = Inbox::default();
                            self.draft.clear()
                        }
                        self.error = e
                    }
                }
            }
        }
        Task::none()
    }
    fn view(&self) -> Element<'_, Event> {
        let accent = Color::from_rgb8(97, 218, 205);
        let muted = Color::from_rgb8(157, 171, 200);
        let mut list = column![].spacing(6);
        for c in self
            .inbox
            .chats
            .iter()
            .rev()
            .filter(|c| c.archived == self.archive)
        {
            let prefix = if c.kind == Kind::Quick { "◇" } else { "#" };
            list = list.push(
                button(text(format!("{prefix}   {}", c.title)))
                    .width(Fill)
                    .padding(10)
                    .style(if c.id == self.selected {
                        button::primary
                    } else {
                        button::text
                    })
                    .on_press(Event::Select(c.id)),
            );
        }
        let side = column![
            text("Epistle").size(28).color(accent),
            button("+   Quick chat")
                .width(Fill)
                .padding(10)
                .on_press_maybe((!self.busy).then_some(Event::Run(Command::Create {
                    kind: Kind::Quick,
                    title: "New question".into(),
                    members: vec![]
                }))),
            text(if self.archive {
                "ARCHIVED"
            } else {
                "CONVERSATIONS"
            })
            .size(12)
            .color(muted),
            scrollable(list).height(Fill),
            button(if self.archive {
                "Back to inbox"
            } else {
                "Archived chats"
            })
            .style(button::text)
            .on_press(Event::Toggle),
            text(&self.inbox.user).color(muted)
        ]
        .spacing(18);
        let mut panel = column![].spacing(16);
        if self.inbox.offline {
            panel = panel.push(text("Offline · showing saved messages").color(muted))
        }
        if self.inbox.pending + self.inbox.failed > 0 {
            panel = panel.push(
                button(text(format!(
                    "{} pending · {} failed · Retry",
                    self.inbox.pending, self.inbox.failed
                )))
                .on_press_maybe((!self.busy).then_some(Event::Run(Command::Retry))),
            );
        }
        if let Some(c) = self.inbox.chats.iter().find(|c| c.id == self.selected) {
            let mut header = row![text(&c.title).size(24), space::horizontal()].spacing(8);
            if c.kind == Kind::Quick {
                header = header.push(
                    button(if c.archived { "Restore" } else { "Archive" })
                        .style(button::secondary)
                        .on_press_maybe((!self.busy).then_some(Event::Run(Command::Archive {
                            chat: c.id,
                            archived: !c.archived,
                        }))),
                );
                if c.archived {
                    header = header.push(
                        button("Delete forever")
                            .style(button::danger)
                            .on_press_maybe(
                                (!self.busy)
                                    .then_some(Event::Run(Command::DeleteQuick { chat: c.id })),
                            ),
                    )
                }
            }
            panel = panel.push(header).push(
                text(if c.kind == Kind::Quick {
                    "Private session · Wheatley is not connected"
                } else if c.members.is_empty() {
                    "Room · Everyone on this server"
                } else {
                    "Private conversation"
                })
                .color(muted)
                .size(14),
            );
            let mut feed = column![].spacing(18).width(Fill);
            if c.messages.is_empty() {
                feed = feed.push(text("No messages yet").color(muted))
            }
            for m in &c.messages {
                feed = feed.push(
                    column![
                        text(&m.author).size(14).color(accent),
                        text(if m.body.is_empty() {
                            "Message deleted"
                        } else {
                            m.body.as_str()
                        })
                    ]
                    .spacing(4),
                );
            }
            panel = panel.push(scrollable(feed).height(Fill).width(Fill).anchor_bottom());
            if !c.archived {
                let send = Event::Run(Command::Send {
                    chat: c.id,
                    body: self.draft.clone(),
                    reply_to: None,
                });
                let enabled = !self.busy && !self.draft.trim().is_empty();
                panel = panel.push(
                    row![
                        text_input("Write a message…", &self.draft)
                            .padding(12)
                            .on_input(Event::Draft)
                            .on_submit_maybe(enabled.then_some(send.clone())),
                        button("Send")
                            .padding(12)
                            .on_press_maybe(enabled.then_some(send))
                    ]
                    .spacing(10),
                );
            }
        }
        if self.archive && self.selected == 0 {
            panel = panel.push(text("No archived chats yet").color(muted));
        }
        if !self.error.is_empty() {
            panel = panel.push(text(&self.error).color(Color::from_rgb8(255, 140, 140)))
        }
        row![
            container(side)
                .padding(20)
                .width(230)
                .height(Fill)
                .style(|_| container::Style::default().background(Color::from_rgb8(22, 25, 38))),
            container(panel).padding(24).width(Fill).height(Fill)
        ]
        .into()
    }
}
