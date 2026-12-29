//! Only wake a configured distributor. No account IDs or message text leave Epistle.
use super::*;
use reqwest::{Client, Url};

pub struct Push {
    base: Url,
    client: Client,
}
impl Push {
    pub fn new(base: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let base = Url::parse(base)?;
        if !matches!(base.scheme(), "http" | "https")
            || !base.path().ends_with('/')
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err("push base must be an HTTP(S) prefix ending with /".into());
        }
        Ok(Self {
            base,
            client: Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(6))
                .build()?,
        })
    }
    fn allowed(&self, raw: &str) -> Option<Url> {
        let url = Url::parse(raw).ok()?;
        (url.origin() == self.base.origin()
            && url.path().starts_with(self.base.path())
            && url.path() != self.base.path()
            && url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && raw.len() < 4096)
            .then_some(url)
    }
    pub fn notify(&self, r: &Registry, c: &epistle_protocol::Chat, sender: &str) {
        if c.kind == epistle_protocol::Kind::Quick {
            return;
        }
        for (device, endpoint) in &r.endpoints {
            if r.devices
                .get(device)
                .is_some_and(|u| u != sender && c.visible(u))
                && let Some(url) = self.allowed(endpoint)
            {
                let client = self.client.clone();
                tokio::spawn(async move {
                    if !client
                        .post(url)
                        .header("TTL", "120")
                        .header("Content-Type", "application/octet-stream")
                        .body("sync")
                        .send()
                        .await
                        .is_ok_and(|r| r.status().is_success())
                    {
                        eprintln!("UnifiedPush wakeup failed");
                    }
                });
            }
        }
    }
}
pub async fn register(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(v): Json<Value>,
) -> Result<Code, Code> {
    let (device, _) = s.identity(&h)?;
    let endpoint = v["endpoint"].as_str().ok_or(Code::BAD_REQUEST)?;
    if !endpoint.is_empty() && s.push.as_ref().and_then(|p| p.allowed(endpoint)).is_none() {
        return Err(Code::FORBIDDEN);
    }
    Registry::update(&s.root, |r| {
        if !r.devices.contains_key(&device) {
            return Err(std::io::Error::other("revoked"));
        }
        if endpoint.is_empty() {
            r.endpoints.remove(&device);
        } else {
            r.endpoints.insert(device, endpoint.into());
        }
        Ok(())
    })
    .map_err(|_| Code::SERVICE_UNAVAILABLE)?;
    Ok(Code::NO_CONTENT)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_destination() {
        let p = Push::new("https://push.example/up/").unwrap();
        assert!(p.allowed("https://push.example/up/device").is_some());
        for url in [
            "https://other.example/up/device",
            "http://push.example/up/device",
            "https://push.example/up/../private",
            "https://push.example:444/up/device",
        ] {
            assert!(p.allowed(url).is_none())
        }
    }
}
