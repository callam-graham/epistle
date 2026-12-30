use super::*;
use epistle_protocol::{CHUNK, MAX_MEDIA};
use std::{fs, io::Read};

impl Session {
    /// Reuse the same random id and immutable bytes when resuming a transfer.
    pub fn upload_chunk(
        &self,
        chat: u64,
        id: &str,
        offset: usize,
        total: usize,
        bytes: Vec<u8>,
    ) -> Result<usize, String> {
        if Uuid::parse_str(id).is_err()
            || bytes.is_empty()
            || bytes.len() > CHUNK
            || total > MAX_MEDIA
            || offset > total
            || offset + bytes.len() > total
        {
            return Err("Invalid image or size (10 MiB maximum)".into());
        }
        let response = self
            .http
            .post(format!(
                "{}/v2/upload/{chat}/{id}/{offset}/{total}",
                self.url
            ))
            .bearer_auth(&self.token)
            .body(bytes)
            .send()
            .map_err(|_| "Transfer interrupted")?;
        if response.status().as_u16() == 422 {
            return Err("Unsupported or malformed image. Choose a JPEG, PNG or GIF.".into());
        }
        let next = response
            .error_for_status()
            .and_then(|r| r.json::<usize>())
            .map_err(|_| "Upload refused")?;
        if next > total || next == offset {
            return Err("Invalid transfer offset".into());
        }
        self.dirty.store(true, Ordering::Release);
        Ok(next)
    }

    pub fn media(&self, chat: u64, message: u64, original: bool) -> Result<Vec<u8>, String> {
        self.load_media(chat, message, original)
            .map_err(|_| "Image unavailable".into())
    }
    fn load_media(&self, chat: u64, message: u64, original: bool) -> Result<Vec<u8>, Error> {
        let _lock = self.lock.lock().map_err(|_| "busy")?;
        let cache = Cache::load(&self.db)?;
        let media = cache
            .inbox
            .chats
            .iter()
            .find(|c| c.id == chat)
            .and_then(|c| c.messages.iter().find(|m| m.id == message))
            .and_then(|m| m.rich.media.as_ref())
            .ok_or("unavailable")?;
        let variant = if original { "original" } else { "thumb" };
        let filename = format!("{}-{variant}", media.key);
        if media.key.len() != 64 || !media.key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invalid key".into());
        }
        let path = self.media_root.join(filename);
        if let Ok(bytes) = fs::read(&path) {
            return Ok(bytes);
        }
        let mut bytes = Vec::new();
        self.http
            .get(format!("{}/v2/media/{chat}/{message}/{variant}", self.url))
            .bearer_auth(&self.token)
            .send()?
            .error_for_status()?
            .take(MAX_MEDIA as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.is_empty()
            || bytes.len() > MAX_MEDIA
            || original && bytes.len() as u64 != media.bytes
        {
            return Err("invalid size".into());
        }
        fs::create_dir_all(&self.media_root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.media_root, fs::Permissions::from_mode(0o700))?;
        }
        let tmp = self.media_root.join("writing");
        fs::write(&tmp, &bytes)?;
        fs::rename(tmp, path)?;
        self.trim_media(&cache.inbox);
        Ok(bytes)
    }

    pub(super) fn trim_media(&self, inbox: &Inbox) {
        let Ok(files) = fs::read_dir(&self.media_root) else {
            return;
        };
        let keys: std::collections::HashSet<_> = inbox
            .chats
            .iter()
            .flat_map(|c| &c.messages)
            .filter_map(|m| m.rich.media.as_ref().map(|a| a.key.as_str()))
            .collect();
        let mut files: Vec<_> = files
            .flatten()
            .filter_map(|f| {
                let meta = f.metadata().ok()?;
                Some((meta.modified().ok()?, meta.len(), f.path()))
            })
            .collect();
        files.sort_unstable_by_key(|f| std::cmp::Reverse(f.0));
        let mut size = 0;
        for (_, len, path) in files {
            let key = path.file_name().unwrap().to_string_lossy();
            if !keys.contains(key.split('-').next().unwrap()) || size + len > 64 * 1024 * 1024 {
                let _ = fs::remove_file(path);
            } else {
                size += len;
            }
        }
    }
}
