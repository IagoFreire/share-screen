//! Who already got through the "em quem você votou?" poll (voteMemory.ts), so each
//! Discord user answers once on this PC instead of on every launch. Only a pass is
//! remembered, never which candidate, and only on this PC. Logging out forgets it.

use std::collections::BTreeSet;
use std::path::PathBuf;

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Stored {
    passed: BTreeSet<String>,
}

pub struct VoteMemory {
    path: PathBuf,
}

impl VoteMemory {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    fn load(&self) -> Stored {
        std::fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    fn save(&self, stored: &Stored) {
        // Not remembered: the poll just asks again next launch.
        if let Ok(bytes) = serde_json::to_vec(stored) {
            let _ = std::fs::write(&self.path, bytes);
        }
    }

    pub fn has_passed(&self, user_id: &str) -> bool {
        self.load().passed.contains(user_id)
    }

    pub fn remember(&self, user_id: &str) {
        let mut stored = self.load();
        if stored.passed.insert(user_id.to_owned()) {
            self.save(&stored);
        }
    }

    pub fn forget(&self, user_id: &str) {
        let mut stored = self.load();
        if stored.passed.remove(user_id) {
            self.save(&stored);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_forgets_each_user() {
        let path = std::env::temp_dir().join(format!("janja-vote-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let memory = VoteMemory::new(path.clone());
        assert!(!memory.has_passed("1"));
        memory.remember("1");
        memory.remember("2");
        assert!(memory.has_passed("1"));
        memory.forget("1");
        assert!(!memory.has_passed("1"));
        assert!(memory.has_passed("2"));
        let _ = std::fs::remove_file(&path);
    }
}
