//! Trophy claims. The check behind `game::achieve`/`game::score`.
//!
//! A claim (the web's `trophies.ts` files it on the player's trophies
//! page) names three content-addressed blobs: the game's exact source,
//! the env it started in, and the input tape. Every fed frame, frame 0
//! carrying the seed, the VM's only entropy. [`verify`] is the whole
//! decision: the blobs are the ones the claim names, the tape is as long
//! as it says, and replaying it against that code (`game::replay_claims`)
//! emits what's claimed. Like re-executing a transaction: no trust in the
//! host that stored the blobs or the client that made them. The browser
//! runs this through wasm (`trophyVerify`); anything native can link it.
//!
//! What it can't establish is who made the inputs — a bot's tape replays
//! too — or whether the code is the game's official release (that's a
//! signed listing by the game page's managers, checked by the caller).

use serde::{Deserialize, Serialize};

use crate::game::{replay_claims, GameEnv, Replayed};

/// The game a claim was earned in: its page roster (none for a page
/// that doesn't sync) and name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimGame {
    pub roster: Option<String>,
    pub name: String,
}

/// One claim as it sits on a trophies page (JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Claim {
    /// `"a"` an achievement, `"s"` a score.
    pub k: String,
    /// The achievement's name, or the leaderboard's.
    pub name: String,
    /// A score's value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    pub game: ClaimGame,
    /// blake3 hex of the source, the env JSON, the encoded tape.
    pub code: String,
    pub env: String,
    pub tape: String,
    /// The frame it fired on (as the claimant saw it) and the tape length.
    pub frame: u64,
    pub frames: u64,
    pub at: f64,
}

fn is_hash(h: &str) -> bool {
    h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Claim {
    /// Parse and check the shape: a known kind, hashes that are hashes,
    /// a finite value on a score.
    pub fn parse(json: &str) -> Result<Claim, String> {
        let c: Claim = serde_json::from_str(json).map_err(|e| format!("not a claim: {e}"))?;
        if c.k != "a" && c.k != "s" {
            return Err(format!("unknown claim kind {:?}", c.k));
        }
        if c.name.trim().is_empty() {
            return Err("a claim needs a name".into());
        }
        if ![&c.code, &c.env, &c.tape].iter().all(|h| is_hash(h)) {
            return Err("a claim names its blobs by blake3 hash".into());
        }
        if c.k == "s" && !c.value.is_some_and(f64::is_finite) {
            return Err("a score claim needs a value".into());
        }
        Ok(c)
    }

    /// Its entry key on a trophies page: `a.<game>.<name>` / `s.<game>.<board>`.
    pub fn key(&self) -> String {
        format!("{}.{}.{}", self.k, game_key(&self.game), self.name)
    }
}

/// The game part of a key. Its roster, or `~<name>` off the network.
pub fn game_key(g: &ClaimGame) -> String {
    g.roster
        .clone()
        .unwrap_or_else(|| format!("~{}", g.name.to_lowercase()))
}

/// Does a replay back the claim? An achievement must fire (anywhere in
/// the tape, it may hold a few frames past what the claimant drew); a
/// score must post exactly its value to its board.
pub fn backs(c: &Claim, r: &Replayed) -> Result<(), String> {
    if r.frames < c.frames {
        if let Some(e) = &r.error {
            return Err(format!(
                "the replay faulted at frame {}: {}",
                r.frames,
                e.lines().next().unwrap_or("")
            ));
        }
    }
    let fired = if c.k == "a" {
        r.achieved.iter().any(|(n, _)| *n == c.name)
    } else {
        r.scores
            .iter()
            .any(|(b, v, _)| *b == c.name && Some(*v) == c.value)
    };
    if fired {
        Ok(())
    } else if c.k == "a" {
        Err(format!("the replay never unlocks “{}”", c.name))
    } else {
        Err(format!(
            "the replay never posts {} to “{}”",
            c.value.unwrap_or(f64::NAN),
            c.name
        ))
    }
}

/// The whole check. `code`/`env`/`tape` are the blob bytes the claim
/// names (fetched from anywhere, their hashes are checked here);
/// `frames` is the tape decoded (each a `gameFrameAt` input JSON).
/// Tapes past `max_frames` are refused before running.
pub fn verify(
    c: &Claim,
    code: &[u8],
    env: &[u8],
    tape: &[u8],
    frames: &[String],
    max_frames: usize,
) -> Result<(), String> {
    for (what, bytes, want) in [
        ("code", code, &c.code),
        ("env", env, &c.env),
        ("tape", tape, &c.tape),
    ] {
        if blake3::hash(bytes).to_hex().as_str() != want {
            return Err(format!("the {what} blob isn't the one the claim names"));
        }
    }
    if frames.len() as u64 != c.frames {
        return Err(format!(
            "the tape holds {} frames, the claim says {}",
            frames.len(),
            c.frames
        ));
    }
    if frames.len() > max_frames {
        return Err(format!(
            "a {}-frame tape is past the {max_frames}-frame replay cap",
            frames.len()
        ));
    }
    let source = std::str::from_utf8(code).map_err(|_| "the code isn't text".to_string())?;
    let env: serde_json::Value =
        serde_json::from_slice(env).map_err(|e| format!("the env isn't JSON: {e}"))?;
    let env = (!env.is_null()).then(|| GameEnv::from_json(&env));
    let frames = frames
        .iter()
        .map(|f| serde_json::from_str::<serde_json::Value>(f))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("a tape frame isn't JSON: {e}"))?;
    let r = replay_claims(source, env, &frames).map_err(|e| {
        format!(
            "the code doesn't compile: {}",
            e.lines().next().unwrap_or("")
        )
    })?;
    backs(c, &r)
}

/// `{"s":"ok"}` / `{"s":"bad","why":…}`. The verdict as the web reads it.
pub fn verdict_json(v: &Result<(), String>) -> serde_json::Value {
    match v {
        Ok(()) => serde_json::json!({ "s": "ok" }),
        Err(why) => serde_json::json!({ "s": "bad", "why": why }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r##"
use game;
let presses = 0;
while !game::quitting() {
    let inp = game::input();
    if inp.held.contains(Key::X) {
        presses += 1;
        if presses == 2 { game::achieve("double"); }
        game::score("presses", presses.to_float());
    }
    game::yield_frame();
}
"##;

    fn hash(b: &[u8]) -> String {
        blake3::hash(b).to_hex().to_string()
    }

    fn tape() -> Vec<String> {
        let f = |held: &[&str]| {
            serde_json::json!({"held": held, "dt": 1.0 / 60.0, "events": []}).to_string()
        };
        let mut t = vec![
            serde_json::json!({"held": [], "dt": 1.0 / 60.0, "events": [], "seed": 3}).to_string(),
        ];
        t.extend([f(&["x"]), f(&[]), f(&["x"]), f(&[])]);
        t
    }

    /// The tape's "encoded" bytes stand in as its JSON here, `verify`
    /// only hashes them; decoding is the caller's.
    fn claim(k: &str, name: &str, value: Option<f64>) -> (Claim, Vec<u8>, Vec<u8>, Vec<u8>) {
        let code = SRC.as_bytes().to_vec();
        let env = b"null".to_vec();
        let tape_bytes = serde_json::to_vec(&tape()).unwrap();
        let c = Claim {
            k: k.into(),
            name: name.into(),
            value,
            game: ClaimGame {
                roster: None,
                name: "Tapper".into(),
            },
            code: hash(&code),
            env: hash(&env),
            tape: hash(&tape_bytes),
            frame: 3,
            frames: 5,
            at: 0.0,
        };
        (c, code, env, tape_bytes)
    }

    fn check(c: &Claim, code: &[u8], env: &[u8], tape_bytes: &[u8]) -> Result<(), String> {
        verify(c, code, env, tape_bytes, &tape(), 1000)
    }

    #[test]
    fn an_earned_unlock_and_score_verify() {
        let (c, code, env, t) = claim("a", "double", None);
        assert_eq!(check(&c, &code, &env, &t), Ok(()));
        let (c, code, env, t) = claim("s", "presses", Some(2.0));
        assert_eq!(check(&c, &code, &env, &t), Ok(()));
        assert_eq!(c.key(), "s.~tapper.presses");
        // The claim round-trips through its JSON.
        assert_eq!(
            Claim::parse(&serde_json::to_string(&c).unwrap()).unwrap(),
            c
        );
    }

    #[test]
    fn claims_the_tape_never_earns_are_refused() {
        let (c, code, env, t) = claim("a", "triple", None);
        assert!(check(&c, &code, &env, &t)
            .unwrap_err()
            .contains("never unlocks"));
        let (c, code, env, t) = claim("s", "presses", Some(99.0));
        assert!(check(&c, &code, &env, &t)
            .unwrap_err()
            .contains("never posts 99"));
    }

    #[test]
    fn swapped_blobs_and_short_tapes_are_refused() {
        let (c, _, env, t) = claim("a", "double", None);
        // Easier code (every press unlocks) can't stand in for the real one.
        let easy = SRC.replace("presses == 2", "presses >= 1");
        assert!(check(&c, easy.as_bytes(), &env, &t)
            .unwrap_err()
            .contains("code blob"));
        let (mut c, code, env, t) = claim("a", "double", None);
        c.frames = 4;
        assert!(check(&c, &code, &env, &t)
            .unwrap_err()
            .contains("holds 5 frames"));
        let (c, code, env, t) = claim("a", "double", None);
        assert!(verify(&c, &code, &env, &t, &tape(), 3)
            .unwrap_err()
            .contains("replay cap"));
    }

    #[test]
    fn malformed_claims_dont_parse() {
        let (c, ..) = claim("a", "double", None);
        let mut v = serde_json::to_value(&c).unwrap();
        v["code"] = "nope".into();
        assert!(Claim::parse(&v.to_string()).is_err());
        let mut v = serde_json::to_value(&c).unwrap();
        v["k"] = "x".into();
        assert!(Claim::parse(&v.to_string()).is_err());
        let (c, ..) = claim("s", "presses", None);
        assert!(Claim::parse(&serde_json::to_string(&c).unwrap()).is_err());
    }
}
