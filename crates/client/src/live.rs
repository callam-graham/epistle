//! A live notification is only a hint. HTTP replay owns the cursor.
use std::{
    sync::{
        Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tungstenite::{
    client::{IntoClientRequest, connect_with_config},
    stream::MaybeTlsStream,
};

pub(super) fn listen(url: &str, token: &str, dirty: Weak<AtomicBool>) {
    let Ok(mut req) = format!("{}/v2/live", url.replacen("http", "ws", 1)).into_client_request()
    else {
        return;
    };
    let Ok(auth) = format!("Bearer {token}").parse() else {
        return;
    };
    req.headers_mut().insert("authorization", auth);
    std::thread::spawn(move || {
        while dirty.strong_count() > 0 {
            if let Ok((mut socket, _)) = connect_with_config(req.clone(), None, 0) {
                let tcp = match socket.get_mut() {
                    MaybeTlsStream::Plain(t) => t,
                    MaybeTlsStream::Rustls(t) => &t.sock,
                    _ => return,
                };
                if tcp.set_read_timeout(Some(Duration::from_secs(2))).is_err() {
                    return;
                }
                while dirty.strong_count() > 0 {
                    match socket.read() {
                        Ok(m) if m.is_close() => break,
                        Ok(_) => {
                            if let Some(flag) = dirty.upgrade() {
                                flag.store(true, Ordering::Release)
                            }
                        }
                        Err(tungstenite::Error::Io(e))
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) =>
                        {
                            continue;
                        }
                        Err(_) => break,
                    }
                }
                if let Some(flag) = dirty.upgrade() {
                    flag.store(true, Ordering::Release)
                }
            }
            std::thread::sleep(Duration::from_secs(3));
        }
    });
}
