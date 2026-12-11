use serde_json::Value;

pub const CONFIG_PAGE: &str = "nina-quick";
pub const DEFAULT_CAPTURE_PAGE: &str = "quick-notes";
pub const CONFIG_HEADING: &str = "## nina quick config";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickConfig {
    pub capture_page: String,
    pub summon: String,
    pub fullscreen: String,
    pub orca_target: Option<String>,
    /// Whether future conveniences may send file facts before the user
    /// attaches that file. Default false: zero-leak/off-remote.
    pub remote_file_trust: bool,
    /// The landing page `home` opens in a Nina window.
    pub home_page: String,
}

impl Default for QuickConfig {
    fn default() -> Self {
        Self {
            capture_page: DEFAULT_CAPTURE_PAGE.into(),
            summon: DEFAULT_CAPTURE_PAGE.into(),
            fullscreen: DEFAULT_CAPTURE_PAGE.into(),
            remote_file_trust: false,
            orca_target: None,
            home_page: "home".into(),
        }
    }
}

pub fn config_text(config: &QuickConfig) -> String {
    format!(
        "{CONFIG_HEADING}\n\ncapture-page: {}\nsummon: {}\nfullscreen: {}\norca-target: {}\nfile-privacy: {}\n\nEdit the values in Nina. `orca-target: run:<id>` queues every new capture for a dedicated Orca router terminal; `off` keeps captures Nina-only. Queued does not mean delivered or answered. `summon` names a page, or a card as `page#3`, `page#card-id-prefix`, or `page#unique text`. `file-privacy` is `zero-leak` (the default): file names, metadata, and bytes stay local until you attach that file yourself. `trusted-remote` is only for future features that ask for pre-confirmation file access.",
        config.capture_page,
        config.summon,
        config.fullscreen,
        config.orca_target.as_deref().unwrap_or("off"),
        if config.remote_file_trust { "trusted-remote" } else { "zero-leak" }
    )
}

fn canonical_key(key: &str) -> Option<&'static str> {
    match key.trim().to_ascii_lowercase().as_str() {
        "capture-page" | "capture" | "capture-in" | "in" => Some("capture-page"),
        "orca-target" => Some("orca-target"),
        "home-page" | "home" | "landing" => Some("home-page"),
        "summon" | "show" | "summon-target" => Some("summon"),
        "fullscreen" | "fullscreen-page" | "full" | "fs" => Some("fullscreen"),
        "file-privacy" | "privacy" | "remote-file-trust" | "trust-remote" => Some("file-privacy"),
        _ => None,
    }
}

pub fn parse_config_text(text: &str) -> QuickConfig {
    let mut config = QuickConfig::default();
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match canonical_key(key) {
            Some("capture-page") => config.capture_page = value.to_string(),
            Some("orca-target") => config.orca_target = crate::orca_route::target(value),
            Some("summon") => config.summon = value.to_string(),
            Some("fullscreen") => config.fullscreen = value.to_string(),
            Some("home-page") => config.home_page = value.to_string(),
            Some("file-privacy") => {
                config.remote_file_trust = matches!(
                    value.to_ascii_lowercase().as_str(),
                    "trusted-remote" | "trust-remote" | "remote" | "on" | "true" | "yes"
                )
            }
            _ => {}
        }
    }
    config
}

pub fn is_config_card(text: &str) -> bool {
    let first = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("")
        .to_ascii_lowercase();
    if first == CONFIG_HEADING {
        return true;
    }
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| canonical_key(key).is_some())
        .count()
        >= 2
}

pub fn find_config_card(page: &Value) -> Option<(String, String)> {
    page.get("cards")?
        .as_array()?
        .iter()
        .find_map(|card| {
            let text = card.get("text")?.as_str()?;
            is_config_card(text).then(|| {
                (
                    card.get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    text.to_string(),
                )
            })
        })
        .filter(|(id, _)| !id.is_empty())
}

pub fn has_config_key(text: &str, key: &str) -> bool {
    let Some(key) = canonical_key(key) else {
        return false;
    };
    text.lines()
        .any(|line| line.split_once(':').and_then(|(k, _)| canonical_key(k)) == Some(key))
}

pub fn set_config_value(text: &str, key: &str, value: &str) -> String {
    let Some(key) = canonical_key(key) else {
        return text.to_string();
    };
    let mut replaced = false;
    let mut out = Vec::new();
    for line in text.lines() {
        let replace = line.split_once(':').and_then(|(k, _)| canonical_key(k)) == Some(key);
        if replace {
            if !replaced {
                out.push(format!("{key}: {value}"));
                replaced = true;
            }
        } else {
            out.push(line.to_string());
        }
    }
    if !replaced {
        if !out.last().is_some_and(|line| line.is_empty()) {
            out.push(String::new());
        }
        out.push(format!("{key}: {value}"));
    }
    out.join("\n")
}

pub fn split_summon_target(target: &str) -> (String, Option<String>) {
    let target = target.trim();
    match target.split_once('#') {
        Some((page, selector)) if !page.trim().is_empty() && !selector.trim().is_empty() => {
            (page.trim().to_string(), Some(selector.trim().to_string()))
        }
        _ => (target.to_string(), None),
    }
}

pub fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if safe {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

pub fn page_url(base: &str, page: &str) -> String {
    let base = if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    };
    format!("{base}#/{}", percent_encode(page))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_and_updates_one_key() {
        let config = QuickConfig {
            capture_page: "inbox".into(),
            summon: "inbox#idea".into(),
            fullscreen: "inbox".into(),
            remote_file_trust: false,
            orca_target: None,
            home_page: "home".into(),
        };
        let text = config_text(&config);
        assert_eq!(parse_config_text(&text), config);
        let next = set_config_value(&text, "fullscreen", "projects/home");
        assert_eq!(parse_config_text(&next).fullscreen, "projects/home");
        assert_eq!(parse_config_text(&next).capture_page, "inbox");
    }

    #[test]
    fn orca_is_opt_in_and_only_accepts_an_explicit_run() {
        assert!(QuickConfig::default().orca_target.is_none());
        assert!(parse_config_text("orca-target: off").orca_target.is_none());
        assert!(parse_config_text("orca-target: @all").orca_target.is_none());
        let config = parse_config_text("orca-target: run:run_123");
        assert_eq!(config.orca_target.as_deref(), Some("run:run_123"));
        assert_eq!(parse_config_text(&config_text(&config)), config);
    }

    #[test]
    fn file_privacy_defaults_zero_leak_and_only_explicit_trust_opens_it() {
        assert!(!QuickConfig::default().remote_file_trust);
        assert!(!parse_config_text("file-privacy: zero-leak").remote_file_trust);
        assert!(!parse_config_text("file-privacy: off-remote").remote_file_trust);
        assert!(!parse_config_text("file-privacy: sometimes").remote_file_trust);
        assert!(parse_config_text("file-privacy: trusted-remote").remote_file_trust);
        let text = config_text(&QuickConfig::default());
        assert!(has_config_key(&text, "file-privacy"));
    }

    #[test]
    fn summon_target_splits_page_and_selector() {
        assert_eq!(
            split_summon_target("quick-notes#idea 12"),
            ("quick-notes".to_string(), Some("idea 12".to_string()))
        );
        assert_eq!(
            split_summon_target("quick-notes"),
            ("quick-notes".to_string(), None)
        );
    }

    #[test]
    fn page_names_encode_into_the_hash_form() {
        assert_eq!(
            page_url("http://localhost:5173", "alice/my page"),
            "http://localhost:5173/#/alice%2Fmy%20page"
        );
    }
}
