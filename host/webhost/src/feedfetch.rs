//! The feed reader's fetcher: when to poll each followed feed, and how
//! to ask without fetching a feed that has not changed.
//!
//! The core is sans-IO. [`FeedPoll`] holds one feed's schedule and its
//! HTTP validators; [`FeedPoll::next_due`] says when to poll it next,
//! [`FeedPoll::request_headers`] gives the conditional request, and
//! [`FeedPoll::record`] reads the answer. [`fetch`] is the thin async
//! shell that sends one request with `reqwest`.
//!
//! A feed's cadence is the importance the reader gave it in feed-kit
//! (`IMPORTANCE_NAMES`: real-time, daily, weekly, monthly, yearly). A
//! slow blog is polled rarely, so a reader who follows hundreds of
//! sites does not load any of them. A per-feed override replaces the
//! cadence, within limits. Times are whole minutes since the Unix
//! epoch, the unit feed-kit uses.

use std::time::Duration;

/// The shortest poll interval a per-feed override can ask for.
pub const MIN_EVERY_MIN: i64 = 5;
/// The longest poll interval a per-feed override can ask for.
pub const MAX_EVERY_MIN: i64 = 365 * 1440;
/// Failed polls back off, doubling each time, to at most this.
pub const MAX_BACKOFF_MIN: i64 = 7 * 1440;
/// The largest feed body the fetcher reads.
pub const MAX_FEED_BYTES: usize = 4 << 20;

/// How often a feed changes, as the reader sees it (feed-kit `Importance`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    RealTime,
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Cadence {
    /// The cadence feed-kit names `name` (`IMPORTANCE_NAMES`).
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "real-time" => Some(Self::RealTime),
            "daily" => Some(Self::Daily),
            "weekly" => Some(Self::Weekly),
            "monthly" => Some(Self::Monthly),
            "yearly" => Some(Self::Yearly),
            _ => None,
        }
    }

    /// Minutes between polls: a few polls in each period of the cadence,
    /// so a new post shows up well inside its own period.
    // r[impl feed.fetch.cadence]
    pub fn every_min(self) -> i64 {
        match self {
            Self::RealTime => 15,
            Self::Daily => 6 * 60,
            Self::Weekly => 1440,
            Self::Monthly => 7 * 1440,
            Self::Yearly => 30 * 1440,
        }
    }
}

/// One followed feed's schedule and HTTP validators.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedPoll {
    pub url: String,
    pub cadence: Cadence,
    /// A per-feed interval in minutes that replaces the cadence's.
    pub every_min: Option<i64>,
    /// The last `ETag` the server sent.
    pub etag: Option<String>,
    /// The last `Last-Modified` the server sent, kept verbatim.
    pub last_modified: Option<String>,
    /// When the last poll finished, if there was one.
    pub last_poll: Option<i64>,
    /// Failed polls in a row.
    pub failures: u32,
    /// The earliest next poll a `Retry-After` asked for.
    pub retry_at: Option<i64>,
}

/// What one poll found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    /// 2xx: a new body to parse.
    Changed,
    /// 304: the feed is as it was.
    NotModified,
    /// 429 or 503: the server asked us to wait.
    Throttled,
    /// Any other status, or no answer (status 0).
    Failed { status: u16 },
}

impl FeedPoll {
    pub fn new(url: impl Into<String>, cadence: Cadence) -> Self {
        Self {
            url: url.into(),
            cadence,
            every_min: None,
            etag: None,
            last_modified: None,
            last_poll: None,
            failures: 0,
            retry_at: None,
        }
    }

    /// Minutes between polls: the override, held within limits, else
    /// the cadence's.
    // r[impl feed.fetch.override]
    pub fn interval(&self) -> i64 {
        match self.every_min {
            Some(m) => m.clamp(MIN_EVERY_MIN, MAX_EVERY_MIN),
            None => self.cadence.every_min(),
        }
    }

    /// A small fixed offset for this feed, under a tenth of its interval
    /// and under an hour, so feeds that share a cadence do not all
    /// poll in the same minute.
    pub fn spread(&self) -> i64 {
        let room = (self.interval() / 10).min(60);
        if room <= 0 {
            return 0;
        }
        let h = blake3::hash(self.url.as_bytes());
        let b = h.as_bytes();
        i64::from(u16::from_le_bytes([b[0], b[1]])) % room
    }

    /// When to poll next, in minutes since the epoch. A feed never
    /// polled is due at once. Failures double the wait, to at most
    /// [`MAX_BACKOFF_MIN`] (or the interval, when that is longer).
    // r[impl feed.fetch.cadence]
    pub fn next_due(&self) -> i64 {
        let Some(last) = self.last_poll else {
            return self.retry_at.unwrap_or(i64::MIN);
        };
        let base = self.interval();
        let wait = if self.failures == 0 {
            base
        } else {
            let doubled = base.saturating_mul(1_i64 << self.failures.min(20));
            doubled.min(MAX_BACKOFF_MIN.max(base))
        };
        let due = last.saturating_add(wait).saturating_add(self.spread());
        due.max(self.retry_at.unwrap_or(i64::MIN))
    }

    pub fn is_due(&self, now: i64) -> bool {
        self.next_due() <= now
    }

    /// The request headers for a poll: what the fetcher accepts, and the
    /// validators from the last answer, so an unchanged feed costs a 304.
    // r[impl feed.fetch.conditional]
    pub fn request_headers(&self) -> Vec<(&'static str, String)> {
        let mut out = vec![
            (
                "accept",
                "application/rss+xml, application/atom+xml, application/feed+json, \
                 application/xml;q=0.9, text/xml;q=0.9, */*;q=0.5"
                    .to_owned(),
            ),
            ("user-agent", "Memex-FeedReader/1".to_owned()),
        ];
        if let Some(e) = &self.etag {
            out.push(("if-none-match", e.clone()));
        }
        if let Some(m) = &self.last_modified {
            out.push(("if-modified-since", m.clone()));
        }
        out
    }

    /// Read one answer: its status and its headers (names in any case).
    /// A 2xx keeps the new validators; a 304 keeps the old ones.
    // r[impl feed.fetch.conditional]
    pub fn record(&mut self, now: i64, status: u16, headers: &[(String, String)]) -> Fetched {
        let header = |name: &str| {
            headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .map(|(_, v)| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        self.last_poll = Some(now);
        self.retry_at = None;
        match status {
            200..=299 => {
                self.failures = 0;
                self.etag = header("etag");
                self.last_modified = header("last-modified");
                Fetched::Changed
            }
            304 => {
                self.failures = 0;
                if let Some(e) = header("etag") {
                    self.etag = Some(e);
                }
                Fetched::NotModified
            }
            429 | 503 => {
                self.failures = self.failures.saturating_add(1);
                // Only the delta-seconds form; an HTTP-date falls back to backoff.
                if let Some(secs) = header("retry-after").and_then(|v| v.parse::<i64>().ok()) {
                    let mins = (secs.max(0) + 59) / 60;
                    self.retry_at = Some(now.saturating_add(mins.min(MAX_BACKOFF_MIN)));
                }
                Fetched::Throttled
            }
            _ => {
                self.failures = self.failures.saturating_add(1);
                Fetched::Failed { status }
            }
        }
    }
}

/// The feeds due at `now`, the longest overdue first (indices into `polls`).
pub fn due_now(polls: &[FeedPoll], now: i64) -> Vec<usize> {
    let mut due: Vec<usize> = (0..polls.len()).filter(|&i| polls[i].is_due(now)).collect();
    due.sort_by_key(|&i| (polls[i].next_due(), i));
    due
}

/// Poll one feed: send the conditional request, record the answer, and
/// return the body when the feed changed. Network errors count as a
/// failed poll (status 0).
pub async fn fetch(http: &reqwest::Client, poll: &mut FeedPoll, now: i64) -> Option<String> {
    let mut req = http.get(&poll.url).timeout(Duration::from_secs(20));
    for (k, v) in poll.request_headers() {
        req = req.header(k, v);
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(_) => {
            poll.record(now, 0, &[]);
            return None;
        }
    };
    let status = resp.status().as_u16();
    let headers: Vec<(String, String)> = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
        .collect();
    if poll.record(now, status, &headers) != Fetched::Changed {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() > MAX_FEED_BYTES {
        poll.record(now, 0, &[]);
        return None;
    }
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 29_958_240; // 2026-12-17T08:00Z, feed-kit's SEED_NOW

    fn polled(cadence: Cadence, at: i64) -> FeedPoll {
        FeedPoll {
            last_poll: Some(at),
            ..FeedPoll::new("https://blog.example/feed.xml", cadence)
        }
    }

    fn hdrs(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    // r[verify feed.fetch.cadence]
    #[test]
    fn cadence_names_match_feed_kit() {
        let names = ["real-time", "daily", "weekly", "monthly", "yearly"];
        let parsed: Vec<_> = names.iter().map(|n| Cadence::parse(n)).collect();
        assert!(parsed.iter().all(Option::is_some), "{parsed:?}");
        assert_eq!(Cadence::parse("hourly"), None);
        let every: Vec<i64> = parsed.into_iter().map(|c| c.unwrap().every_min()).collect();
        assert!(
            every.windows(2).all(|w| w[0] < w[1]),
            "slower cadences poll less: {every:?}"
        );
    }

    // r[verify feed.fetch.cadence]
    #[test]
    fn due_time_follows_the_cadence() {
        let fresh = FeedPoll::new("https://a.example/feed", Cadence::Yearly);
        assert!(fresh.is_due(T0), "a feed never polled is due at once");
        for c in [
            Cadence::RealTime,
            Cadence::Daily,
            Cadence::Weekly,
            Cadence::Monthly,
            Cadence::Yearly,
        ] {
            let p = polled(c, T0);
            let due = p.next_due();
            assert!(due >= T0 + c.every_min(), "{c:?}");
            assert!(
                due < T0 + c.every_min() + 60,
                "{c:?}: the spread stays under an hour"
            );
            assert!(p.spread() < (c.every_min() / 10).max(1), "{c:?}");
            assert!(!p.is_due(due - 1) && p.is_due(due), "{c:?}");
        }
        // The same feed always gets the same spread.
        assert_eq!(
            polled(Cadence::Daily, T0).next_due(),
            polled(Cadence::Daily, T0).next_due()
        );
    }

    // r[verify feed.fetch.override]
    #[test]
    fn a_per_blog_override_wins_within_limits() {
        let mut p = polled(Cadence::Yearly, T0);
        p.every_min = Some(120);
        assert_eq!(p.interval(), 120);
        assert!(p.next_due() < T0 + 120 + 13);
        p.every_min = Some(1);
        assert_eq!(
            p.interval(),
            MIN_EVERY_MIN,
            "an override cannot hammer a server"
        );
        p.every_min = Some(10 * 365 * 1440);
        assert_eq!(p.interval(), MAX_EVERY_MIN);
        p.every_min = None;
        assert_eq!(p.interval(), Cadence::Yearly.every_min());
    }

    // r[verify feed.fetch.cadence]
    #[test]
    fn failures_back_off_and_a_success_resets() {
        let mut p = FeedPoll::new("https://down.example/rss", Cadence::RealTime);
        p.record(T0, 500, &[]);
        let one = p.next_due() - T0 - p.spread();
        p.record(T0, 500, &[]);
        let two = p.next_due() - T0 - p.spread();
        assert_eq!((one, two), (30, 60));
        for _ in 0..30 {
            p.record(T0, 0, &[]);
        }
        assert_eq!(p.next_due() - T0 - p.spread(), MAX_BACKOFF_MIN);
        assert_eq!(p.record(T0, 200, &[]), Fetched::Changed);
        assert_eq!((p.failures, p.next_due() - T0 - p.spread()), (0, 15));
    }

    // r[verify feed.fetch.cadence]
    #[test]
    fn retry_after_delays_the_next_poll() {
        let mut p = FeedPoll::new("https://busy.example/atom.xml", Cadence::RealTime);
        let got = p.record(T0, 429, &hdrs(&[("Retry-After", "7200")]));
        assert_eq!(got, Fetched::Throttled);
        assert_eq!(p.retry_at, Some(T0 + 120));
        assert!(p.next_due() >= T0 + 120);
        // An HTTP-date form falls back to the backoff.
        let mut q = FeedPoll::new("https://busy.example/b", Cadence::RealTime);
        q.record(
            T0,
            503,
            &hdrs(&[("retry-after", "Wed, 21 Oct 2026 07:28:00 GMT")]),
        );
        assert_eq!(q.retry_at, None);
        assert_eq!(q.failures, 1);
    }

    // r[verify feed.fetch.conditional]
    #[test]
    fn conditional_headers_echo_the_last_validators() {
        let mut p = FeedPoll::new("https://blog.example/feed.xml", Cadence::Daily);
        let first: Vec<&str> = p.request_headers().iter().map(|(k, _)| *k).collect();
        assert!(!first.contains(&"if-none-match") && !first.contains(&"if-modified-since"));
        let got = p.record(
            T0,
            200,
            &hdrs(&[
                ("ETag", "\"abc123\""),
                ("Last-Modified", "Thu, 17 Dec 2026 07:00:00 GMT"),
            ]),
        );
        assert_eq!(got, Fetched::Changed);
        let h = p.request_headers();
        let find = |k: &str| h.iter().find(|(n, _)| *n == k).map(|(_, v)| v.as_str());
        assert_eq!(find("if-none-match"), Some("\"abc123\""));
        assert_eq!(
            find("if-modified-since"),
            Some("Thu, 17 Dec 2026 07:00:00 GMT")
        );
        assert!(find("accept").is_some_and(|a| a.contains("application/atom+xml")));
        // A 304 keeps the validators and is not a change.
        assert_eq!(p.record(T0 + 400, 304, &[]), Fetched::NotModified);
        assert_eq!(p.etag.as_deref(), Some("\"abc123\""));
        assert_eq!(p.last_poll, Some(T0 + 400));
        // A 200 with no validators drops the old ones.
        p.record(T0 + 800, 200, &[]);
        assert!(p
            .request_headers()
            .iter()
            .all(|(k, _)| !k.starts_with("if-")));
    }

    #[test]
    fn due_now_puts_the_longest_overdue_first() {
        let polls = vec![
            polled(Cadence::Daily, T0 - 400),
            polled(Cadence::Weekly, T0),
            FeedPoll::new("https://new.example/feed", Cadence::Monthly),
            polled(Cadence::RealTime, T0 - 20),
        ];
        let due = due_now(&polls, T0);
        assert_eq!(due.first(), Some(&2), "a never-polled feed goes first");
        assert!(!due.contains(&1), "a weekly feed polled now is not due");
        assert!(due.contains(&0));
    }
}
