use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::Path,
};
use uuid::Uuid;

pub fn digest(s: &str) -> String {
    format!("{:x}", Sha256::digest(s))
}
pub fn now() -> u64 {
    std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs()
}
#[derive(Default, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default)]
    pub endpoints: BTreeMap<String, String>,
    pub users: BTreeSet<String>,
    pub devices: BTreeMap<String, String>,
    codes: BTreeMap<String, (String, u64)>,
}
impl Registry {
    pub fn load(root: &Path) -> io::Result<Self> {
        Ok(serde_json::from_slice(&fs::read(
            root.join("devices.json.v2"),
        )?)?)
    }
    pub fn update<T>(
        root: &Path,
        change: impl FnOnce(&mut Self) -> io::Result<T>,
    ) -> io::Result<T> {
        fs::create_dir_all(root)?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(root.join("devices.lock"))?;
        lock.lock()?;
        let mut r = match Self::load(root) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Self::default(),
            v => v?,
        };
        r.codes.retain(|_, (_, expires)| *expires > now());
        let result = change(&mut r)?;
        let tmp = root.join("devices.tmp");
        let file = fs::File::options()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(&tmp)?;
        serde_json::to_writer(&file, &r)?;
        file.sync_all()?;
        fs::rename(tmp, root.join("devices.json.v2"))?;
        fs::File::open(root)?.sync_all()?;
        Ok(result)
    }
    pub fn issue(&mut self, user: &str) -> io::Result<String> {
        if !self.users.contains(user) {
            return Err(io::Error::other("unknown user"));
        }
        let code = Uuid::new_v4().simple().to_string();
        self.codes.insert(digest(&code), (user.into(), now() + 300));
        Ok(code)
    }
    pub fn redeem(&mut self, code: &str) -> io::Result<String> {
        let (user, _) = self
            .codes
            .remove(&digest(code))
            .ok_or(io::Error::other("invalid code"))?;
        let token = Uuid::new_v4().simple().to_string();
        self.devices.insert(digest(&token), user);
        Ok(token)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn expired_pairing_code() {
        let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
        Registry::update(&root, |r| {
            r.codes.insert(digest("expired"), ("a".into(), now() - 1));
            Ok(())
        })
        .unwrap();
        assert!(Registry::update(&root, |r| r.redeem("expired")).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
