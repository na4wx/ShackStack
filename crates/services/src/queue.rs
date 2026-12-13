//! The only way an upload is scheduled: opt-in per provider, one record per
//! idempotency key, a minimum gap between requests and exponential backoff.
//!
//! The queue holds no thread or timer. The caller asks for the next due item,
//! sends it, and reports what happened. The whole queue serialises, so it
//! survives a restart without sending anything twice.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Provider {
    PskReporter,
    Wsprnet,
    Eqsl,
    QrzLogbook,
    ClubLog,
    Lotw,
}

impl Provider {
    /// Minimum seconds between two requests to this provider.
    pub fn min_interval_s(self) -> u64 {
        match self {
            // PSK Reporter asks for no more than one report per five minutes.
            Provider::PskReporter => 300,
            Provider::Wsprnet => 1,
            Provider::Eqsl | Provider::Lotw => 30,
            Provider::QrzLogbook | Provider::ClubLog => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Pending,
    /// Handed out by `take_due`; no result yet.
    Sending,
    Done,
    /// Needs the operator: refused, or retried too often.
    Held(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub provider: Provider,
    pub key: String,
    pub payload: String,
    pub state: State,
    pub attempts: u32,
    pub not_before: u64,
}

pub enum Outcome {
    /// Accepted, or already there.
    Done,
    /// Worth trying again later.
    Retry,
    /// Trying again would not help, or the service asks us to stop.
    Refused(String),
}

const MAX_ATTEMPTS: u32 = 10;
const MAX_BACKOFF_S: u64 = 6 * 3600;

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct UploadQueue {
    enabled: BTreeSet<Provider>,
    items: Vec<Item>,
    last_request: BTreeMap<Provider, u64>,
}

impl UploadQueue {
    pub fn set_enabled(&mut self, provider: Provider, enabled: bool) {
        if enabled {
            self.enabled.insert(provider);
        } else {
            self.enabled.remove(&provider);
        }
    }

    pub fn is_enabled(&self, provider: Provider) -> bool {
        self.enabled.contains(&provider)
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    /// Adds an upload. Returns false when the provider is off or the key is
    /// already known (in any state, including done).
    pub fn push(&mut self, provider: Provider, key: &str, payload: &str) -> bool {
        if !self.enabled.contains(&provider)
            || self.items.iter().any(|i| i.provider == provider && i.key == key)
        {
            return false;
        }
        self.items.push(Item {
            provider,
            key: key.to_string(),
            payload: payload.to_string(),
            state: State::Pending,
            attempts: 0,
            not_before: 0,
        });
        true
    }

    /// The next item for `provider` if one is due at `now` (Unix seconds).
    /// Only one may be in flight per provider.
    pub fn take_due(&mut self, provider: Provider, now: u64) -> Option<Item> {
        if !self.enabled.contains(&provider)
            || self.last_request.get(&provider).is_some_and(|t| now < t + provider.min_interval_s())
            || self.items.iter().any(|i| i.provider == provider && i.state == State::Sending)
        {
            return None;
        }
        let item = self
            .items
            .iter_mut()
            .find(|i| i.provider == provider && i.state == State::Pending && i.not_before <= now)?;
        item.state = State::Sending;
        item.attempts += 1;
        self.last_request.insert(provider, now);
        Some(item.clone())
    }

    pub fn finish(&mut self, provider: Provider, key: &str, outcome: Outcome, now: u64) {
        let Some(item) = self.items.iter_mut().find(|i| i.provider == provider && i.key == key) else {
            return;
        };
        item.state = match outcome {
            Outcome::Done => State::Done,
            Outcome::Refused(why) => State::Held(why),
            Outcome::Retry if item.attempts >= MAX_ATTEMPTS => {
                State::Held("Too many failed attempts.".into())
            }
            Outcome::Retry => {
                let wait = 60u64 << (item.attempts.saturating_sub(1)).min(20);
                item.not_before = now + wait.min(MAX_BACKOFF_S);
                State::Pending
            }
        };
    }

    /// After a restart: requests that were in flight are retried.
    pub fn recover(&mut self) {
        for item in &mut self.items {
            if item.state == State::Sending {
                item.state = State::Pending;
            }
        }
    }

    /// The operator asks to try a held item again.
    pub fn retry_held(&mut self, provider: Provider, key: &str) {
        if let Some(i) = self.items.iter_mut().find(|i| i.provider == provider && i.key == key) {
            if matches!(i.state, State::Held(_)) {
                i.state = State::Pending;
                i.attempts = 0;
                i.not_before = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opt_in_dedupe_rate_limit_and_backoff() {
        let p = Provider::ClubLog;
        let mut q = UploadQueue::default();
        assert!(!q.push(p, "a", "x"), "not enabled");
        q.set_enabled(p, true);
        assert!(q.push(p, "a", "x") && q.push(p, "b", "y"));
        assert!(!q.push(p, "a", "x"), "duplicate");
        assert_eq!(q.take_due(p, 100).unwrap().key, "a");
        assert!(q.take_due(p, 200).is_none(), "one in flight");
        q.finish(p, "a", Outcome::Retry, 100);
        assert!(q.take_due(p, 101).is_none(), "gap");
        assert_eq!(q.take_due(p, 102).unwrap().key, "b");
        q.finish(p, "b", Outcome::Done, 102);
        assert!(q.take_due(p, 159).is_none(), "backoff");
        assert_eq!(q.take_due(p, 160).unwrap().key, "a");
        let mut q: UploadQueue = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        q.recover();
        assert_eq!(q.take_due(p, 500).unwrap().attempts, 3);
        q.finish(p, "a", Outcome::Refused("bad password".into()), 500);
        assert!(q.take_due(p, 100_000).is_none());
        assert!(!q.push(p, "b", "y"), "done stays done");
    }
}
