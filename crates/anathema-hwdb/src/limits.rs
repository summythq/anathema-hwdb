//! limits.json: the "What does not work yet" list the installers show on their first screen.
//! Schema 1: `{"schema":1,"limits":[{"text":"...","detail":"...","since":"0.2","link":"https://..."}]}`.
//! Only `text` is required. `detail` is a longer plain sentence, `since` the release that added the line,
//! `link` a page with more.

use serde::{Deserialize, Serialize};

/// raw.githubusercontent URL installers fetch limits.json from (the copy in the app is the fallback).
pub const LIMITS_URL: &str = "https://raw.githubusercontent.com/summythq/anathema-hwdb/main/data/limits.json";
const LIMITS_JSON: &str = include_str!("../../../data/limits.json");

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Limit {
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Limits {
    pub schema: u32,
    pub limits: Vec<Limit>,
}

impl Limits {
    pub fn from_json(s: &str) -> Result<Limits, serde_json::Error> {
        serde_json::from_str(s)
    }

    /// The copy compiled into this crate.
    pub fn embedded() -> Limits {
        Limits::from_json(LIMITS_JSON).expect("data/limits.json is valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_copy_parses() {
        let l = Limits::embedded();
        assert_eq!(l.schema, 1);
        assert!(l.limits.len() >= 5);
        assert!(l.limits.iter().all(|x| !x.text.trim().is_empty() && !x.text.contains('`')));
    }
}
