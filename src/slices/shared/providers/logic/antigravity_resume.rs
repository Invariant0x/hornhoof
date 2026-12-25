//! Antigravity owns the transcript. Keep only its ID per agent inside this profile's home.
use super::{
    NativeLane,
    antigravity_journal::{BRAIN, FULL},
};
use std::path::{Path, PathBuf};

impl NativeLane {
    fn agy_marker(&self) -> Option<PathBuf> {
        if self.copy.is_some() || !super::super::mirror::agent_id(&self.agent) {
            return None;
        }
        let reset = app_core::exclusion::memory_reset_at(&self.agent);
        if reset > 0
            && self
                .since
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_millis()
                < u128::from(reset)
        {
            return None;
        }
        let mut suffix = if reset > 0 {
            format!("-{reset}")
        } else {
            String::new()
        };
        // Each line has a conversation of its own.
        if self.crew {
            suffix.push_str("-crew");
        }
        Some(self.home_rel.join(format!(
            ".hornhoof-antigravity-{}{suffix}.conversation",
            self.agent
        )))
    }

    /// Never use the profile-wide most recent conversation. A missing journal starts a fresh chat.
    pub(super) fn agy_conversation(&self) -> Option<String> {
        let marker = self.agy_marker()?;
        let meta = self.home_dir.stat(&marker).ok()?;
        if !meta.is_file() || meta.len > 102 {
            return None;
        }
        let text = self.home_dir.read_to_string(marker).ok()?;
        let id = text.trim();
        if id.starts_with('-') || !super::super::mirror::agent_id(id) {
            return None;
        }
        let journal = self.home_rel.join(BRAIN).join(id).join(FULL);
        self.home_dir
            .stat(journal)
            .ok()?
            .is_file()
            .then(|| id.to_owned())
    }

    /// Only a uniquely matched USER_INPUT written after our paste may establish this binding.
    pub(super) fn remember_agy(&self, journal: &Path) {
        let Some(marker) = self.agy_marker() else {
            return;
        };
        let brain = self.home_rel.join(BRAIN);
        let Some(id) = journal
            .strip_prefix(brain)
            .ok()
            .and_then(|p| p.iter().next())
            .and_then(|id| id.to_str())
        else {
            return;
        };
        if !id.starts_with('-')
            && super::super::mirror::agent_id(id)
            && self.agy_conversation().as_deref() != Some(id)
        {
            let _ = self.home_dir.write(marker, id.as_bytes(), 0o600);
        }
    }
}
