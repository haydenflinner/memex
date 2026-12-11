CREATE TABLE waitlist_notifications (
    email TEXT PRIMARY KEY REFERENCES waitlist(email) ON DELETE CASCADE,
    state TEXT NOT NULL CHECK (state IN ('queued', 'sending', 'sent', 'failed')),
    updated_at INTEGER NOT NULL
);
