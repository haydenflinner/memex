//! The pasteable `nina-agent-invite` bootstrap the browser's share sheet
//! mints. The parser accepts the whole human-readable paste, the fenced
//! JSON block alone, or bare JSON, because agents paste differently into
//! different harnesses.

use serde::Deserialize;

#[derive(Clone, Debug, Deserialize)]
pub struct AgentInvite {
    pub v: u32,
    pub kind: String,
    pub page: InvitePage,
    pub host: InviteHost,
    pub link: InviteLink,
}

#[derive(Clone, Debug, Deserialize)]
pub struct InvitePage {
    pub name: String,
    pub roster: String,
    pub role: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct InviteHost {
    pub id: String,
    #[serde(default)]
    pub relay: String,
    #[serde(default)]
    pub ticket: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct InviteLink {
    pub id: String,
    pub ticket: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub uses: u32,
    #[serde(default)]
    pub expires: u64,
}

impl AgentInvite {
    /// The link ticket in the bare `link.<payload>` form thin's `redeem`
    /// op already accepts. The payload also carries the browser URL for
    /// humans; accept it when an agent copies that field instead.
    pub fn link_ticket(&self) -> String {
        for s in [&self.link.ticket, &self.link.url] {
            if s.starts_with("link.") {
                return s.clone();
            }
            if let Some((_, t)) = s.rsplit_once("#t=") {
                let t = t.split('&').next().unwrap_or(t);
                if t.starts_with("link.") {
                    return t.to_string();
                }
            }
        }
        self.link.ticket.clone()
    }

    fn validate(self) -> Result<Self, String> {
        if self.v != 1 || self.kind != "nina-agent-invite" {
            return Err("not a v1 nina-agent-invite".into());
        }
        if self.page.roster.len() != 64 || !self.page.roster.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invite has a bad page roster".into());
        }
        if self.host.id.len() != 64 || !self.host.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invite has a bad host id".into());
        }
        // r[impl invite.agent.role]
        if self.page.role != "write" && self.page.role != "read" {
            return Err("this bootstrap accepts only a read or write invite".into());
        }
        if self.link.id.len() != 64 || !self.link.id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("invite has a bad link id".into());
        }
        if self.link.uses != 1 {
            return Err("this bootstrap accepts only a one-use invite".into());
        }
        if self.link.expires == 0 {
            return Err("this bootstrap accepts only an expiring invite".into());
        }
        if !self.link_ticket().starts_with("link.") {
            return Err("invite carries no link ticket".into());
        }
        Ok(self)
    }
}

fn parse_block(text: &str) -> Result<AgentInvite, String> {
    serde_json::from_str::<AgentInvite>(text)
        .map_err(|e| format!("bad nina-agent-invite json: {e}"))?
        .validate()
}

/// Parse one paste. The machine block is the fence tagged
/// `nina-agent-invite`; prose around it is instructions for the agent,
/// not part of the credential format.
// r[impl invite.agent.parse]
pub fn parse_invite(text: &str) -> Result<AgentInvite, String> {
    let trimmed = text.trim();
    if trimmed.starts_with('{') {
        return parse_block(trimmed);
    }
    const MARK: &str = "```nina-agent-invite";
    let start = text
        .find(MARK)
        .ok_or_else(|| "no ```nina-agent-invite block in this text".to_string())?;
    let after = &text[start + MARK.len()..];
    let after = after.strip_prefix('\r').and_then(|s| s.strip_prefix('\n')).or_else(|| after.strip_prefix('\n')).unwrap_or(after);
    let end = after.find("```").ok_or_else(|| "the nina-agent-invite block never closes".to_string())?;
    parse_block(after[..end].trim())
}

/// `--invite` names a file in the normal case. A harness may also pass
/// the whole paste as one argv string; treat a missing path as inline
/// text rather than inventing file semantics.
pub fn load_invite(arg: &str) -> Result<AgentInvite, String> {
    let path = std::path::Path::new(arg);
    let text = if path.is_file() {
        std::fs::read_to_string(path).map_err(|e| format!("read {arg}: {e}"))?
    } else {
        arg.to_string()
    };
    parse_invite(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json() -> String {
        serde_json::json!({
            "v": 1,
            "kind": "nina-agent-invite",
            "page": {"name":"garden","roster":"ab".repeat(32),"role":"write"},
            "host": {"id":"cd".repeat(32),"relay":"http://localhost:3340","ticket":"addr"},
            "link": {"id":"ef".repeat(32),"ticket":"link.abc","uses":1,"expires":123}
        })
        .to_string()
    }

    // r[verify invite.agent.parse]
    #[test]
    fn parses_the_whole_paste_and_the_bare_block() {
        let j = json();
        let paste = format!("hello agent\n\n```nina-agent-invite\n{j}\n```\n\nthen run thin");
        let inv = parse_invite(&paste).unwrap();
        assert_eq!(inv.page.name, "garden");
        assert_eq!(inv.link_ticket(), "link.abc");
        let inv2 = parse_invite(&j).unwrap();
        assert_eq!(inv2.host.relay, "http://localhost:3340");
    }

    // r[verify invite.agent.parse]
    #[test]
    fn accepts_the_browser_url_and_refuses_non_invites() {
        let mut v: serde_json::Value = serde_json::from_str(&json()).unwrap();
        v["link"]["ticket"] = serde_json::json!("");
        v["link"]["url"] = serde_json::json!("https://nina.example/#t=link.xyz&x=1");
        let inv = parse_invite(&v.to_string()).unwrap();
        assert_eq!(inv.link_ticket(), "link.xyz");
        assert!(parse_invite("no invite here").is_err());
        v["kind"] = serde_json::json!("something-else");
        assert!(parse_invite(&v.to_string()).is_err());
    }

    // r[verify invite.agent.role]
    #[test]
    fn takes_a_view_invite_and_refuses_admin() {
        let mut v: serde_json::Value = serde_json::from_str(&json()).unwrap();
        v["page"]["role"] = serde_json::json!("read");
        assert_eq!(parse_invite(&v.to_string()).unwrap().page.role, "read");
        v["page"]["role"] = serde_json::json!("admin");
        assert!(parse_invite(&v.to_string()).is_err());
    }
}
