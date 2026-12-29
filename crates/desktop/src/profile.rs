use epistle_client::Session;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Preferences {
    pub drafts: BTreeMap<u64, String>,
    pub replies: BTreeMap<u64, u64>,
    pub muted: BTreeSet<u64>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Profile {
    pub server: String,
    pub token: String,
}
pub fn directory() -> PathBuf {
    std::env::var_os("EPISTLE_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share/epistle")
        })
}
impl Profile {
    pub fn load() -> Result<Option<Self>, String> {
        if let Some(path) = std::env::var_os("EPISTLE_TOKEN_FILE") {
            return Ok(Some(Self {
                server: std::env::var("EPISTLE_SERVER").unwrap_or("http://127.0.0.1:8484".into()),
                token: fs::read_to_string(path).map_err(|e| e.to_string())?,
            }));
        }

        let path = directory().join("device.json");
        if !path.exists() {
            return Ok(None);
        }
        let saved: Self = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if let Ok(server) = std::env::var("EPISTLE_SERVER")
            && server != saved.server
        {
            return Ok(None);
        }
        Ok(Some(saved))
    }
    fn save(&self, root: &Path) -> std::io::Result<()> {
        fs::create_dir_all(root)?;
        let temp = root.join(format!(".device-{}.tmp", std::process::id()));
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&temp)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        fs::rename(temp, root.join("device.json"))
    }
    pub fn connect(mut self, pair: bool) -> Result<(Session, Preferences), String> {
        let root = directory();
        if pair {
            self.token = Session::pair(&self.server, &self.token)?;
            self.save(&root)
                .map_err(|e| format!("Could not save the device credential: {e}"))?;
        }
        let session = Session::open(self.server, self.token, &root).map_err(|e| e.to_string())?;
        let prefs = session.preferences().map_err(|e| e.to_string())?;
        Ok((session, prefs))
    }
}
