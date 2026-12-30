use super::*;
use iced::{
    Color, Element, Fill, Theme, border, color,
    widget::{
        button, checkbox, column, container, responsive, row, scrollable, space, text, text_input,
    },
};
use media::Action as Media;
const ACCENT: Color = color!(0x65deca);
const MUTED: Color = color!(0xadbed0);
const SIDE: Color = color!(0x101924);
const PANEL: Color = color!(0x1f3141);
const WARM: Color = color!(0xffbf85);
pub fn theme() -> Theme {
    Theme::custom(
        "Harbour",
        iced::theme::Palette {
            background: color!(0x162330),
            text: color!(0xeff6fb),
            primary: ACCENT,
            success: ACCENT,
            warning: WARM,
            danger: color!(0xff888e),
        },
    )
}
fn card(bg: Color) -> container::Style {
    container::Style::default()
        .background(bg)
        .border(border::rounded(12))
}
fn short(s: &str, n: usize) -> String {
    let mut chars = s.chars().map(|c| if c.is_whitespace() { ' ' } else { c });
    let mut out = chars.by_ref().take(n).collect::<String>();
    if chars.next().is_some() {
        out.push('…')
    }
    out
}
fn secondary(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: Some(
            if status == button::Status::Hovered {
                color!(0x39596b)
            } else {
                color!(0x293f51)
            }
            .into(),
        ),
        text_color: color!(0xe3edf5),
        border: border::rounded(8),
        ..Default::default()
    }
}
fn action(label: &str, event: Event) -> iced::widget::Button<'_, Event> {
    button(text(label).size(14))
        .style(secondary)
        .padding([8, 11])
        .on_press(event)
}
fn reaction_label(emoji: &str) -> &'static str {
    match emoji {
        "👍" => "Like",
        "❤️" => "Love",
        "😂" => "Laugh",
        "🎉" => "Celebrate",
        "👀" => "Watching",
        _ => "React",
    }
}
fn tag(c: &Chat) -> &'static str {
    match c.kind {
        Kind::Direct => "Direct",
        Kind::Group => "Group",
        Kind::Room if c.access.public => "Public room",
        Kind::Room => "Private room",
        Kind::Quick => "Quick chat",
        Kind::Assistant => "Assistant",
    }
}
impl App {
    pub fn view(&self) -> Element<'_, Event> {
        if self.session.is_none() {
            let form = column![
                text("Epistle").size(34).color(ACCENT),
                text("Pair this desktop").size(23),
                text("Server address").size(14).color(MUTED),
                text_input("https://…", &self.server)
                    .on_input(Event::Server)
                    .padding(12),
                text("One-time pairing code").size(14).color(MUTED),
                text_input("Paste a fresh code", &self.code)
                    .secure(true)
                    .id("code")
                    .on_input(Event::Code)
                    .on_submit(Event::Pair)
                    .padding(12),
                button(if self.busy {
                    "Connecting…"
                } else {
                    "Pair device"
                })
                .width(Fill)
                .padding(12)
                .on_press_maybe(
                    (!self.busy && !self.code.trim().is_empty()).then_some(Event::Pair)
                ),
                text(
                    "Generate a code on your server with epistlectl. It expires after five minutes."
                )
                .size(14)
                .color(MUTED),
                text(&self.error).size(14).color(WARM)
            ]
            .spacing(13);
            return container(
                scrollable(container(form).padding(24).style(|_| card(SIDE))).width(420),
            )
            .center(Fill)
            .padding(14)
            .into();
        }
        responsive(move |size| {
            let narrow = size.width < 740.;
            let mut body = column![].spacing(6);
            if self.inbox.offline {
                body = body.push(
                    container(
                        text("Offline · showing saved messages")
                            .size(14)
                            .color(WARM),
                    )
                    .padding([8, 14]),
                )
            }
            if self.inbox.failed + self.inbox.pending > 0 {
                body = body.push(
                    button(text(format!(
                        "{} pending · {} failed · Retry",
                        self.inbox.pending, self.inbox.failed
                    )))
                    .on_press_maybe((!self.busy).then_some(Event::Run(Command::Retry))),
                )
            }
            if let Some(t) = &self.transfer {
                let title = self
                    .inbox
                    .chats
                    .iter()
                    .find(|c| c.id == t.chat)
                    .map_or("", |c| c.title.as_str());
                let mut controls = row![
                    text(format!(
                        "Image · {} KiB → {}",
                        t.data.len().div_ceil(1024),
                        short(title, 18)
                    ))
                    .size(14)
                ]
                .spacing(8)
                .align_y(iced::Center);
                if t.running {
                    controls = controls.push(iced::widget::progress_bar(
                        0.0..=1.0,
                        t.offset as f32 / t.data.len() as f32,
                    ));
                } else {
                    controls = controls
                        .push(action(
                            if !t.failed { "Send image" } else { "Retry" },
                            Event::Media(Media::Send),
                        ))
                        .push(action("Cancel", Event::Media(Media::Cancel)));
                }
                body = body.push(container(controls).padding(8));
            }
            if !self.notice.is_empty() && self.page == Page::Chat {
                body =
                    body.push(container(text(&self.notice).color(ACCENT).size(14)).padding([8, 14]))
            }
            if !self.error.is_empty() {
                body = body.push(container(text(&self.error).size(14).color(WARM)).padding([8, 14]))
            }
            let content: Element<Event> = match self.page {
                Page::Inbox if narrow => self.sidebar(),
                Page::Inbox => container(
                    column![
                        text("Epistle").size(36).color(ACCENT),
                        text("Choose a conversation").size(22),
                        text("Ctrl N   New conversation     ·     Ctrl K   Quick chat")
                            .color(MUTED)
                            .size(14),
                        text("Ctrl F   Search     ·     Alt ↑ / ↓   Switch chats")
                            .color(MUTED)
                            .size(14)
                    ]
                    .spacing(14),
                )
                .center(Fill)
                .into(),
                Page::Chat => self.conversation(narrow),
                _ => self.form(),
            };
            body = body.push(content);
            if narrow {
                body.into()
            } else {
                row![container(self.sidebar()).width(290), body.width(Fill)].into()
            }
        })
        .into()
    }
    fn sidebar(&self) -> Element<'_, Event> {
        let mut list = column![].spacing(5).width(Fill);
        if !self.archive {
            for (&id, title) in &self.inbox.invitations {
                list = list.push(
                    button(text(format!("Join · {}", short(title, 22))).size(15))
                        .padding(10)
                        .width(Fill)
                        .on_press_maybe(
                            (!self.busy).then_some(Event::Run(Command::Accept { chat: id })),
                        ),
                )
            }
        }
        let chats = self.filtered();
        if chats.is_empty() {
            list = list.push(
                text(if self.query.is_empty() {
                    "No conversations here yet"
                } else {
                    "No matches"
                })
                .size(14)
                .color(MUTED),
            )
        }
        for c in chats {
            let count = unread(c, &self.inbox.user);
            let selected = self.selected == c.id && self.page == Page::Chat;
            let draft = self.prefs.drafts.get(&c.id);
            let preview = if let Some(d) = draft {
                format!("Draft · {}", short(d, 21))
            } else if let Some(m) = c.messages.iter().rev().find(|m| {
                self.query.trim().is_empty()
                    || m.body
                        .to_lowercase()
                        .contains(&self.query.trim().to_lowercase())
            }) {
                if m.body.is_empty() {
                    "Message deleted".into()
                } else {
                    short(&m.body, 27)
                }
            } else {
                "No messages yet".into()
            };
            let mut top = row![text(short(&c.title, 20)).size(16).width(Fill)].spacing(5);
            if count > 0 {
                top = top.push(text(count).size(14).color(ACCENT))
            }
            let label = if self.prefs.muted.contains(&c.id) {
                format!("{}  ·  Muted", tag(c))
            } else {
                tag(c).into()
            };
            let item = column![
                text(label)
                    .size(12)
                    .color(if selected { ACCENT } else { MUTED }),
                top,
                text(preview)
                    .size(13)
                    .color(if draft.is_some() { WARM } else { MUTED })
            ]
            .spacing(4);
            list = list.push(
                button(item)
                    .width(Fill)
                    .padding(11)
                    .style(move |_, status| {
                        let bg = if selected {
                            color!(0x224044)
                        } else if status == button::Status::Hovered {
                            PANEL
                        } else {
                            SIDE
                        };
                        button::Style {
                            background: Some(bg.into()),
                            text_color: Color::WHITE,
                            border: border::rounded(10),
                            ..Default::default()
                        }
                    })
                    .on_press(Event::Select(c.id)),
            )
        }
        let controls = column![
            row![
                text("Epistle").size(27).color(ACCENT),
                space::horizontal(),
                action("+ New", Event::New)
            ]
            .align_y(iced::Center),
            action(
                "Wheatley  ·  Ongoing chat",
                Event::Run(Command::assistant())
            )
            .width(Fill),
            button(
                row![
                    text("+  Quick chat").size(15),
                    space::horizontal(),
                    text("Ctrl K").size(13)
                ]
                .align_y(iced::Center)
            )
            .padding(11)
            .width(Fill)
            .on_press_maybe((!self.busy).then_some(quick())),
            text_input(
                if self.archive {
                    "Search archive"
                } else {
                    "Search conversations"
                },
                &self.query
            )
            .id("search")
            .on_input(Event::Search)
            .padding(10)
            .size(14),
            text(if self.archive {
                "ARCHIVED CHATS"
            } else {
                "INBOX"
            })
            .size(12)
            .color(MUTED),
            scrollable(list).height(Fill).width(Fill),
            row![
                text(short(&self.inbox.user, 13)).color(ACCENT).size(15),
                space::horizontal(),
                action(
                    if self.archive { "Inbox" } else { "Archive" },
                    Event::Archive
                )
            ]
            .align_y(iced::Center)
        ]
        .spacing(14);
        container(controls)
            .padding(17)
            .height(Fill)
            .width(Fill)
            .style(|_| container::Style::default().background(SIDE))
            .into()
    }
    fn form(&self) -> Element<'_, Event> {
        let mut form = column![action("‹  Back", Event::Back)].spacing(16);
        if self.page == Page::Delete {
            form=form.push(text("Delete this quick chat?").size(24)).push(text("The conversation will be removed from all your devices. This cannot be undone.")).push(button("Delete forever").style(button::danger).padding(12).on_press_maybe((!self.busy).then_some(Event::Run(Command::DeleteQuick{chat:self.selected}))));
        } else {
            let invite = self.page == Page::Invite;
            if invite {
                form = form
                    .push(text("Invite to room").size(24))
                    .push(
                        text_input("Username", &self.members)
                            .id("people")
                            .on_input(Event::Members)
                            .on_submit(Event::Submit)
                            .padding(12),
                    )
                    .push(
                        checkbox(self.history)
                            .label("Include earlier messages")
                            .on_toggle(Event::History),
                    );
            } else {
                let mut kinds = row![].spacing(6);
                for (k, label) in [
                    (Kind::Room, "Room"),
                    (Kind::Direct, "Direct"),
                    (Kind::Group, "Group"),
                ] {
                    let active = self.kind.as_ref() == Some(&k);
                    kinds = kinds.push(action(label, Event::Kind(k)).style(if active {
                        button::primary
                    } else {
                        secondary
                    }))
                }
                form = form.push(text("New conversation").size(24)).push(kinds);
                if self.kind != Some(Kind::Direct) {
                    form = form.push(
                        text_input("Name", &self.name)
                            .id("name")
                            .padding(12)
                            .on_input(Event::Name)
                            .on_submit(Event::Submit),
                    )
                }
                if self.kind == Some(Kind::Room) {
                    form = form
                        .push(
                            checkbox(self.public)
                                .label("Open to everyone on this server")
                                .on_toggle(Event::Public),
                        )
                        .push(
                            text(if self.public {
                                "All users can read the full history."
                            } else {
                                "Private room. Invite people after creation."
                            })
                            .color(MUTED)
                            .size(14),
                        )
                } else {
                    form = form.push(
                        text_input(
                            if self.kind == Some(Kind::Direct) {
                                "Username"
                            } else {
                                "Usernames, separated by commas"
                            },
                            &self.members,
                        )
                        .padding(12)
                        .on_input(Event::Members)
                        .on_submit(Event::Submit),
                    )
                }
            }
            form = form.push(
                button(if invite { "Send invitation" } else { "Create" })
                    .padding(12)
                    .on_press_maybe((!self.busy).then_some(Event::Submit)),
            )
        }
        container(scrollable(container(form).padding(22).style(|_| card(SIDE))).width(440))
            .padding(14)
            .center(Fill)
            .into()
    }
    fn conversation(&self, narrow: bool) -> Element<'_, Event> {
        let Some(c) = self.current() else {
            return text("Choose a conversation").into();
        };
        let muted = self.prefs.muted.contains(&c.id);
        let mut actions = row![action("‹ Inbox", Event::Back), space::horizontal()]
            .spacing(6)
            .align_y(iced::Center);
        if c.kind == Kind::Quick {
            if c.archived {
                actions = actions.push(action("Delete", Event::Delete).style(button::danger))
            }
            actions = actions.push(action(
                if c.archived { "Restore" } else { "Archive" },
                Event::Run(Command::Archive {
                    chat: c.id,
                    archived: !c.archived,
                }),
            ))
        } else {
            if can_invite(c, &self.inbox.user) {
                actions = actions.push(action("Invite", Event::Invite))
            }
            actions = actions.push(action(if muted { "Unmute" } else { "Mute" }, Event::Mute))
        }
        let status = if self.inbox.simulated {
            "Simulation · /help"
        } else {
            "Disconnected"
        };
        let mut subtitle = if c.kind.assistant() {
            format!("Private · Wheatley · {status}")
        } else if c.access.public {
            "Public room · Everyone on this server".into()
        } else {
            format!(
                "{}  ·  {}",
                tag(c),
                short(&c.members.join(", "), if narrow { 26 } else { 65 })
            )
        };
        if c.kind == Kind::Room && c.access.mode != epistle_protocol::Mode::Disabled {
            subtitle.push_str(&format!(" · @Wheatley · {} · {status}", c.access.mode));
        }
        let mut panel = column![
            actions,
            text(short(&c.title, if narrow { 34 } else { 70 })).size(23),
            text(subtitle).size(14).color(MUTED)
        ]
        .spacing(10);
        let chat = c.id;
        if c.kind == Kind::Room && c.access.owner == self.inbox.user {
            panel = panel.push(
                row![
                    text("Wheatley").size(14),
                    iced::widget::pick_list(
                        epistle_protocol::Mode::ALL,
                        Some(c.access.mode),
                        move |mode| Event::Run(Command::Wheatley { chat, mode })
                    )
                    .text_size(14)
                ]
                .spacing(8)
                .align_y(iced::Center),
            );
        }
        if c.kind == Kind::Quick {
            let enabled = c.access.expires.is_none();
            let label = c
                .access
                .expires
                .and_then(|t| chrono::DateTime::from_timestamp(t as i64, 0))
                .map(|t| format!("Deletes {} UTC · Keep", t.format("%Y-%m-%d %H:%M")))
                .unwrap_or_else(|| "Auto-delete in 7 days".into());
            panel = panel.push(
                button(text(label).size(14))
                    .style(secondary)
                    .on_press(Event::Run(Command::Expiry { chat, enabled })),
            );
        }
        let query = self.query.trim().to_lowercase();
        let matches =
            !query.is_empty() && !c.title.to_lowercase().contains(&query) && self.jump.is_none();
        if matches {
            panel = panel.push(action("Show all messages", Event::Search(String::new())));
        }
        let mut feed = column![].spacing(14).width(Fill);
        if c.messages.is_empty() {
            feed = feed.push(container(text("No messages yet").color(MUTED)).padding(16))
        }
        let quote = |id| {
            c.messages.iter().find(|m| m.id == id).map(|m| {
                format!(
                    "{}  ·  {}",
                    m.author,
                    if m.body.is_empty() {
                        "Deleted".into()
                    } else {
                        short(&m.body, if narrow { 21 } else { 52 })
                    }
                )
            })
        };
        for m in c
            .messages
            .iter()
            .filter(|m| !matches || m.body.to_lowercase().contains(&query))
            .filter(|m| self.jump.is_none_or(|id| m.id >= id))
        {
            let own = m.author == self.inbox.user;
            let stamp = chrono::DateTime::from_timestamp(m.sent_at as i64, 0)
                .map(|t| {
                    t.with_timezone(&chrono::Local)
                        .format(if narrow { "%H:%M" } else { "%b %e   %H:%M" })
                        .to_string()
                })
                .unwrap_or_default();
            let mut header = row![
                text(&m.author)
                    .size(14)
                    .color(if own { ACCENT } else { WARM }),
                text(stamp).size(12).color(MUTED),
                space::horizontal()
            ]
            .align_y(iced::Center)
            .spacing(8);
            if !c.archived && !m.body.is_empty() {
                header = header.push(
                    button(text("Actions").size(13))
                        .style(button::text)
                        .padding(3)
                        .on_press(Event::Options(Some(m.id))),
                );
                header = header.push(
                    button(text("Reply").size(13))
                        .style(button::text)
                        .padding(3)
                        .on_press(Event::Reply(Some(m.id))),
                )
            }
            let mut bubble = column![header].spacing(5);
            if let Some(id) = m.reply_to
                && let Some(line) = quote(id)
            {
                bubble = bubble.push(
                    button(text(format!("↖  {line}")).size(14))
                        .style(secondary)
                        .on_press(Event::Jump(Some(id))),
                )
            }
            bubble = bubble.push(text(if m.body.is_empty() {
                "Message deleted"
            } else {
                &m.body
            }));
            if m.rich.edited {
                bubble = bubble.push(text("Edited").size(12).color(MUTED));
            }
            if let Some(file) = &m.rich.media {
                let id = m.id;
                if let Some(p) = self.picture.as_ref().filter(|p| p.message == id) {
                    bubble = bubble.push(
                        container(
                            iced::widget::image(p.frame())
                                .width(iced::Length::Shrink)
                                .height(iced::Length::Shrink)
                                .content_fit(iced::ContentFit::Contain),
                        )
                        .max_height(440),
                    );
                    let mut tools = row![action(
                        if p.original {
                            "Thumbnail"
                        } else {
                            "Open original"
                        },
                        Event::Media(Media::Open(id, !p.original))
                    )]
                    .spacing(6);
                    if p.animated() {
                        tools = tools.push(action(
                            if p.playing { "Pause GIF" } else { "Play GIF" },
                            Event::Media(Media::Play),
                        ))
                    }
                    bubble = bubble.push(tools.push(action("Close", Event::Media(Media::Close))));
                } else {
                    bubble = bubble.push(
                        row![
                            action("Preview", Event::Media(Media::Open(id, false))),
                            action("Open image", Event::Media(Media::Open(id, true))),
                            text(format!("{} KiB", file.bytes.div_ceil(1024)))
                                .color(MUTED)
                                .size(13)
                        ]
                        .spacing(6)
                        .align_y(iced::Center),
                    );
                }
            }
            if !m.rich.reactions.is_empty() {
                bubble = bubble.push(
                    text(
                        m.rich
                            .reactions
                            .iter()
                            .map(|(name, emoji)| format!("{} · {name}", reaction_label(emoji)))
                            .collect::<Vec<_>>()
                            .join("   "),
                    )
                    .size(14),
                );
            }
            if self.options == Some(m.id) && !m.body.is_empty() && !c.archived {
                let message = m.id;
                let close = action("Close", Event::Options(None));
                if self.confirming {
                    bubble = bubble.push(
                        row![
                            action(
                                "Delete for everyone",
                                Event::Run(Command::DeleteMessage { chat, message })
                            )
                            .style(button::danger),
                            close
                        ]
                        .spacing(6),
                    );
                } else if let Some(value) = &self.editing {
                    let save = (!value.trim().is_empty() && !self.busy).then(|| {
                        Event::Run(Command::Edit {
                            chat,
                            message,
                            body: value.clone(),
                        })
                    });
                    bubble = bubble
                        .push(
                            text_input("Edit message", value)
                                .id("edit")
                                .on_input(Event::Editing)
                                .on_submit_maybe(save.clone()),
                        )
                        .push(row![button("Save edit").on_press_maybe(save), close].spacing(6));
                } else {
                    let mut reactions = row![].spacing(4);
                    for emoji in epistle_protocol::REACTIONS {
                        reactions = reactions.push(action(
                            reaction_label(emoji),
                            Event::Run(Command::React {
                                chat,
                                message,
                                emoji: emoji.into(),
                            }),
                        ));
                    }
                    bubble = bubble.push(reactions.wrap());
                    let mut tools = row![close].spacing(6);
                    if own && m.rich.media.is_none() {
                        tools = tools.push(action("Edit", Event::Editing(m.body.clone())));
                    }
                    if own
                        || c.kind == Kind::Room
                            && (c.access.owner == self.inbox.user
                                || c.access.moderators.contains(&self.inbox.user))
                    {
                        tools = tools.push(action("Delete…", Event::Confirm));
                    }
                    bubble = bubble.push(tools);
                }
            }
            if own {
                let readers = c
                    .read
                    .iter()
                    .filter(|(user, id)| **id >= m.id && *user != &self.inbox.user)
                    .map(|(user, _)| user.as_str())
                    .collect::<Vec<_>>();
                if !readers.is_empty() {
                    bubble = bubble.push(
                        text(format!("Read by {}", readers.join(", ")))
                            .size(12)
                            .color(MUTED),
                    )
                }
            }
            let mark = self.jump == Some(m.id);
            let card = container(bubble)
                .padding([9, 14])
                .max_width(560)
                .width(iced::Length::FillPortion(4))
                .style(move |_| {
                    card(if mark {
                        color!(0x524331)
                    } else if own {
                        color!(0x204243)
                    } else {
                        PANEL
                    })
                });
            let gap = space::horizontal().width(iced::Length::FillPortion(1));
            feed = feed.push(if own {
                row![gap, card]
            } else {
                row![card, gap]
            })
        }
        let history = scrollable(feed).width(Fill).height(Fill);
        if self.jump.is_some() {
            panel = panel
                .push(history.id("original"))
                .push(action("Back to latest", Event::Jump(None)))
        } else {
            panel = panel.push(
                history
                    .id("latest")
                    .anchor_bottom()
                    .on_scroll(|v| Event::End(v.absolute_offset().y < 2.)),
            )
        }
        if !c.archived {
            let draft = self
                .prefs
                .drafts
                .get(&c.id)
                .map(String::as_str)
                .unwrap_or_default();
            let reply_to = self.prefs.replies.get(&c.id).copied();
            if let Some(line) = reply_to.and_then(quote) {
                panel = panel.push(
                    row![
                        text(format!("Reply to {line}"))
                            .size(14)
                            .color(ACCENT)
                            .width(Fill),
                        action("Cancel", Event::Reply(None))
                    ]
                    .align_y(iced::Center),
                )
            }
            let send = (!self.busy && !draft.trim().is_empty()).then(|| {
                Event::Run(Command::Send {
                    chat: c.id,
                    body: draft.to_owned(),
                    reply_to,
                })
            });
            panel = panel.push(
                row![
                    action("Paste image", Event::Media(Media::Choose(None))),
                    text_input("Write a message…", draft)
                        .id("draft")
                        .on_input(Event::Draft)
                        .on_submit_maybe(send.clone())
                        .padding(12),
                    button("Send").padding(12).on_press_maybe(send)
                ]
                .spacing(9),
            );
            if !narrow {
                panel = panel.push(
                    text("Drop image   ·   Ctrl Shift V   Paste image   ·   F2   Edit last")
                        .size(12)
                        .color(MUTED),
                )
            }
        }
        container(panel)
            .padding(if narrow { 12 } else { 22 })
            .height(Fill)
            .width(Fill)
            .into()
    }
}
