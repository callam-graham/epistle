use super::*;
use axum::{body::Bytes, extract::Path};
use epistle_protocol::{CHUNK, MAX_MEDIA, Media};
use epistle_server::Store;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::{
    collections::HashSet,
    fs,
    io::{Cursor, Write},
};

fn preview(bytes: &[u8]) -> Option<(String, Vec<u8>)> {
    let format = image::guess_format(bytes).ok()?;
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::Png
    ) {
        return None;
    }
    let reader = || ImageReader::with_format(Cursor::new(bytes), format);
    let (w, h) = reader().into_dimensions().ok()?;
    let pixels = w as u64 * h as u64;
    if pixels == 0 || w > 8192 || h > 8192 || pixels > 16_000_000 {
        return None;
    }
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    let img = match format {
        ImageFormat::Gif => {
            let mut gif = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
            gif.set_limits(limits).ok()?;
            let mut first = None;
            for (i, frame) in gif.into_frames().enumerate() {
                if i >= 120 || (i + 1) as u64 * pixels > 24_000_000 {
                    return None;
                }
                let frame = frame.ok()?;
                if i == 0 {
                    first = Some(DynamicImage::ImageRgba8(frame.into_buffer()));
                }
            }
            first?
        }
        ImageFormat::Png => {
            let mut png = image::codecs::png::PngDecoder::new(Cursor::new(bytes)).ok()?;
            if png.is_apng().ok()? {
                return None;
            }
            png.set_limits(limits).ok()?;
            DynamicImage::from_decoder(png).ok()?
        }
        _ => {
            let mut reader = reader();
            reader.limits(limits);
            reader.decode().ok()?
        }
    };
    let mut output = Cursor::new(Vec::new());
    img.thumbnail(384, 384)
        .write_to(&mut output, ImageFormat::Png)
        .ok()?;
    Some((format.to_mime_type().into(), output.into_inner()))
}

fn storage_error(_: std::io::Error) -> Code {
    Code::INTERNAL_SERVER_ERROR
}
fn allowed(c: &epistle_protocol::Chat, user: &str) -> bool {
    c.visible(user) && !c.access.expires.is_some_and(|t| t <= now())
}

pub async fn upload(
    State(s): State<Shared>,
    h: HeaderMap,
    Path((chat, id, offset, total)): Path<(u64, String, usize, usize)>,
    chunk: Bytes,
) -> Result<Json<usize>, Code> {
    if uuid::Uuid::parse_str(&id).is_err()
        || total == 0
        || total > MAX_MEDIA
        || offset > total
        || chunk.is_empty()
        || chunk.len() > CHUNK
        || offset + chunk.len() > total
    {
        return Err(Code::BAD_REQUEST);
    }
    // Keep ownership of the staging file through validation and commit,
    // including when a peer disconnects during a write.
    s.identity(&h)?;
    tokio::spawn(async move {
        let _guard = s.uploads.lock().await;
        let (device, user) = s.identity(&h)?;
        let key = digest(&format!("{device}:{chat}:{id}:{total}"));
        let receipt = format!("media:{key}");

        {
            let data = s.data.lock().await;
            if !data
                .store
                .chats
                .iter()
                .any(|c| c.id == chat && allowed(c, &user) && !c.archived)
            {
                return Err(Code::FORBIDDEN);
            }
            if data.receipts.contains_key(&receipt) {
                return Ok(Json(total));
            }
        }
        let root = s.root.join("media");
        let part = root.join(format!("{key}.part"));
        let len = tokio::fs::metadata(&part)
            .await
            .map(|v| v.len() as usize)
            .unwrap_or(0);
        if len != offset && len < total {
            return Ok(Json(len));
        }
        if len == offset {
            use tokio::io::AsyncWriteExt;
            let mut file = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part)
                .await
                .map_err(storage_error)?;
            file.write_all(&chunk).await.map_err(storage_error)?;
            file.flush().await.map_err(storage_error)?;
            if len + chunk.len() < total {
                return Ok(Json(len + chunk.len()));
            }
        }
        let original = root.join(&key);
        let thumb = root.join(format!("{key}.png"));
        let mime = tokio::task::spawn_blocking(move || {
            let bytes = fs::read(&part).map_err(storage_error)?;
            let Some((mime, preview)) = preview(&bytes) else {
                let _ = fs::remove_file(part);
                return Err(Code::UNPROCESSABLE_ENTITY);
            };
            let mut file = fs::File::create(thumb).map_err(storage_error)?;
            file.write_all(&preview).map_err(storage_error)?;
            file.sync_all().map_err(storage_error)?;
            fs::File::open(&part)
                .and_then(|f| f.sync_all())
                .map_err(storage_error)?;
            fs::rename(part, original).map_err(storage_error)?;
            Ok(mime)
        })
        .await
        .map_err(|_| Code::UNPROCESSABLE_ENTITY)??;

        let mut data = s.data.lock().await;
        s.identity(&h)?;
        let c = data
            .store
            .chats
            .iter()
            .find(|c| c.id == chat && allowed(c, &user) && !c.archived)
            .ok_or(Code::FORBIDDEN)?;
        let mut store = Store {
            next: data.store.next,
            chats: vec![c.clone()],
        };
        let body = if mime == "image/gif" { "GIF" } else { "Photo" };
        store
            .apply(
                &user,
                Command::Send {
                    chat,
                    body: body.into(),
                    reply_to: None,
                },
                now(),
            )
            .map_err(|_| Code::FORBIDDEN)?;
        store.chats[0].messages.last_mut().unwrap().rich.media = Some(Media {
            key,
            mime,
            bytes: total as u64,
        });
        data.persist(&s.db, store, chat, Some((receipt, String::new())))
            .await?;
        s.changes.send_replace(());
        if let Some(push) = &s.push
            && let Ok(registry) = Registry::load(&s.root)
            && let Some(c) = data.store.chats.iter().find(|c| c.id == chat)
        {
            push.notify(&registry, c, &user);
        }
        Ok(Json(total))
    })
    .await
    .map_err(|_| Code::INTERNAL_SERVER_ERROR)?
}

pub async fn download(
    State(s): State<Shared>,
    h: HeaderMap,
    Path((chat, message, variant)): Path<(u64, u64, String)>,
) -> Result<impl axum::response::IntoResponse, Code> {
    let media = {
        let data = s.data.lock().await;
        let (_, user) = s.identity(&h)?;
        let c = data
            .store
            .chats
            .iter()
            .find(|c| c.id == chat && allowed(c, &user))
            .ok_or(Code::FORBIDDEN)?;
        let floor = c.access.since.get(&user).copied().unwrap_or_default();
        c.messages
            .iter()
            .find(|m| m.id == message && m.id > floor && !m.body.is_empty())
            .and_then(|m| m.rich.media.clone())
            .ok_or(Code::NOT_FOUND)?
    };
    let (name, mime) = match variant.as_str() {
        "thumb" => (format!("{}.png", media.key), "image/png".to_string()),
        "original" => (media.key, media.mime),
        _ => return Err(Code::NOT_FOUND),
    };
    let bytes = tokio::fs::read(s.root.join("media").join(name))
        .await
        .map_err(|_| Code::NOT_FOUND)?;
    Ok((
        [
            ("content-type", mime),
            ("cache-control", "private, no-store".into()),
            ("x-content-type-options", "nosniff".into()),
        ],
        bytes,
    ))
}

pub async fn clean(s: &Shared) {
    let _guard = s.uploads.lock().await;
    let live: HashSet<_> = s
        .data
        .lock()
        .await
        .store
        .chats
        .iter()
        .flat_map(|c| &c.messages)
        .filter_map(|m| m.rich.media.as_ref().map(|a| a.key.clone()))
        .collect();
    let Ok(mut files) = tokio::fs::read_dir(s.root.join("media")).await else {
        return;
    };
    while let Ok(Some(file)) = files.next_entry().await {
        let name = file.file_name();
        let Some(name) = name.to_str() else { continue };
        let key = name
            .strip_suffix(".part")
            .or_else(|| name.strip_suffix(".png"))
            .unwrap_or(name);
        if key.len() != 64 || !key.bytes().all(|b| b.is_ascii_hexdigit()) || live.contains(key) {
            continue;
        }
        if name.ends_with(".part")
            && !file
                .metadata()
                .await
                .ok()
                .and_then(|m| m.modified().ok()?.elapsed().ok())
                .is_some_and(|age| age.as_secs() > 86400)
        {
            continue;
        }
        let _ = tokio::fs::remove_file(file.path()).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bound_animation_and_dimensions() {
        let mut buf = vec![];
        {
            let mut encoder = image::codecs::gif::GifEncoder::new(&mut buf);
            for _ in 0..121 {
                encoder
                    .encode_frame(image::Frame::new(image::RgbaImage::new(1, 1)))
                    .unwrap();
            }
        }
        assert!(preview(&buf).is_none());
        let mut buf = Cursor::new(Vec::new());
        DynamicImage::new_rgb8(8193, 1)
            .write_to(&mut buf, ImageFormat::Png)
            .unwrap();
        assert!(preview(buf.get_ref()).is_none());
        assert!(preview(b"GIF89a").is_none());
    }
}
