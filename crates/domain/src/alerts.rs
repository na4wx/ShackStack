//! Notification rules. They only produce a line of text for the operator: no
//! commands, no sending, and received text is matched, never interpreted.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_rs::TS;

#[derive(Debug, Clone, Default, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(default)]
pub struct AlertRules {
    pub enabled: bool,
    /// Callsigns to watch for.
    pub watch: Vec<String>,
    /// Alert when the station's own call appears.
    pub my_call: bool,
    /// Quiet period per subject.
    pub cooldown_s: u32,
}

/// What would be reported for `text`, ignoring cooldowns. Also used to preview.
pub fn matches(rules: &AlertRules, my_call: &str, text: &str) -> Vec<String> {
    let words: Vec<String> =
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '/')).map(str::to_ascii_uppercase).collect();
    let has = |call: &str| !call.is_empty() && words.iter().any(|w| w.eq_ignore_ascii_case(call));
    let mut out: Vec<String> =
        rules.watch.iter().filter(|c| has(c)).map(|c| c.to_ascii_uppercase()).collect();
    if rules.my_call && has(my_call) {
        out.push(my_call.to_ascii_uppercase());
    }
    out.dedup();
    out
}

/// Applies the off switch and cooldown.
#[derive(Default)]
pub struct Alerter {
    last: HashMap<String, f64>,
}

impl Alerter {
    pub fn check(&mut self, rules: &AlertRules, my_call: &str, text: &str, now: f64) -> Vec<String> {
        if !rules.enabled {
            return Vec::new();
        }
        let quiet = f64::from(rules.cooldown_s.max(10));
        matches(rules, my_call, text)
            .into_iter()
            .filter(|call| {
                let due = self.last.get(call).is_none_or(|t| now - t >= quiet);
                if due {
                    self.last.insert(call.clone(), now);
                }
                due
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_words_cooldown_and_off_switch() {
        let mut rules =
            AlertRules { enabled: true, watch: vec!["n0xyz".into()], my_call: true, cooldown_s: 60 };
        let mut a = Alerter::default();
        assert_eq!(a.check(&rules, "N0AAA", "CQ N0XYZ AA00", 0.0), vec!["N0XYZ"]);
        assert!(a.check(&rules, "N0AAA", "CQ N0XYZ AA00", 30.0).is_empty());
        assert_eq!(a.check(&rules, "N0AAA", "N0AAA N0XYZ -10", 61.0), vec!["N0XYZ", "N0AAA"]);
        assert!(matches(&rules, "N0AAA", "N0XYZA $(rm) N0AAAB").is_empty());
        rules.enabled = false;
        assert!(a.check(&rules, "N0AAA", "N0XYZ", 500.0).is_empty());
    }
}
