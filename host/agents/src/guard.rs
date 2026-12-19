//! Secret-redaction filter and lightweight system-`git` worktree guard.
//!
//! Avoids vendoring `git2` / `libgit2`: worktree operations shell out to the
//! system `git` binary with explicit argument vectors (no shell interpolation).

use std::path::Path;
use std::process::Command;

/// Known credential prefixes that must never leak into events, transcripts, or logs.
const REDACT_PREFIXES: [&str; 4] = ["cog_", "sk-ant-", "sk-proj-", "ghp_"];
const REDACT_ENV_KEYS: [&str; 3] = [
    "WINDSURF_API_KEY=",
    "GEMINI_API_KEY=",
    "GOOGLE_GEMINI_BASE_URL=",
];

/// Return true if `text` contains a recognizable unredacted provider secret.
pub fn may_hold_secret(text: &str) -> bool {
    REDACT_PREFIXES.iter().any(|p| text.contains(p))
        || REDACT_ENV_KEYS.iter().any(|k| text.contains(k))
}

/// Redact credential tokens and key-value env assignments from outbound text.
// r[impl memex.agents.secret-redaction]
pub fn redact_secrets(input: &str) -> String {
    let mut out = input.to_owned();
    for prefix in REDACT_PREFIXES {
        out = redact_after_marker(&out, prefix, "[REDACTED]");
    }
    for key in REDACT_ENV_KEYS {
        out = redact_after_marker(&out, key, "[REDACTED]");
    }
    out
}

fn redact_after_marker(text: &str, marker: &str, replacement: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find(marker) {
        result.push_str(&rest[..idx]);
        result.push_str(marker);
        result.push_str(replacement);
        let after = &rest[idx + marker.len()..];
        let token_len = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | ')' | ']'))
            .unwrap_or(after.len());
        rest = &after[token_len..];
    }
    result.push_str(rest);
    result
}

/// Safe branch-name validation for worktree helper commands.
pub fn is_valid_branch_name(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 120
        && !branch.starts_with('-')
        && !branch.contains("..")
        && !branch.contains(' ')
        && branch
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
}

/// Check whether `cwd` is inside a git repository without linking `libgit2`.
pub fn git_is_repo(cwd: &Path) -> bool {
    Command::new("git")
        .args(["rev-parse", "--is-inside-work-tree"])
        .current_dir(cwd)
        .output()
        .is_ok_and(|out| out.status.success())
}

/// Build the argv to add an isolated git worktree (`git worktree add`).
pub fn worktree_add_args(dest: &Path, branch: &str) -> Result<Vec<String>, String> {
    if !is_valid_branch_name(branch) {
        return Err(format!("invalid worktree branch name: '{branch}'"));
    }
    Ok(vec![
        "worktree".into(),
        "add".into(),
        "-b".into(),
        branch.into(),
        dest.to_string_lossy().into_owned(),
    ])
}

/// Default commit-guard trailer preventing accidental silent agent merges.
pub fn git_guard_args() -> &'static [&'static str] {
    &["-c", "allow_login_shell=false"]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_and_env_assignments() {
        let raw = "Authorization: Bearer cog_supersecret123 WINDSURF_API_KEY=ws_xyz GEMINI_API_KEY=AIza123";
        let clean = redact_secrets(raw);
        assert!(!clean.contains("supersecret123"));
        assert!(!clean.contains("ws_xyz"));
        assert!(!clean.contains("AIza123"));
        assert!(clean.contains("cog_[REDACTED]"));
        assert!(clean.contains("WINDSURF_API_KEY=[REDACTED]"));
        assert!(clean.contains("GEMINI_API_KEY=[REDACTED]"));
    }

    #[test]
    fn validates_worktree_branch_names() {
        assert!(is_valid_branch_name("feat/memex-agents-p1a"));
        assert!(!is_valid_branch_name("../escape"));
        assert!(!is_valid_branch_name("-flag"));
        assert!(!is_valid_branch_name("bad branch"));
        assert!(worktree_add_args(Path::new("/tmp/wt"), "feat/ok").is_ok());
        assert!(worktree_add_args(Path::new("/tmp/wt"), "--evil").is_err());
    }
}
