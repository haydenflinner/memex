-- The waitlist: one row per address. No IP address is stored with it.
CREATE TABLE waitlist (
    email TEXT PRIMARY KEY,
    created_at INTEGER NOT NULL,   -- unix ms
    source TEXT NOT NULL DEFAULT '' -- the page the form was on
);

-- Sign-ups per visitor per day, for the rate limit. `who` is a hash of
-- the day, the client address and a secret salt, so it cannot be turned
-- back into an address. Rows older than a day are deleted on each write.
CREATE TABLE hits (
    who TEXT NOT NULL,
    day TEXT NOT NULL
);
CREATE INDEX hits_who ON hits (who);
CREATE INDEX hits_day ON hits (day);
