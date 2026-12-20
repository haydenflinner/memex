//! True 0ms-debounce Vim-speed modal editor card.
//!
//! Mutates a chunked rope buffer directly on keystroke with zero synchronous
//! CRDT merge, VM eval, or Typst compile on the UI thread. Every edit emits a
//! [`CardDelta`] into a bounded non-blocking channel drained by `doc_worker`.

use std::sync::mpsc::SyncSender;

/// Maximum bytes per rope leaf chunk.
const CHUNK_CAP: usize = 512;

/// Non-blocking delta sent to `doc_worker` after each buffer mutation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardDelta {
    pub card_id: String,
    pub rev: u64,
    pub byte_start: usize,
    pub byte_end: usize,
    pub inserted: String,
}

/// Chunked UTF-8 rope supporting O(chunks) edit dispatch and line indexing.
///
/// When the `gpui` feature is enabled, `gpui_pre_sum_tree` can be layered as
/// a B-tree summary index over these exact UTF-8 chunks without changing any
/// public method signature.
#[derive(Clone, Debug)]
pub struct TextRope {
    chunks: Vec<String>,
    total_bytes: usize,
}

impl Default for TextRope {
    fn default() -> Self {
        Self::new()
    }
}

impl TextRope {
    pub fn new() -> Self {
        Self {
            chunks: Vec::new(),
            total_bytes: 0,
        }
    }

    pub fn from_str(text: &str) -> Self {
        let mut rope = Self::new();
        rope.insert(0, text);
        rope
    }

    pub fn len_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn is_empty(&self) -> bool {
        self.total_bytes == 0
    }

    pub fn as_string(&self) -> String {
        let mut out = String::with_capacity(self.total_bytes);
        for c in &self.chunks {
            out.push_str(c);
        }
        out
    }

    fn locate(&self, byte_idx: usize) -> (usize, usize) {
        let target = byte_idx.min(self.total_bytes);
        let mut seen = 0usize;
        for (i, chunk) in self.chunks.iter().enumerate() {
            if target <= seen + chunk.len() {
                return (i, target - seen);
            }
            seen += chunk.len();
        }
        (self.chunks.len(), 0)
    }

    fn split_oversized(&mut self, idx: usize) {
        while idx < self.chunks.len() && self.chunks[idx].len() > CHUNK_CAP {
            let mut split_at = CHUNK_CAP;
            while split_at > 0 && !self.chunks[idx].is_char_boundary(split_at) {
                split_at -= 1;
            }
            if split_at == 0 {
                break;
            }
            let tail = self.chunks[idx].split_off(split_at);
            self.chunks.insert(idx + 1, tail);
        }
    }

    pub fn insert(&mut self, byte_idx: usize, text: &str) {
        if text.is_empty() {
            return;
        }
        let clamped = byte_idx.min(self.total_bytes);
        if self.chunks.is_empty() {
            self.chunks.push(text.to_owned());
            self.total_bytes = text.len();
            self.split_oversized(0);
            return;
        }
        let (chunk_idx, local) = self.locate(clamped);
        if chunk_idx == self.chunks.len() {
            self.chunks.push(text.to_owned());
            self.total_bytes += text.len();
            self.split_oversized(chunk_idx);
        } else {
            let mut safe = local;
            while safe > 0 && !self.chunks[chunk_idx].is_char_boundary(safe) {
                safe -= 1;
            }
            self.chunks[chunk_idx].insert_str(safe, text);
            self.total_bytes += text.len();
            self.split_oversized(chunk_idx);
        }
    }

    pub fn remove_range(&mut self, start: usize, end: usize) -> String {
        let s = start.min(self.total_bytes);
        let e = end.min(self.total_bytes);
        if s >= e || self.chunks.is_empty() {
            return String::new();
        }
        let (sc, sl) = self.locate(s);
        let (ec, el) = self.locate(e);
        if sc == ec {
            let chunk = &mut self.chunks[sc];
            let a = floor_char_boundary(chunk, sl);
            let b = floor_char_boundary(chunk, el);
            let removed: String = chunk.drain(a..b).collect();
            self.total_bytes -= removed.len();
            if chunk.is_empty() {
                self.chunks.remove(sc);
            }
            return removed;
        }

        let mut removed = String::with_capacity(e - s);
        let first_a = floor_char_boundary(&self.chunks[sc], sl);
        removed.push_str(&self.chunks[sc][first_a..]);
        self.chunks[sc].truncate(first_a);

        for mid in (sc + 1)..ec {
            removed.push_str(&self.chunks[mid]);
        }

        let last_b = floor_char_boundary(&self.chunks[ec], el);
        removed.push_str(&self.chunks[ec][..last_b]);
        self.chunks[ec].drain(..last_b);

        if ec > sc + 1 {
            self.chunks.drain((sc + 1)..ec);
        }
        self.chunks.retain(|c| !c.is_empty());
        self.total_bytes -= removed.len();
        removed
    }
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    let mut i = idx.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Modal Vim state matching `modal.lina`'s core subset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VimMode {
    Normal,
    Insert,
    VisualLine,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PendingOp {
    Delete,
    Change,
    Yank,
}

/// 0ms-debounce editor card with async delta hand-off.
pub struct RopeCard {
    pub card_id: String,
    pub rev: u64,
    pub rope: TextRope,
    pub mode: VimMode,
    pub cursor: usize,
    pub anchor: usize,
    pub register: String,
    count_buf: usize,
    pending_op: Option<PendingOp>,
    pending_g: bool,
    delta_tx: Option<SyncSender<CardDelta>>,
    pub dropped_deltas: u64,
}

impl RopeCard {
    pub fn new(card_id: impl Into<String>, initial: &str) -> Self {
        Self {
            card_id: card_id.into(),
            rev: 0,
            rope: TextRope::from_str(initial),
            mode: VimMode::Normal,
            cursor: 0,
            anchor: 0,
            register: String::new(),
            count_buf: 0,
            pending_op: None,
            pending_g: false,
            delta_tx: None,
            dropped_deltas: 0,
        }
    }

    pub fn with_delta_sender(mut self, tx: SyncSender<CardDelta>) -> Self {
        self.delta_tx = Some(tx);
        self
    }

    pub fn text(&self) -> String {
        self.rope.as_string()
    }

    fn emit_delta(&mut self, byte_start: usize, byte_end: usize, inserted: String) {
        self.rev += 1;
        if let Some(ref tx) = self.delta_tx {
            let delta = CardDelta {
                card_id: self.card_id.clone(),
                rev: self.rev,
                byte_start,
                byte_end,
                inserted,
            };
            if tx.try_send(delta).is_err() {
                self.dropped_deltas += 1;
            }
        }
    }

    fn take_count(&mut self) -> usize {
        let c = self.count_buf;
        self.count_buf = 0;
        if c == 0 { 1 } else { c }
    }

    /// Process a single key immediately with zero debounce timers.
    // r[impl native.gpui.zero-debounce-rope]
    pub fn handle_key(&mut self, key: &str) -> bool {
        match self.mode {
            VimMode::Insert => self.handle_insert(key),
            VimMode::Normal => self.handle_normal(key),
            VimMode::VisualLine => self.handle_visual_line(key),
        }
    }

    fn handle_insert(&mut self, key: &str) -> bool {
        match key {
            "Escape" | "Esc" => {
                self.mode = VimMode::Normal;
                if self.cursor > 0 {
                    let text = self.rope.as_string();
                    self.cursor = prev_char_idx(&text, self.cursor);
                }
                true
            }
            "Backspace" => {
                if self.cursor == 0 {
                    return false;
                }
                let text = self.rope.as_string();
                let prev = prev_char_idx(&text, self.cursor);
                self.rope.remove_range(prev, self.cursor);
                let end = self.cursor;
                self.cursor = prev;
                self.emit_delta(prev, end, String::new());
                true
            }
            "Enter" => {
                let pos = self.cursor;
                self.rope.insert(pos, "\n");
                self.cursor += 1;
                self.emit_delta(pos, pos, "\n".to_owned());
                true
            }
            s if s.chars().count() == 1 => {
                let pos = self.cursor;
                self.rope.insert(pos, s);
                self.cursor += s.len();
                self.emit_delta(pos, pos, s.to_owned());
                true
            }
            _ => false,
        }
    }

    fn handle_visual_line(&mut self, key: &str) -> bool {
        match key {
            "Escape" | "Esc" | "V" => {
                self.mode = VimMode::Normal;
                true
            }
            "j" => {
                let n = self.take_count();
                self.move_motion('j', n);
                true
            }
            "k" => {
                let n = self.take_count();
                self.move_motion('k', n);
                true
            }
            "d" | "y" => {
                let text = self.rope.as_string();
                let (a_start, a_end) = line_bounds(&text, self.anchor);
                let (c_start, c_end) = line_bounds(&text, self.cursor);
                let start = a_start.min(c_start);
                let mut end = a_end.max(c_end);
                if end < text.len() && text.as_bytes()[end] == b'\n' {
                    end += 1;
                }
                self.register = text[start..end].to_owned();
                if key == "d" {
                    self.rope.remove_range(start, end);
                    self.cursor = start.min(self.rope.len_bytes());
                    self.emit_delta(start, end, String::new());
                }
                self.mode = VimMode::Normal;
                true
            }
            _ => false,
        }
    }

    fn handle_normal(&mut self, key: &str) -> bool {
        if key == "Escape" || key == "Esc" {
            self.count_buf = 0;
            self.pending_op = None;
            self.pending_g = false;
            return true;
        }
        if key.len() == 1 {
            let ch = key.chars().next().unwrap_or('\0');
            if ch.is_ascii_digit() && (ch != '0' || self.count_buf > 0) {
                let digit = (ch as u8 - b'0') as usize;
                self.count_buf = self.count_buf.saturating_mul(10).saturating_add(digit);
                return true;
            }
            if self.pending_g {
                self.pending_g = false;
                if ch == 'g' {
                    let count = self.take_count();
                    let target = if count == 1 {
                        0
                    } else {
                        goto_line_byte(&self.rope.as_string(), count)
                    };
                    return self.apply_op_or_move(target);
                }
                return false;
            }
            if let Some(op) = self.pending_op {
                let same_line_op = matches!(
                    (op, ch),
                    (PendingOp::Delete, 'd') | (PendingOp::Change, 'c') | (PendingOp::Yank, 'y')
                );
                if same_line_op {
                    self.pending_op = None;
                    let text = self.rope.as_string();
                    let (start, mut end) = line_bounds(&text, self.cursor);
                    if end < text.len() && text.as_bytes()[end] == b'\n' && op != PendingOp::Change
                    {
                        end += 1;
                    }
                    self.apply_range_op(op, start, end);
                    return true;
                }
            }
            match ch {
                'g' => {
                    self.pending_g = true;
                    return true;
                }
                'G' => {
                    let text = self.rope.as_string();
                    let target = if self.count_buf == 0 {
                        last_line_start(&text)
                    } else {
                        let count = self.take_count();
                        goto_line_byte(&text, count)
                    };
                    return self.apply_op_or_move(target);
                }
                'h' | 'j' | 'k' | 'l' | 'w' | 'b' | 'e' | '0' | '$' => {
                    let count = self.take_count();
                    let target = self.compute_motion(ch, count);
                    return self.apply_op_or_move(target);
                }
                'd' => {
                    self.pending_op = Some(PendingOp::Delete);
                    return true;
                }
                'c' => {
                    self.pending_op = Some(PendingOp::Change);
                    return true;
                }
                'y' => {
                    self.pending_op = Some(PendingOp::Yank);
                    return true;
                }
                'i' => {
                    self.mode = VimMode::Insert;
                    return true;
                }
                'a' => {
                    let text = self.rope.as_string();
                    if self.cursor < text.len() {
                        self.cursor = next_char_idx(&text, self.cursor);
                    }
                    self.mode = VimMode::Insert;
                    return true;
                }
                'o' => {
                    let text = self.rope.as_string();
                    let (_, end) = line_bounds(&text, self.cursor);
                    self.rope.insert(end, "\n");
                    self.cursor = end + 1;
                    self.mode = VimMode::Insert;
                    self.emit_delta(end, end, "\n".to_owned());
                    return true;
                }
                'V' => {
                    self.anchor = self.cursor;
                    self.mode = VimMode::VisualLine;
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn apply_op_or_move(&mut self, target: usize) -> bool {
        if let Some(op) = self.pending_op.take() {
            let (s, e) = if target >= self.cursor {
                (self.cursor, target)
            } else {
                (target, self.cursor)
            };
            self.apply_range_op(op, s, e);
        } else {
            self.cursor = target.min(self.rope.len_bytes());
        }
        true
    }

    fn apply_range_op(&mut self, op: PendingOp, start: usize, end: usize) {
        let text = self.rope.as_string();
        let s = start.min(text.len());
        let e = end.min(text.len());
        if s >= e {
            if op == PendingOp::Change {
                self.mode = VimMode::Insert;
            }
            return;
        }
        self.register = text[s..e].to_owned();
        match op {
            PendingOp::Yank => {
                self.cursor = s;
            }
            PendingOp::Delete => {
                self.rope.remove_range(s, e);
                self.cursor = s.min(self.rope.len_bytes());
                self.emit_delta(s, e, String::new());
            }
            PendingOp::Change => {
                self.rope.remove_range(s, e);
                self.cursor = s;
                self.mode = VimMode::Insert;
                self.emit_delta(s, e, String::new());
            }
        }
    }

    fn move_motion(&mut self, motion: char, count: usize) {
        self.cursor = self.compute_motion(motion, count);
    }

    fn compute_motion(&self, motion: char, count: usize) -> usize {
        let text = self.rope.as_string();
        let mut pos = self.cursor.min(text.len());
        for _ in 0..count {
            pos = match motion {
                'h' => prev_char_idx(&text, pos),
                'l' => next_char_idx(&text, pos),
                '0' => line_bounds(&text, pos).0,
                '$' => line_bounds(&text, pos).1,
                'j' => move_line(&text, pos, 1),
                'k' => move_line(&text, pos, -1),
                'w' => word_forward(&text, pos),
                'b' => word_backward(&text, pos),
                'e' => word_end(&text, pos),
                _ => pos,
            };
        }
        pos
    }

    pub fn line_col(&self) -> (usize, usize) {
        let text = self.rope.as_string();
        let upto = &text[..floor_char_boundary(&text, self.cursor)];
        let line = upto.bytes().filter(|&b| b == b'\n').count();
        let col = upto
            .rfind('\n')
            .map(|i| upto[i + 1..].chars().count())
            .unwrap_or_else(|| upto.chars().count());
        (line, col)
    }
}

fn prev_char_idx(text: &str, idx: usize) -> usize {
    let clamped = floor_char_boundary(text, idx);
    text[..clamped]
        .char_indices()
        .last()
        .map(|(i, _)| i)
        .unwrap_or(0)
}

fn next_char_idx(text: &str, idx: usize) -> usize {
    let clamped = floor_char_boundary(text, idx);
    if clamped >= text.len() {
        return text.len();
    }
    text[clamped..]
        .chars()
        .next()
        .map(|c| clamped + c.len_utf8())
        .unwrap_or(text.len())
}

fn line_bounds(text: &str, idx: usize) -> (usize, usize) {
    let c = floor_char_boundary(text, idx);
    let start = text[..c].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = text[c..].find('\n').map(|i| c + i).unwrap_or(text.len());
    (start, end)
}

fn last_line_start(text: &str) -> usize {
    text.trim_end_matches('\n')
        .rfind('\n')
        .map(|i| i + 1)
        .unwrap_or(0)
}

fn goto_line_byte(text: &str, line_1based: usize) -> usize {
    if line_1based <= 1 {
        return 0;
    }
    let mut cur = 1usize;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            cur += 1;
            if cur == line_1based {
                return i + 1;
            }
        }
    }
    last_line_start(text)
}

fn move_line(text: &str, idx: usize, dir: isize) -> usize {
    let (start, end) = line_bounds(text, idx);
    let col = text[start..floor_char_boundary(text, idx)].chars().count();
    let target_start = if dir > 0 {
        if end >= text.len() {
            return idx;
        }
        end + 1
    } else {
        if start == 0 {
            return idx;
        }
        line_bounds(text, start - 1).0
    };
    let (_, target_end) = line_bounds(text, target_start);
    let line = &text[target_start..target_end];
    let byte_off = line
        .char_indices()
        .nth(col)
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    target_start + byte_off
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_forward(text: &str, idx: usize) -> usize {
    let mut it = text[floor_char_boundary(text, idx)..].char_indices();
    let mut in_word = false;
    let mut passed_gap = false;
    if let Some((_, first)) = it.next() {
        in_word = is_word_char(first);
    }
    for (off, c) in it {
        let w = is_word_char(c);
        if c.is_whitespace() {
            passed_gap = true;
            in_word = false;
        } else if passed_gap || w != in_word {
            return floor_char_boundary(text, idx) + off;
        }
    }
    text.len()
}

fn word_backward(text: &str, idx: usize) -> usize {
    let c = floor_char_boundary(text, idx);
    let chars: Vec<(usize, char)> = text[..c].char_indices().collect();
    let mut i = chars.len();
    while i > 0 && chars[i - 1].1.is_whitespace() {
        i -= 1;
    }
    if i == 0 {
        return 0;
    }
    let want_word = is_word_char(chars[i - 1].1);
    while i > 0 && is_word_char(chars[i - 1].1) == want_word && !chars[i - 1].1.is_whitespace() {
        i -= 1;
    }
    chars[i].0
}

fn word_end(text: &str, idx: usize) -> usize {
    let base = floor_char_boundary(text, idx);
    let mut it = text[base..].char_indices().peekable();
    let _ = it.next();
    while let Some(&(_, c)) = it.peek() {
        if c.is_whitespace() {
            it.next();
        } else {
            break;
        }
    }
    let Some((start_off, first)) = it.next() else {
        return text.len();
    };
    let want_word = is_word_char(first);
    let mut last = base + start_off;
    for (off, c) in it {
        if c.is_whitespace() || is_word_char(c) != want_word {
            break;
        }
        last = base + off;
    }
    last
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    // r[verify native.gpui.zero-debounce-rope]
    #[test]
    fn rope_insert_remove_across_chunks() {
        let seed = "alpha beta gamma delta\n".repeat(40);
        let mut rope = TextRope::from_str(&seed);
        assert!(rope.chunks.len() > 1);
        rope.insert(120, "ZAP!");
        let removed = rope.remove_range(120, 124);
        assert_eq!(removed, "ZAP!");
        assert_eq!(rope.as_string(), seed);
    }

    // r[verify native.gpui.zero-debounce-rope]
    #[test]
    fn vim_motions_operators_and_async_deltas() {
        let (tx, rx) = mpsc::sync_channel(16);
        let mut card = RopeCard::new("c1", "one two three\nfour five\nsix").with_delta_sender(tx);

        assert!(card.handle_key("w"));
        assert_eq!(card.line_col(), (0, 4));
        assert!(card.handle_key("2"));
        assert!(card.handle_key("j"));
        assert_eq!(card.line_col().0, 2);
        assert!(card.handle_key("g"));
        assert!(card.handle_key("g"));
        assert_eq!(card.cursor, 0);

        // Delete first word with `dw`
        card.handle_key("d");
        card.handle_key("w");
        assert_eq!(card.register, "one ");
        assert!(card.text().starts_with("two three"));

        // Visual line yank on line 0 (`V` then `y`)
        card.handle_key("V");
        card.handle_key("y");
        assert_eq!(card.register, "two three\n");
        assert_eq!(card.mode, VimMode::Normal);

        // Insert mode emits deltas immediately without timers
        card.handle_key("i");
        card.handle_key("!");
        card.handle_key("Esc");
        assert!(card.text().starts_with("!two three"));

        let d1 = rx.try_recv().expect("delete delta");
        let d2 = rx.try_recv().expect("insert delta");
        assert_eq!(d1.card_id, "c1");
        assert_eq!(d2.inserted, "!");
        assert_eq!(card.dropped_deltas, 0);
    }
}
