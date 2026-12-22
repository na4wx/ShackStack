//! Stations connected to before, with their access tokens, so they can be picked from a list.
//! Kept in one file that only this user can read. The tokens in it are not encrypted.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Station {
    address: String,
    token: String,
}

/// The list in its file, most recently used first.
pub struct Saved(PathBuf);

impl Saved {
    pub fn new(path: PathBuf) -> Self {
        Self(path)
    }

    fn read(&self) -> Vec<Station> {
        std::fs::read(&self.0).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// The tokens stay here: only addresses are listed.
    pub fn addresses(&self) -> Vec<String> {
        self.read().into_iter().map(|s| s.address).collect()
    }

    pub fn token(&self, address: &str) -> Option<String> {
        self.read().into_iter().find(|s| s.address == address).map(|s| s.token)
    }

    pub fn remember(&self, address: &str, token: &str) -> std::io::Result<()> {
        let mut list = self.read();
        list.retain(|s| s.address != address);
        list.insert(0, Station { address: address.into(), token: token.into() });
        self.write(&list)
    }

    pub fn forget(&self, address: &str) -> std::io::Result<()> {
        let mut list = self.read();
        list.retain(|s| s.address != address);
        self.write(&list)
    }

    fn write(&self, list: &[Station]) -> std::io::Result<()> {
        if let Some(dir) = self.0.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let new = self.0.with_extension("new");
        let _ = std::fs::remove_file(&new);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&new)?;
        file.write_all(&serde_json::to_vec_pretty(list)?)?;
        file.sync_all()?;
        std::fs::rename(&new, &self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stations_are_remembered_latest_first_and_can_be_forgotten() {
        let dir = std::env::temp_dir().join(format!("shackstack-saved-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let saved = Saved::new(dir.join("stations.json"));
        assert!(saved.addresses().is_empty());
        saved.remember("10.0.0.2:14747", "first").unwrap();
        saved.remember("10.0.0.3:14747", "second").unwrap();
        saved.remember("10.0.0.2:14747", "changed").unwrap();
        assert_eq!(saved.addresses(), ["10.0.0.2:14747", "10.0.0.3:14747"]);
        assert_eq!(saved.token("10.0.0.2:14747").as_deref(), Some("changed"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.join("stations.json")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        saved.forget("10.0.0.2:14747").unwrap();
        assert_eq!(saved.addresses(), ["10.0.0.3:14747"]);
        assert_eq!(saved.token("10.0.0.2:14747"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
