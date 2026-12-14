//! Named station profiles, stored with the logbook's settings.

use crate::Station;
use shackstack_domain::protocol::{Macro, Profile, Reply, StationError};

const LIST: &str = "station.profiles";
const ACTIVE: &str = "station.active-profile";

impl Station {
    pub(crate) fn macros(&self) -> Result<Vec<Macro>, StationError> {
        let stored = self.kv().load_draft("station.macros")?.and_then(|t| serde_json::from_str(&t).ok());
        Ok(stored.unwrap_or_else(|| {
            shackstack_domain::macros::DEFAULTS
                .iter()
                .map(|(label, template)| Macro { label: (*label).into(), template: (*template).into() })
                .collect()
        }))
    }

    pub(crate) fn save_macros(&mut self, macros: Vec<Macro>) -> Result<Vec<Macro>, StationError> {
        let bad = |m: &str| StationError::new("macro", m);
        if macros.len() > 40 || macros.iter().any(|m| m.label.len() > 20 || m.template.len() > 500) {
            return Err(bad("Up to 40 macros of 500 characters."));
        }
        let text = serde_json::to_string(&macros).map_err(|e| bad(&e.to_string()))?;
        self.kv().save_draft("station.macros", &text)?;
        Ok(macros)
    }

    pub(crate) fn profiles(&self) -> Result<Vec<Profile>, StationError> {
        match self.kv().load_draft(LIST)? {
            Some(text) => serde_json::from_str(&text)
                .map_err(|e| StationError::new("profile", format!("Stored profiles are unreadable: {e}"))),
            None => Ok(Vec::new()),
        }
    }

    fn store(&self, list: &[Profile]) -> Result<(), StationError> {
        let text = serde_json::to_string(list).map_err(|e| StationError::new("profile", e.to_string()))?;
        self.kv().save_draft(LIST, &text)
    }

    /// Loads the last active profile. Devices are not opened and nothing is armed.
    pub(crate) fn restore_profile(&mut self) -> Result<(), StationError> {
        if let Some(name) = self.kv().load_draft(ACTIVE)? {
            if let Some(found) = self.profiles()?.into_iter().find(|p| p.name == name) {
                *self.profile_mut() = found;
            }
        }
        Ok(())
    }

    pub(crate) fn save_profile(&mut self, mut p: Profile) -> Result<Reply, StationError> {
        let bad = |m: &str| Err(StationError::new("profile", m));
        p.name = p.name.trim().to_string();
        p.callsign = p.callsign.trim().to_ascii_uppercase();
        p.grid = p.grid.trim().to_string();
        if p.name.is_empty() || p.name.len() > 40 {
            return bad("Give the profile a name of 1-40 characters.");
        }
        let call_ok = p.callsign.is_empty()
            || (p.callsign.len() <= 16 && p.callsign.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'/'));
        if !call_ok {
            return bad("Callsign may contain letters, digits and '/'.");
        }
        if !p.grid.is_empty() && shackstack_domain::geo::grid_center(&p.grid).is_none() {
            return bad("Grid must be a 4 or 6 character Maidenhead locator.");
        }
        let mut list = self.profiles()?;
        list.retain(|x| x.name != p.name);
        list.push(p.clone());
        list.sort_by(|a, b| a.name.cmp(&b.name));
        self.store(&list)?;
        self.kv().save_draft(ACTIVE, &p.name)?;
        *self.profile_mut() = p;
        Ok(Reply::Profiles(list))
    }

    pub(crate) fn delete_profile(&mut self, name: &str) -> Result<Reply, StationError> {
        let mut list = self.profiles()?;
        list.retain(|x| x.name != name);
        self.store(&list)?;
        if self.profile_mut().name == name {
            *self.profile_mut() = Profile::default();
        }
        Ok(Reply::Profiles(list))
    }

    pub(crate) fn activate_profile(&mut self, name: &str) -> Result<(), StationError> {
        let found = self
            .profiles()?
            .into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| StationError::new("profile", "No such profile."))?;
        self.release_hardware()?;
        self.kv().save_draft(ACTIVE, &found.name)?;
        if !found.rig_address.is_empty() && !found.rig_model.is_empty() {
            // Unusable radio settings leave the radio disconnected.
            let _ = self.connect_rig(
                &found.rig_model,
                &found.rig_address,
                found.rig_baud,
                &found.ptt_method,
                &found.ptt_port,
                found.rts_high,
            );
        }
        *self.profile_mut() = found;
        Ok(())
    }
}
