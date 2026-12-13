use shackstack_domain::module::{ModeProvider, ModuleManifest};
use shackstack_domain::protocol::ModuleStatus;
use shackstack_domain::HOST_API_VERSION;
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};

#[derive(Debug, PartialEq)]
pub enum RegistryError {
    InvalidId(String),
    InvalidVersion(String),
    InvalidSetting(String),
    DuplicateId(String),
    IncompatibleHost { id: String, requires: String },
    UnmetDependency { id: String, dependency: String },
    Cycle(String),
}

pub(crate) struct Entry {
    pub provider: Box<dyn ModeProvider>,
    pub manifest: ModuleManifest,
    pub enabled: bool,
    pub fault: Option<String>,
}

#[derive(Default)]
pub struct Registry {
    pub(crate) entries: Vec<Entry>,
}

impl Registry {
    /// Built-ins plus third-party extras. An extra that would make the set
    /// invalid is skipped and reported; it cannot take the station down.
    pub fn with_extras(
        base: impl Fn() -> Vec<Box<dyn ModeProvider>>,
        extras: Vec<Box<dyn ModeProvider>>,
    ) -> Result<(Self, Vec<String>), RegistryError> {
        let mut registry = Self::new(base())?;
        let mut skipped = Vec::new();
        for extra in extras {
            let id = extra.manifest().id;
            let mut manifests: Vec<ModuleManifest> =
                registry.entries.iter().map(|e| e.manifest.clone()).collect();
            manifests.push(extra.manifest());
            match check(&manifests) {
                Ok(()) => registry.entries.push(Entry {
                    manifest: extra.manifest(),
                    provider: extra,
                    enabled: true,
                    fault: None,
                }),
                Err(e) => skipped.push(format!("{id}: {e:?}")),
            }
        }
        Ok((registry, skipped))
    }

    /// Validates the whole set together. An invalid set registers nothing.
    pub fn new(providers: Vec<Box<dyn ModeProvider>>) -> Result<Self, RegistryError> {
        let manifests: Vec<ModuleManifest> = providers.iter().map(|p| p.manifest()).collect();
        check(&manifests)?;
        let entries = providers
            .into_iter()
            .zip(manifests)
            .map(|(provider, manifest)| Entry { provider, manifest, enabled: true, fault: None })
            .collect();
        Ok(Self { entries })
    }

    pub(crate) fn get_mut(&mut self, id: &str) -> Option<&mut Entry> {
        self.entries.iter_mut().find(|e| e.manifest.id == id)
    }

    pub(crate) fn has_capability(&self, id: &str, capability: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.manifest.id == id && e.manifest.capabilities.iter().any(|c| c == capability))
    }

    pub(crate) fn radio_mode(&self, id: &str) -> Option<&str> {
        let entry = self.entries.iter().find(|e| e.manifest.id == id)?;
        Some(entry.manifest.radio_mode.as_str()).filter(|m| !m.is_empty())
    }

    pub(crate) fn can_transmit(&self, id: &str) -> bool {
        ["transmit", "image_send", "digital_voice"].iter().any(|c| self.has_capability(id, c))
    }

    /// A fingerprint of what can change in [`Registry::status`]. Never zero.
    pub(crate) fn revision(&self) -> u32 {
        let mut hash = std::hash::DefaultHasher::new();
        for entry in &self.entries {
            (&entry.manifest.id, entry.enabled, &entry.fault).hash(&mut hash);
        }
        (hash.finish() as u32).max(1)
    }

    pub(crate) fn status(&self) -> Vec<ModuleStatus> {
        self.entries
            .iter()
            .map(|e| ModuleStatus {
                manifest: e.manifest.clone(),
                enabled: e.enabled,
                fault: e.fault.clone(),
            })
            .collect()
    }
}

fn check(manifests: &[ModuleManifest]) -> Result<(), RegistryError> {
    let host = semver::Version::parse(HOST_API_VERSION).expect("valid host version");
    let mut ids = HashSet::new();
    for manifest in manifests {
        let id = manifest.id.clone();
        let segments: Vec<&str> = id.split('.').collect();
        let id_ok = segments.len() >= 3
            && segments.iter().all(|s| {
                !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            });
        if !id_ok {
            return Err(RegistryError::InvalidId(id));
        }
        if semver::Version::parse(&manifest.version).is_err() {
            return Err(RegistryError::InvalidVersion(id));
        }
        if !semver::VersionReq::parse(&manifest.host_api).is_ok_and(|r| r.matches(&host)) {
            return Err(RegistryError::IncompatibleHost { id, requires: manifest.host_api.clone() });
        }
        if manifest.settings.iter().any(|s| !(s.min <= s.default && s.default <= s.max)) {
            return Err(RegistryError::InvalidSetting(id));
        }
        if !ids.insert(id.clone()) {
            return Err(RegistryError::DuplicateId(id));
        }
    }
    let graph: HashMap<&str, &[String]> =
        manifests.iter().map(|m| (m.id.as_str(), m.dependencies.as_slice())).collect();
    for (&id, deps) in &graph {
        if let Some(d) = deps.iter().find(|d| !graph.contains_key(d.as_str())) {
            return Err(RegistryError::UnmetDependency { id: id.into(), dependency: d.clone() });
        }
    }
    // Peel off modules whose dependencies are resolved; a remainder is a cycle.
    let mut resolved: HashSet<&str> = HashSet::new();
    loop {
        let ready: Vec<&str> = graph
            .iter()
            .filter(|(id, deps)| {
                !resolved.contains(**id) && deps.iter().all(|d| resolved.contains(d.as_str()))
            })
            .map(|(id, _)| *id)
            .collect();
        if ready.is_empty() {
            break;
        }
        resolved.extend(ready);
    }
    match graph.keys().find(|id| !resolved.contains(**id)) {
        Some(stuck) => Err(RegistryError::Cycle((*stuck).into())),
        None => Ok(()),
    }
}
