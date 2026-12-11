use crate::config::QuickConfig;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Memex { page: Option<String> },
    Fullscreen { target: Option<String> },
    Summon { target: Option<String> },
    CapturePage { page: String },
    Attach,
    OpenConfig,
    Retry,
    Replies,
    Chat,
    Note { text: String },
    Open { page: Option<String> },
    Home,
    Lock { target: String },
    Help,
    Capture { text: String },
    Invalid { usage: String },
}

struct Spec {
    name: &'static str,
    aliases: &'static [&'static str],
    usage: &'static str,
    detail: &'static str,
    rank: usize,
}

const SPECS: &[Spec] = &[
    Spec {
        name: "memex",
        aliases: &["m", "mx", "editor", "window"],
        usage: "memex [page]",
        detail: "open the full Memex window (⌘⏎); with a page, open it there",
        rank: 0,
    },
    Spec {
        name: "home",
        aliases: &["landing", "dashboard"],
        usage: "home",
        detail: "open your landing page in a Nina window: your locked picks beside the agent's",
        rank: 0,
    },
    Spec {
        name: "open",
        aliases: &["o", "go"],
        usage: "open <page>",
        detail: "open a Nina page in a native window",
        rank: 0,
    },
    Spec {
        name: "note",
        aliases: &["n", "write"],
        usage: "note [text]",
        detail: "write a note: Enter then sends it to your capture page and your agent",
        rank: 1,
    },
    Spec {
        name: "lock",
        aliases: &["pin-mine"],
        usage: "lock <page> | <page#card>",
        detail: "lock a card or a whole page so the agent bridge cannot change it",
        rank: 4,
    },
    Spec {
        name: "fullscreen",
        aliases: &["full", "fs"],
        usage: "fullscreen [page-or-url]",
        detail: "open the configured Nina page in the browser; with an argument, make that the target first",
        rank: 0,
    },
    Spec {
        name: "summon",
        aliases: &["show"],
        usage: "summon [page-or-page#card]",
        detail: "refresh the summoned Nina target; with an argument, retarget it",
        rank: 1,
    },
    Spec {
        name: "replies",
        aliases: &["r"],
        usage: "replies",
        detail: "page over to agent replies",
        rank: 1,
    },
    Spec {
        name: "chat",
        aliases: &["conversation"],
        usage: "chat",
        detail: "back to the conversation: captures with their replies",
        rank: 1,
    },
    Spec {
        name: "capture-page",
        aliases: &["capture-in", "in"],
        usage: "capture-page <page>",
        detail: "choose where Enter writes captures",
        rank: 2,
    },
    Spec {
        name: "attach",
        aliases: &["paperclip"],
        usage: "attach",
        detail: "choose a local file for the next capture",
        rank: 3,
    },
    Spec {
        name: "config",
        aliases: &["quick-config"],
        usage: "config",
        detail: "open the ordinary Nina page that holds Nina Quick's settings",
        rank: 3,
    },
    Spec {
        name: "retry",
        aliases: &["resend"],
        usage: "retry",
        detail: "send the oldest queued capture again",
        rank: 4,
    },
    Spec {
        name: "capture",
        aliases: &["c"],
        usage: "capture <text>",
        detail: "force text to become a capture even when it names a command",
        rank: 5,
    },
    Spec {
        name: "help",
        aliases: &["commands", "cmds"],
        usage: "help",
        detail: "show the quick commands",
        rank: 6,
    },
];

fn subsequence(needle: &str, haystack: &str) -> bool {
    let mut chars = haystack.chars();
    needle
        .chars()
        .all(|want| chars.by_ref().any(|have| have == want))
}

fn score(spec: &Spec, head: &str) -> Option<i32> {
    if spec.name == head || spec.aliases.contains(&head) {
        return Some(0);
    }
    if spec.name.starts_with(head) || spec.aliases.iter().any(|a| a.starts_with(head)) {
        return Some(1);
    }
    if head.len() >= 2 && subsequence(head, spec.name) {
        return Some(3);
    }
    None
}

fn best_spec(head: &str, has_args: bool) -> Option<(&'static Spec, i32)> {
    SPECS
        .iter()
        .filter_map(|spec| {
            if has_args && spec.name != head && !spec.aliases.contains(&head) {
                return None;
            }
            score(spec, head).map(|score| (spec, score))
        })
        .min_by(|a, b| {
            a.1.cmp(&b.1)
                .then_with(|| a.0.rank.cmp(&b.0.rank))
                .then_with(|| a.0.name.cmp(b.0.name))
        })
}

fn split_head(input: &str) -> (&str, &str) {
    let input = input.trim();
    match input.find(char::is_whitespace) {
        Some(at) => (input[..at].trim(), input[at..].trim()),
        None => (input, ""),
    }
}

pub fn parse_command(input: &str) -> Option<Command> {
    if input.trim().is_empty() || input.contains('\n') {
        return None;
    }
    let (head, rest) = split_head(input);
    let head = head.to_ascii_lowercase();
    if head.is_empty() {
        return None;
    }
    let (spec, score) = best_spec(&head, !rest.is_empty())?;
    if score == 3 && head.len() < 2 {
        return None;
    }
    let rest = rest.to_string();
    match spec.name {
        "memex" => Some(Command::Memex { page: (!rest.is_empty()).then_some(rest) }),
        "fullscreen" => Some(Command::Fullscreen {
            target: (!rest.is_empty()).then_some(rest),
        }),
        "summon" => Some(Command::Summon {
            target: (!rest.is_empty()).then_some(rest),
        }),
        "capture-page" => {
            if rest.is_empty() {
                Some(Command::Invalid {
                    usage: spec.usage.into(),
                })
            } else {
                Some(Command::CapturePage { page: rest })
            }
        }
        "attach" => Some(Command::Attach),
        "config" => Some(Command::OpenConfig),
        "retry" => Some(Command::Retry),
        "home" => Some(Command::Home),
        "open" => Some(Command::Open { page: (!rest.is_empty()).then_some(rest) }),
        "note" => Some(Command::Note { text: rest }),
        "lock" if rest.is_empty() => Some(Command::Invalid { usage: spec.usage.into() }),
        "lock" => Some(Command::Lock { target: rest }),
        // Tab words take no argument: `r is for reading` is a capture.
        "replies" | "chat" if !rest.is_empty() => None,
        "replies" => Some(Command::Replies),
        "chat" => Some(Command::Chat),
        "capture" => Some(Command::Capture { text: rest }),
        "help" => Some(Command::Help),
        _ => None,
    }
}

/// One row of the command list the composer shows as you type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub name: &'static str,
    pub usage: &'static str,
    pub detail: &'static str,
    /// The full command line Enter runs for this row.
    pub line: String,
    /// The input names this command exactly, by an alias, or by a prefix.
    /// A row matched only as a scattered subsequence (`fun` in
    /// `fullscreen`) is a suggestion: Enter never runs it unchosen.
    pub exact: bool,
}

/// Whether Enter on this list writes a note first: nothing matched, or
/// the best row is only a subsequence match. Typing a word must never
/// run a command the person did not name, least of all one that leaves
/// the panel.
pub fn note_first(list: &[Match]) -> bool {
    list.first().is_none_or(|m| !m.exact)
}

/// Every command the input could mean, best first. With an argument only
/// exact names and aliases match, as `parse_command` reads it.
pub fn matches(input: &str) -> Vec<Match> {
    let (head, rest) = split_head(input);
    let head = head.to_ascii_lowercase();
    let mut scored: Vec<(&Spec, i32)> = SPECS.iter().filter_map(|spec| {
        if head.is_empty() { return Some((spec, 2)); }
        if !rest.is_empty() && spec.name != head && !spec.aliases.contains(&head.as_str()) { return None; }
        let score = score(spec, &head)?;
        (score < 3 || head.len() >= 2).then_some((spec, score))
    }).collect();
    scored.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.rank.cmp(&b.0.rank)).then(a.0.name.cmp(b.0.name)));
    scored.into_iter().filter(|(spec, _)| spec.name != "capture").map(|(spec, score)| Match {
        name: spec.name, usage: spec.usage, detail: spec.detail,
        line: if rest.is_empty() { spec.name.to_string() } else { format!("{} {rest}", spec.name) },
        exact: score <= 1 || head.is_empty(),
    }).collect()
}

pub fn suggestion(input: &str, config: &QuickConfig) -> Option<String> {
    if input.trim().is_empty() || input.contains('\n') {
        return None;
    }
    let (head, rest) = split_head(input);
    let head = head.to_ascii_lowercase();
    let (spec, score) = best_spec(&head, !rest.is_empty())?;
    if score > 1 && head.len() < 2 {
        return None;
    }
    let target = match spec.name {
        "fullscreen" => format!(" — open {} in the browser", config.fullscreen),
        "memex" if rest.is_empty() => " — opens the editor, or brings it forward".to_string(),
        "summon" => format!(" — summoned target is {}", config.summon),
        "capture-page" => format!(" — captures land in {}", config.capture_page),
        _ => String::new(),
    };
    let arrow = if rest.is_empty() {
        "Enter"
    } else {
        "Enter now"
    };
    Some(format!(
        "{} · {} · {arrow}{target}",
        spec.usage, spec.detail
    ))
}

pub fn help_text(config: &QuickConfig) -> String {
    format!(
        "commands: memex/⌘⏎ opens the full Memex window; r replies; chat; fullscreen/fs/full opens {} in the browser; summon [target] shows or retargets {}; capture-page <page> retargets captures; attach chooses a file; capture <text> forces a capture; config opens the settings page",
        config.fullscreen, config.summon
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> QuickConfig {
        QuickConfig::default()
    }

    #[test]
    fn memex_command_opens_the_full_window() {
        assert_eq!(parse_command("memex"), Some(Command::Memex { page: None }));
        assert_eq!(parse_command("m home"), Some(Command::Memex { page: Some("home".into()) }));
        assert_eq!(parse_command("window"), Some(Command::Memex { page: None }));
        assert!(matches("mem").first().is_some_and(|m| m.name == "memex" && m.exact));
    }

    #[test]
    fn f_offers_fullscreen_first() {
        let s = suggestion("f", &config()).unwrap();
        assert!(s.starts_with("fullscreen [page-or-url]"), "{s}");
        assert!(s.contains("quick-notes"), "{s}");
        assert_eq!(
            parse_command("f"),
            Some(Command::Fullscreen { target: None })
        );
    }

    #[test]
    fn r_pages_to_replies_and_re_still_reaches_retry_by_name() {
        assert_eq!(parse_command("r"), Some(Command::Replies));
        assert_eq!(parse_command("replies"), Some(Command::Replies));
        assert_eq!(parse_command("chat"), Some(Command::Chat));
        assert_eq!(parse_command("retry"), Some(Command::Retry));
        assert_eq!(parse_command("ret"), Some(Command::Retry));
        assert_eq!(parse_command("r is for reading"), None, "a sentence is a capture");
    }

    #[test]
    fn the_command_list_ranks_prefixes_and_keeps_arguments() {
        let names: Vec<_> = matches("o").iter().map(|m| m.name).collect();
        assert_eq!(names.first(), Some(&"open"));
        assert_eq!(matches("open quick-notes")[0].line, "open quick-notes");
        assert!(matches("a thought with spaces").is_empty(), "a sentence names no command");
        assert!(matches("").len() > 5, "an empty input lists the commands");
        assert_eq!(parse_command("home"), Some(Command::Home));
        assert_eq!(parse_command("note buy milk"), Some(Command::Note { text: "buy milk".into() }));
        assert_eq!(parse_command("lock home#2"), Some(Command::Lock { target: "home#2".into() }));
    }

    #[test]
    fn a_word_that_only_scatters_into_a_command_never_runs_it() {
        // `fun` is a subsequence of `fullscreen`, `ok` of `lock`.
        for word in ["fun", "ok"] {
            let list = matches(word);
            assert!(!list.is_empty() && !list[0].exact, "{word}: {list:?}");
            assert!(note_first(&list), "{word} would run {}", list[0].name);
        }
        assert!(!note_first(&matches("fu")), "a prefix names fullscreen");
        assert!(!note_first(&matches("r")), "an alias names replies");
        assert!(note_first(&matches("a thought with spaces")));
    }

    #[test]
    fn attach_parses_as_a_command() {
        assert_eq!(parse_command("attach"), Some(Command::Attach));
    }

    #[test]
    fn aliases_and_arguments_parse() {
        assert_eq!(
            parse_command("fs"),
            Some(Command::Fullscreen { target: None })
        );
        assert_eq!(
            parse_command("fullscreen projects/home"),
            Some(Command::Fullscreen {
                target: Some("projects/home".into())
            })
        );
        assert_eq!(
            parse_command("capture-page inbox"),
            Some(Command::CapturePage {
                page: "inbox".into()
            })
        );
        assert_eq!(
            parse_command("show quick-notes#idea"),
            Some(Command::Summon {
                target: Some("quick-notes#idea".into())
            })
        );
    }

    #[test]
    fn capture_force_keeps_command_words_as_text() {
        assert_eq!(
            parse_command("capture f"),
            Some(Command::Capture { text: "f".into() })
        );
        assert_eq!(parse_command("a thought with spaces"), None);
    }
}
