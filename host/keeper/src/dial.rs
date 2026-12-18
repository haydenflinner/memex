//! Dial extensions on channel objects (`docs/channels.md`).
//!
//! A claimed extension is one person's signed channel object with the id
//! `dial.ext.<N>`. Its value is the public directory entry (display
//! name, handle, presence mode, greeting, the owner's `~<handle>/dial-route`
//! page). The object is signed by a device of the person, so the claim is
//! tied to the person's Memex identity keypair like a handle record.
//!
//! The keeper adds one rule that a plain channel object does not have:
//! uniqueness across persons. A live `dial.ext.<N>` belongs to the first
//! person whose record the keeper stored. Another person's record for the
//! same number is refused as `taken` until the holder sends the `gone`
//! tombstone. The Operator number `0` and the emergency and service numbers
//! are refused as `reserved` to every person except the keeper's own.
//!
//! Presence, ringing and group-call signalling ride other channel objects
//! (`dial:ring:<N>`, `dial:group:<N>`, `dial:to:<device>`). They need no
//! keeper rule: the live `obj` push already carries them. Voicemail is a
//! sealed note in the owner's inbox (`post`): a caller can only append,
//! and only the owner's devices read or `ack` (delete) it.

/// The object-id prefix of a directory record.
pub const EXT_PREFIX: &str = "dial.ext.";
/// The channel every directory record names, so a reader can list them.
pub const DIR_CHAN: &str = "dial:dir";
/// Extension `0`, the Operator.
pub const OPERATOR_EXT: &str = "0";

/// The public channel list is signed. The keeper never parses the value.
/// Replacing the record without a grant reclaims the line.
// r[impl dial.operator.delegate]
#[derive(Debug, PartialEq)]
pub(crate) struct Grant {
    pub person: String,
    pub until: u64,
}

impl Grant {
    pub fn read(rec: &crate::Obj) -> Result<Option<Self>, &'static str> {
        if rec.gone {
            return Ok(None);
        }
        if !rec.to.is_empty() {
            return Err("private Operator record");
        }
        let mut grants = rec.chans.iter().filter_map(|c| c.strip_prefix("dial:grant:"));
        let Some(raw) = grants.next() else {
            return Ok(None);
        };
        let (person, deadline) = raw.split_once(':').ok_or("bad Operator grant")?;
        let until: u64 = deadline.parse().map_err(|_| "bad Operator grant")?;
        if grants.next().is_some() || !crate::names::is_id(person) || person == rec.person
            || until > 9_007_199_254_740_991 || deadline != until.to_string()
        {
            return Err("bad Operator grant");
        }
        Ok(Some(Self { person: person.to_owned(), until }))
    }

    pub fn active(&self, now: i64) -> bool {
        self.until == 0 || self.until > now.max(0) as u64
    }
}

/// Numbers no person but the keeper's own may claim.
pub const RESERVED_EXTS: &[&str] = &["0", "000", "911", "112", "999", "411"];
/// Live extensions one person other than the keeper's own may hold.
pub const MAX_EXTS_PER_PERSON: usize = 1;

/// The channel one extension's directory record names, `dial:ext:<N>`.
pub fn ext_chan(ext: &str) -> String {
    format!("dial:ext:{ext}")
}

/// Canonical extension: 1 to 6 ASCII digits, `#` and spaces trimmed,
/// leading zeros dropped (`007` is `7`). `0` stays `0`; any other run of
/// zeros is `000`.
pub fn canon_ext(raw: &str) -> Option<String> {
    let s = raw.trim().trim_start_matches('#').trim();
    if s.is_empty() || s.len() > 6 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s == OPERATOR_EXT {
        return Some(OPERATOR_EXT.to_string());
    }
    let stripped = s.trim_start_matches('0');
    if stripped.is_empty() {
        return Some("000".to_string());
    }
    Some(stripped.to_string())
}

/// Whether a canonical extension is reserved.
pub fn is_reserved(ext: &str) -> bool {
    RESERVED_EXTS.contains(&ext)
}

/// The extension an object id claims, when the id is a directory record.
pub fn ext_of(id: &str) -> Option<&str> {
    id.strip_prefix(EXT_PREFIX)
}

/// The shape check for a directory record: its id names a canonical
/// extension, and it names both the directory channel and its own
/// extension channel (so `tune dial:ext:<N>` finds it). `Ok(ext)`.
pub fn check_record(id: &str, chans: &[String]) -> Result<String, &'static str> {
    let raw = ext_of(id).ok_or("not a dial record")?;
    let ext = canon_ext(raw).ok_or("bad extension")?;
    if ext != raw {
        return Err("bad extension");
    }
    let own = ext_chan(&ext);
    if !chans.iter().any(|c| c == DIR_CHAN) || !chans.iter().any(|c| *c == own) {
        return Err("bad channels");
    }
    Ok(ext)
}

/// The claim rule. `holder` is the person holding the number now (if
/// any), `held_by_person` how many other live numbers the claimant holds,
/// `host` whether the claimant is the keeper's own person.
pub fn admit_claim(
    ext: &str,
    person: &str,
    holder: Option<&str>,
    held_by_person: usize,
    host: bool,
) -> Result<(), &'static str> {
    if is_reserved(ext) && !host {
        return Err("reserved");
    }
    if let Some(h) = holder {
        if h != person {
            return Err("taken");
        }
        return Ok(());
    }
    if !host && held_by_person >= MAX_EXTS_PER_PERSON {
        return Err("one extension per person");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify dial.operator.delegate]
    #[test]
    fn operator_expiry_is_exclusive_and_zero_is_open() {
        let mut grant = Grant { person: "pat".into(), until: 100 };
        assert!(grant.active(99));
        assert!(!grant.active(100));
        assert!(!grant.active(101));
        grant.until = 0;
        assert!(grant.active(i64::MAX));
    }

    #[test]
    fn canon_rules() {
        assert_eq!(canon_ext("0").as_deref(), Some("0"));
        assert_eq!(canon_ext("#42").as_deref(), Some("42"));
        assert_eq!(canon_ext("007").as_deref(), Some("7"));
        assert_eq!(canon_ext("00").as_deref(), Some("000"));
        assert_eq!(canon_ext(" 911 ").as_deref(), Some("911"));
        assert_eq!(canon_ext("1234567"), None);
        assert_eq!(canon_ext("4a"), None);
        assert_eq!(canon_ext(""), None);
    }

    #[test]
    fn reserved_numbers_are_the_hosts() {
        for ext in RESERVED_EXTS {
            assert_eq!(admit_claim(ext, "p", None, 0, false), Err("reserved"));
            assert_eq!(admit_claim(ext, "p", None, 0, true), Ok(()));
        }
    }

    #[test]
    fn first_claim_wins() {
        assert_eq!(admit_claim("42", "a", None, 0, false), Ok(()));
        assert_eq!(admit_claim("42", "b", Some("a"), 0, false), Err("taken"));
        assert_eq!(admit_claim("42", "a", Some("a"), 0, false), Ok(()));
        assert_eq!(admit_claim("43", "a", None, 1, false), Err("one extension per person"));
    }

    #[test]
    fn record_shape() {
        let chans = vec![DIR_CHAN.to_string(), ext_chan("42")];
        assert_eq!(check_record("dial.ext.42", &chans), Ok("42".to_string()));
        assert_eq!(check_record("dial.ext.042", &chans), Err("bad extension"));
        assert_eq!(check_record("dial.ext.42", &[DIR_CHAN.to_string()]), Err("bad channels"));
        assert_eq!(check_record("ink", &chans), Err("not a dial record"));
    }
}
