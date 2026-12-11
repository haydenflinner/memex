-- Who joined and what they want to make, both optional. We read them to
-- build each person a start page for what they described.
ALTER TABLE waitlist ADD COLUMN persona TEXT NOT NULL DEFAULT '';
ALTER TABLE waitlist ADD COLUMN wants TEXT NOT NULL DEFAULT '';
