//! Blocking API. Call on a worker thread on all platforms.
use epistle_protocol::{Command, Inbox};
use reqwest::blocking::Client;

#[derive(Clone)]
pub struct Session {
    http: Client,
    url: String,
    token: String,
}
impl Session {
    pub fn new(server: String, token: String) -> Result<Self, String> {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(12))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self {
            http,
            url: format!("{}/v1/chat", server.trim_end_matches('/')),
            token: token.trim().to_owned(),
        })
    }
    pub fn request(&self, cmd: &Command) -> Result<Inbox, String> {
        let r = self
            .http
            .post(&self.url)
            .bearer_auth(&self.token)
            .json(cmd)
            .send()
            .map_err(|e| e.to_string())?;
        if !r.status().is_success() {
            return Err(format!("Request failed ({})", r.status()));
        }
        r.json().map_err(|e| e.to_string())
    }
}
