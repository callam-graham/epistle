use super::*;
use epistle_protocol::{CHUNK, MAX_MEDIA};
use iced::widget::image::Handle;
use image::{AnimationDecoder, ImageFormat};
use std::{
    io::{Cursor, Read},
    path::PathBuf,
    process::{Command as Process, Stdio},
    sync::Arc,
    time::Instant,
};

#[derive(Clone)]
pub struct Transfer {
    pub chat: u64,
    pub data: Arc<Vec<u8>>,
    id: String,
    pub offset: usize,
    pub running: bool,
    pub failed: bool,
}
#[derive(Clone)]
pub struct Picture {
    pub message: u64,
    pub original: bool,
    frames: Vec<(Handle, Duration)>,
    pub playing: bool,
    index: usize,
    start: Instant,
}
impl Picture {
    pub fn frame(&self) -> Handle {
        self.frames[self.index].0.clone()
    }
    pub fn animated(&self) -> bool {
        self.frames.len() > 1
    }
    pub fn advance(&mut self) {
        if self.playing && self.start.elapsed() >= self.frames[self.index].1 {
            self.index = (self.index + 1) % self.frames.len();
            self.start = Instant::now();
        }
    }
}
#[derive(Clone)]
pub enum Action {
    Choose(Option<PathBuf>),
    Ready(u64, Result<Arc<Vec<u8>>, String>),
    Send,
    Cancel,
    Progress(String, Result<usize, String>),
    Open(u64, bool),
    Loaded(u64, Result<Arc<Picture>, String>),
    Close,
    Play,
    Frame,
}
fn read(input: impl Read) -> Result<Arc<Vec<u8>>, String> {
    let mut data = vec![];
    input
        .take(MAX_MEDIA as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Cannot read image")?;
    if data.len() > MAX_MEDIA || data.is_empty() {
        return Err("Choose a JPEG, PNG or GIF up to 10 MiB.".into());
    }
    Ok(Arc::new(data))
}
fn choose(path: Option<PathBuf>) -> Result<Arc<Vec<u8>>, String> {
    if let Some(path) = path {
        if !path.is_file() {
            return Err("Choose an image file.".into());
        }
        return read(std::fs::File::open(path).map_err(|_| "Cannot open file")?);
    }
    for mime in ["image/gif", "image/png", "image/jpeg"] {
        for (tool, args) in [
            ("wl-paste", vec!["--no-newline", "--type", mime]),
            ("xclip", vec!["-selection", "clipboard", "-t", mime, "-o"]),
        ] {
            if let Ok(mut child) = Process::new(tool)
                .args(args)
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            {
                let result = read(child.stdout.take().unwrap());
                if child.wait().is_ok_and(|s| s.success()) {
                    return result;
                }
            }
        }
    }
    Err("No clipboard image. Drop a file or install wl-clipboard or xclip.".into())
}
fn decode(message: u64, original: bool, bytes: Vec<u8>) -> Result<Picture, String> {
    let mut frames = vec![];
    let bad = |_| "Invalid image".to_string();
    if image::guess_format(&bytes).map_err(bad)? == ImageFormat::Gif {
        let gif = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).map_err(bad)?;
        for frame in gif.into_frames().take(120) {
            let frame = frame.map_err(bad)?;
            let (n, d) = frame.delay().numer_denom_ms();
            let buf = frame.into_buffer();
            frames.push((
                Handle::from_rgba(buf.width(), buf.height(), buf.into_raw()),
                Duration::from_millis((n / d).max(30) as u64),
            ));
        }
    } else {
        let buf = image::load_from_memory(&bytes).map_err(bad)?.into_rgba8();
        frames.push((
            Handle::from_rgba(buf.width(), buf.height(), buf.into_raw()),
            Duration::ZERO,
        ));
    }
    if frames.is_empty() {
        return Err("Empty image".into());
    }
    Ok(Picture {
        message,
        original,
        frames,
        index: 0,
        playing: false,
        start: Instant::now(),
    })
}

impl App {
    pub fn media(&mut self, action: Action) -> Task<Event> {
        use Action::*;
        let chat = self.selected;
        match action {
            Choose(path)
                if self.page == Page::Chat
                    && self.current().is_some_and(|c| !c.archived)
                    && self.transfer.is_none() =>
            {
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || choose(path))
                            .await
                            .unwrap_or_else(|_| Err("Cannot load image".into()))
                    },
                    move |r| Event::Media(Ready(chat, r)),
                );
            }
            Ready(id, result) if id == chat && self.transfer.is_none() => match result {
                Ok(data) => {
                    self.error.clear();
                    self.transfer = Some(Transfer {
                        chat,
                        data,
                        id: uuid::Uuid::new_v4().to_string(),
                        offset: 0,
                        running: false,
                        failed: false,
                    })
                }
                Err(e) => self.error = e,
            },
            Cancel => self.transfer = None,
            Send if let Some(t) = self.transfer.as_mut()
                && let Some(s) = self.session.clone() =>
            {
                self.error.clear();
                t.running = true;
                let id = t.id.clone();
                let key = id.clone();
                let offset = t.offset;
                let total = t.data.len();
                let part = t.data[offset..total.min(offset + CHUNK)].to_vec();
                let dest = t.chat;
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            s.upload_chunk(dest, &key, offset, total, part)
                        })
                        .await
                        .unwrap_or_else(|_| Err("Transfer interrupted".into()))
                    },
                    move |r| Event::Media(Progress(id.clone(), r)),
                );
            }
            Progress(id, r)
                if let Some(t) = self.transfer.as_mut()
                    && t.id == id =>
            {
                match r {
                    Ok(n) if n == t.data.len() => {
                        self.transfer = None;
                        return self.update(Event::Run(Command::Sync));
                    }
                    Ok(n) => {
                        t.offset = n;
                        return self.media(Send);
                    }
                    Err(e) => {
                        t.running = false;
                        t.failed = true;
                        self.error = e;
                    }
                }
            }
            Open(message, original) if let Some(s) = self.session.clone() => {
                self.notice = "Loading image…".into();
                return Task::perform(
                    async move {
                        tokio::task::spawn_blocking(move || {
                            decode(message, original, s.media(chat, message, original)?)
                                .map(Arc::new)
                        })
                        .await
                        .unwrap_or_else(|_| Err("Cannot display image".into()))
                    },
                    move |r| Event::Media(Loaded(chat, r)),
                );
            }
            Loaded(id, result) if id == chat => {
                self.notice.clear();
                match result {
                    Ok(p)
                        if self.current().is_some_and(|c| {
                            c.messages
                                .iter()
                                .any(|m| m.id == p.message && m.rich.media.is_some())
                        }) =>
                    {
                        self.picture = Some(Arc::unwrap_or_clone(p));
                        self.error.clear()
                    }
                    Err(e) => self.error = e,
                    _ => (),
                }
            }
            Close => self.picture = None,
            Play if let Some(p) = self.picture.as_mut() => p.playing = !p.playing,
            Frame if let Some(p) = self.picture.as_mut() => p.advance(),
            _ => (),
        }
        Task::none()
    }
}
