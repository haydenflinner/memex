//! Cursor motion over page source, counted in Unicode scalars.

/// Where the source text sits on the canvas. Paint and hit-testing share this.
#[derive(Debug, Clone, Copy)]
pub struct SourceLayout {
    pub x: f64,
    pub y: f64,
    pub size: f64,
    pub line_height: f64,
    pub char_w: f64,
    pub max_w: f64,
    pub numbered: bool,
}

impl SourceLayout {
    pub const PAGE: Self = Self {
        x: 48.0,
        y: 72.0,
        size: 22.0,
        line_height: 1.42,
        char_w: 13.0,
        max_w: 720.0,
        numbered: true,
    };

    pub fn scaled(self, scale: f32) -> Self {
        let s = scale as f64;
        Self {
            size: self.size * s,
            char_w: self.char_w * s,
            max_w: self.max_w * s.max(1.0),
            ..self
        }
    }

    /// How far left of the source origin the function-extent bar sits.
    pub const BAND_PAD: f64 = 14.0;
    /// `{n:>3} · ` / `{n:>3} ▎ ` before each source line.
    pub const GUTTER_COLS: f64 = 6.0;

    pub fn line_px(self) -> f64 {
        self.size * self.line_height
    }

    pub fn gutter(self) -> f64 {
        if self.numbered {
            Self::GUTTER_COLS * self.char_w
        } else {
            0.0
        }
    }

    pub fn band_x(self) -> f64 {
        self.x - Self::BAND_PAD
    }

    pub fn in_gutter(self, x: f64) -> bool {
        x >= self.band_x() && x < self.x + self.gutter()
    }

    /// Marker over a 1-based line range, for a fixed-origin text object.
    pub fn band_text(start_line: usize, n_lines: usize) -> String {
        let lead = start_line.saturating_sub(1);
        let n = n_lines.max(1);
        let mut s = "\n".repeat(lead);
        for i in 0..n {
            if i > 0 {
                s.push('\n');
            }
            s.push('▌');
        }
        s
    }

    pub fn hit(self, src: &str, x: f64, y: f64) -> bool {
        if x < self.x || x > self.x + self.max_w || y < self.y {
            return false;
        }
        y <= self.y + line_count(src) as f64 * self.line_px() + 8.0
    }

    /// 1-based line under a canvas y.
    pub fn line_at(self, y: f64) -> usize {
        (((y - self.y) / self.line_px()).floor() as isize).max(0) as usize + 1
    }

    /// Column to the right of the gutter under a canvas x.
    pub fn col_at(self, x: f64) -> usize {
        (((x - self.x - self.gutter()) / self.char_w).floor() as isize).max(0) as usize
    }

    /// Cursor in the page source for a canvas click on the numbered overlay.
    pub fn cursor_at(self, src: &str, x: f64, y: f64) -> usize {
        let start = cursor_at_line(src, self.line_at(y));
        let end = line_end(src, start);
        (start + self.col_at(x)).min(end)
    }

    /// Char offset an OCR accept should splice at for an ink anchor y: the
    /// end of the source line the anchor sits beside. An anchor above or
    /// below the source clamps to the document ends.
    pub fn anchor_insert(self, src: &str, y: f64) -> usize {
        let line = clamp_line(src, self.line_at(y));
        line_end(src, cursor_at_line(src, line))
    }
}

/// Where per-check result objects sit (see `paint.rs`).
#[derive(Debug, Clone, Copy)]
pub struct ResultsLayout {
    pub x: f64,
    pub y: f64,
    pub line_h: f64,
}

impl ResultsLayout {
    pub const PAGE: Self = Self {
        x: 740.0,
        y: 72.0,
        line_h: 25.0,
    };

    pub const INSPECT: Self = Self {
        x: 740.0,
        y: 330.0,
        line_h: 25.0,
    };

    pub fn index_at(self, y: f64) -> Option<usize> {
        let i = ((y - self.y) / self.line_h).floor() as isize;
        if i < 0 {
            None
        } else {
            Some(i as usize)
        }
    }

    pub fn hit_index(self, x: f64, y: f64, n: usize) -> Option<usize> {
        if n == 0 || x < self.x || y < self.y {
            return None;
        }
        self.index_at(y).filter(|&i| i < n)
    }

    pub fn scaled(self, scale: f32) -> Self {
        Self {
            line_h: self.line_h * scale as f64,
            ..self
        }
    }

    pub fn for_inspect(below_results: bool) -> Self {
        if below_results {
            Self::INSPECT
        } else {
            Self::PAGE
        }
    }
}

/// Prefix each line with a 1-based line number.
#[cfg(test)]
pub fn with_line_numbers(s: &str) -> String {
    numbered_source_from(s, 1, None, None)
}

/// Number `s` starting at global line `first_line`. `mark` (a `▎` gutter
/// band) and `arrow` (a `»` debugger marker) are global line numbers —
/// lines outside this card's span don't mark.
pub fn numbered_source_from(
    s: &str,
    first_line: usize,
    mark: Option<(usize, usize)>,
    arrow: Option<usize>,
) -> String {
    let mut lines: Vec<String> = s
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let global = first_line + i;
            numbered_line(global, line, mark, arrow == Some(global))
        })
        .collect();
    if s.ends_with('\n') {
        let global = first_line + lines.len();
        lines.push(numbered_line(global, "", mark, arrow == Some(global)));
    }
    lines.join("\n")
}

fn numbered_line(n: usize, line: &str, mark: Option<(usize, usize)>, arrow: bool) -> String {
    if arrow {
        return format!("{n:>3} »» {line}");
    }
    format!("{n:>3} {} {line}", gutter_bar(n, mark))
}

fn gutter_bar(n: usize, mark: Option<(usize, usize)>) -> &'static str {
    match mark {
        Some((lo, hi)) if (lo..=hi).contains(&n) => "▎",
        _ => "·",
    }
}

/// One code card laid out for editing: its rect-driven `SourceLayout` plus
/// the offsets it occupies inside `Page::source`'s concatenated view.
#[derive(Debug, Clone)]
pub struct CardView {
    pub id: String,
    pub layout: SourceLayout,
    pub text: String,
    /// Global char offset of the card's first char in the concat source.
    pub start: usize,
    /// Global 1-based line number of the card's first line.
    pub first_line: usize,
    /// Card text length in chars.
    pub len: usize,
}

/// The page's code cards as one editing surface: hit-testing and caret
/// math happen per card, offsets stay in the concat space every other
/// consumer (eval, store, CodeMirror) already speaks.
#[derive(Debug, Clone)]
pub struct CardsLayout {
    pub views: Vec<CardView>,
}

impl CardsLayout {
    /// `cards` is `Page::cards()` output; only code cards join the concat.
    pub fn of(cards: &[literate_page::Card], scale: f32) -> Self {
        let mut views = Vec::new();
        let mut start = 0usize;
        let mut first_line = 1usize;
        for card in cards.iter().filter(|c| c.is_code()) {
            let layout = SourceLayout {
                x: card.x,
                y: card.y,
                max_w: card.w.max(60.0) * (scale as f64).max(1.0),
                ..SourceLayout::PAGE.scaled(scale)
            };
            let len = card.text.chars().count();
            views.push(CardView {
                id: card.id.clone(),
                layout,
                text: card.text.clone(),
                start,
                first_line,
                len,
            });
            start += len + 2; // the virtual "\n\n" separator
            first_line += line_count(&card.text) + 1;
        }
        Self { views }
    }

    /// Is `(x, y)` inside any code card's text area?
    pub fn hit(&self, x: f64, y: f64) -> bool {
        self.views.iter().any(|v| v.layout.hit(&v.text, x, y))
    }

    /// Global caret offset for a canvas click inside a card.
    pub fn cursor_at(&self, x: f64, y: f64) -> usize {
        for v in &self.views {
            if v.layout.hit(&v.text, x, y) {
                return v.start + v.layout.cursor_at(&v.text, x, y).min(v.len);
            }
        }
        0
    }

    /// The first code card whose text area intersects the dragged rect —
    /// the card a lasso accept edits.
    pub fn view_overlapping(&self, x0: f64, y0: f64, x1: f64, y1: f64) -> Option<&CardView> {
        self.views.iter().find(|v| {
            let bottom = v.layout.y + line_count(&v.text) as f64 * v.layout.line_px() + 8.0;
            x1 >= v.layout.x
                && x0 <= v.layout.x + v.layout.max_w
                && y1 >= v.layout.y
                && y0 <= bottom
        })
    }

    /// Is `(x, y)` in any card's gutter (its line-number strip)?
    pub fn in_gutter(&self, x: f64, y: f64) -> bool {
        self.views.iter().any(|v| {
            v.layout.in_gutter(x)
                && y >= v.layout.y
                && y <= v.layout.y + line_count(&v.text) as f64 * v.layout.line_px() + 8.0
        })
    }

    /// The view holding `cursor`, and its card-local offset.
    pub fn local(&self, cursor: usize) -> Option<(usize, usize)> {
        for (i, v) in self.views.iter().enumerate() {
            if cursor >= v.start && cursor <= v.start + v.len {
                return Some((i, cursor - v.start));
            }
        }
        None
    }

    /// Global char offset where OCR text should splice: the end of the
    /// source line the anchor sits beside, inside whichever card the
    /// anchor's `y` lands in (nearest card vertically when it's between
    /// cards; document ends when beyond them all).
    pub fn anchor_insert(&self, y: f64) -> usize {
        let Some(v) = self.views.iter().min_by(|a, b| {
            let da =
                (y - (a.layout.y + line_count(&a.text) as f64 * a.layout.line_px() / 2.0)).abs();
            let db =
                (y - (b.layout.y + line_count(&b.text) as f64 * b.layout.line_px() / 2.0)).abs();
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        }) else {
            return 0;
        };
        v.start + v.layout.anchor_insert(&v.text, y)
    }

    /// The fn-extent band for a global line range: which card holds it,
    /// and the band text positioned at that card's gutter edge.
    pub fn band(&self, start_line: usize, n_lines: usize) -> Option<(f64, f64, String)> {
        let v = self.views.iter().find(|v| {
            start_line >= v.first_line && start_line < v.first_line + line_count(&v.text)
        })?;
        let local_start = start_line - v.first_line + 1;
        Some((
            v.layout.band_x(),
            v.layout.y,
            SourceLayout::band_text(local_start, n_lines),
        ))
    }
}

#[allow(dead_code)]
pub fn char_index(s: &str, nth: usize) -> usize {
    s.char_indices().nth(nth).map(|(i, _)| i).unwrap_or(s.len())
}

pub fn clamp_cursor(s: &str, cursor: usize) -> usize {
    cursor.min(s.chars().count())
}

/// Char offset of the start of 1-based line `n`.
pub fn cursor_at_line(s: &str, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let starts = line_starts(s);
    starts
        .get(n - 1)
        .copied()
        .unwrap_or_else(|| s.chars().count())
}

/// 1-based line number containing `cursor`.
pub fn line_number(s: &str, cursor: usize) -> usize {
    s.chars().take(cursor).filter(|&c| c == '\n').count() + 1
}

pub fn line_count(s: &str) -> usize {
    if s.is_empty() {
        1
    } else {
        s.chars().filter(|&c| c == '\n').count() + 1
    }
}

pub fn clamp_line(s: &str, n: usize) -> usize {
    n.clamp(1, line_count(s))
}

/// 1-based line and column of `cursor`.
pub fn loc(s: &str, cursor: usize) -> (usize, usize) {
    let line = line_number(s, cursor);
    let col = cursor.saturating_sub(line_home(s, cursor)) + 1;
    (line, col)
}

pub fn loc_label(s: &str, cursor: usize) -> String {
    let (line, col) = loc(s, cursor);
    format!("L{line}:{col}")
}

/// Jump from `(` / `[` / `{` to the matching closer, or the other way.
pub fn matching_brace(s: &str, cursor: usize) -> Option<usize> {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return None;
    }
    let at = if cursor < chars.len() && brace_pair(chars[cursor]).is_some() {
        cursor
    } else if cursor > 0 && brace_pair(chars[cursor - 1]).is_some() {
        cursor - 1
    } else {
        return None;
    };
    let (open, close, dir) = brace_pair(chars[at])?;
    let mut depth = 0i32;
    if dir > 0 {
        let mut i = at;
        while i < chars.len() {
            if i > at {
                if let Some(n) = skip_ignored(&chars, i) {
                    i = n;
                    continue;
                }
            }
            let c = chars[i];
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            i += 1;
        }
    } else {
        let mut i = at as i32;
        while i >= 0 {
            let idx = i as usize;
            if idx < at {
                if let Some(n) = skip_ignored_back(&chars, idx) {
                    i = n as i32 - 1;
                    continue;
                }
            }
            let c = chars[idx];
            if c == close {
                depth += 1;
            } else if c == open {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            i -= 1;
        }
    }
    None
}

fn skip_ignored(chars: &[char], i: usize) -> Option<usize> {
    skip_quote(chars, i)
        .or_else(|| skip_line_comment(chars, i))
        .or_else(|| skip_block_comment(chars, i))
}

fn skip_ignored_back(chars: &[char], i: usize) -> Option<usize> {
    skip_quote_back(chars, i)
        .or_else(|| skip_line_comment_back(chars, i))
        .or_else(|| skip_block_comment_back(chars, i))
}

fn skip_line_comment(chars: &[char], i: usize) -> Option<usize> {
    if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '/' {
        let mut j = i + 2;
        while j < chars.len() && chars[j] != '\n' {
            j += 1;
        }
        Some(j)
    } else {
        None
    }
}

fn skip_line_comment_back(chars: &[char], i: usize) -> Option<usize> {
    if chars.get(i) != Some(&'/') || i == 0 || chars[i - 1] != '/' {
        return None;
    }
    let mut j = i - 1;
    while j > 0 && chars[j] != '\n' {
        j -= 1;
    }
    Some(if chars[j] == '\n' { j + 1 } else { 0 })
}

fn skip_block_comment(chars: &[char], i: usize) -> Option<usize> {
    if i + 1 < chars.len() && chars[i] == '/' && chars[i + 1] == '*' {
        let mut j = i + 2;
        while j + 1 < chars.len() {
            if chars[j] == '*' && chars[j + 1] == '/' {
                return Some(j + 2);
            }
            j += 1;
        }
        Some(chars.len())
    } else {
        None
    }
}

fn skip_block_comment_back(chars: &[char], i: usize) -> Option<usize> {
    if chars.get(i) != Some(&'/') || i == 0 || chars[i - 1] != '*' {
        return None;
    }
    let mut j = i.saturating_sub(1);
    while j > 0 {
        if chars[j] == '*' && chars[j - 1] == '/' {
            return Some(j - 1);
        }
        j -= 1;
    }
    Some(0)
}

fn skip_quote(chars: &[char], i: usize) -> Option<usize> {
    let q = *chars.get(i)?;
    if q != '"' && q != '\'' {
        return None;
    }
    let mut j = i + 1;
    while j < chars.len() {
        if chars[j] == '\\' {
            j += 2;
            continue;
        }
        if chars[j] == q {
            return Some(j + 1);
        }
        j += 1;
    }
    Some(chars.len())
}

fn skip_quote_back(chars: &[char], i: usize) -> Option<usize> {
    let q = *chars.get(i)?;
    if q != '"' && q != '\'' {
        return None;
    }
    // Walk back to the opening quote of this string.
    let mut j = i;
    while j > 0 {
        j -= 1;
        if chars[j] == q && (j == 0 || chars[j - 1] != '\\') {
            return Some(j);
        }
    }
    None
}

fn brace_pair(c: char) -> Option<(char, char, i32)> {
    match c {
        '(' => Some(('(', ')', 1)),
        ')' => Some(('(', ')', -1)),
        '[' => Some(('[', ']', 1)),
        ']' => Some(('[', ']', -1)),
        '{' => Some(('{', '}', 1)),
        '}' => Some(('{', '}', -1)),
        _ => None,
    }
}

/// Next occurrence of `query` at or after char offset `from`, wrapping.
pub fn next_match(s: &str, query: &str, from: usize) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    let chars: Vec<char> = s.chars().collect();
    let q: Vec<char> = query.chars().collect();
    if q.len() > chars.len() {
        return None;
    }
    let from = from.min(chars.len());
    find_from(&chars, &q, from).or_else(|| find_from(&chars, &q, 0).filter(|&i| i < from))
}

/// Last match that starts strictly before `before`, wrapping to the end.
pub fn prev_match(s: &str, query: &str, before: usize) -> Option<usize> {
    if query.is_empty() {
        return None;
    }
    let chars: Vec<char> = s.chars().collect();
    let q: Vec<char> = query.chars().collect();
    if q.len() > chars.len() {
        return None;
    }
    let before = before.min(chars.len());
    find_prev(&chars, &q, before).or_else(|| find_prev(&chars, &q, chars.len()))
}

fn find_prev(chars: &[char], q: &[char], before: usize) -> Option<usize> {
    if q.is_empty() || q.len() > chars.len() || before == 0 {
        return None;
    }
    let max_start = before
        .saturating_sub(1)
        .min(chars.len().saturating_sub(q.len()));
    (0..=max_start).rev().find(|&i| &chars[i..i + q.len()] == q)
}

fn find_from(chars: &[char], q: &[char], start: usize) -> Option<usize> {
    if start > chars.len() || q.len() > chars.len() {
        return None;
    }
    chars[start..]
        .windows(q.len())
        .position(|w| w == q)
        .map(|p| start + p)
}

/// 1-based index of the match at `at`, plus how many exist.
pub fn match_nth(s: &str, query: &str, at: usize) -> Option<(usize, usize)> {
    let starts = match_starts(s, query);
    let total = starts.len();
    let n = starts.iter().position(|&i| i == at)? + 1;
    Some((n, total))
}

/// How many times `query` occurs in `s`.
pub fn match_count(s: &str, query: &str) -> usize {
    match_starts(s, query).len()
}

pub fn match_at(s: &str, query: &str, at: usize) -> bool {
    match_starts(s, query).iter().any(|&i| i == at)
}

fn match_starts(s: &str, query: &str) -> Vec<usize> {
    if query.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = s.chars().collect();
    let q: Vec<char> = query.chars().collect();
    if q.len() > chars.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = find_from(&chars, &q, from) {
        out.push(i);
        from = i + 1;
        if from > chars.len() {
            break;
        }
    }
    out
}

/// Start of the line containing `cursor` (char offset).
pub fn line_home(s: &str, cursor: usize) -> usize {
    let mut start = 0;
    for (i, ch) in s.chars().enumerate() {
        if i >= cursor {
            break;
        }
        if ch == '\n' {
            start = i + 1;
        }
    }
    start
}

/// End of the line containing `cursor` (char offset, before the newline).
pub fn line_end(s: &str, cursor: usize) -> usize {
    let mut i = 0;
    for ch in s.chars() {
        if i >= cursor && ch == '\n' {
            return i;
        }
        i += 1;
    }
    i
}

#[allow(dead_code)]
pub fn line_text(s: &str, cursor: usize) -> String {
    chars_between(s, line_home(s, cursor), line_end(s, cursor))
}

#[allow(dead_code)]
pub fn line_is_blank(s: &str, cursor: usize) -> bool {
    line_text(s, cursor).trim().is_empty()
}

/// Move to the previous word boundary (start of the word the cursor is in / after).
pub fn word_left(s: &str, cursor: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() || cursor == 0 {
        return 0;
    }
    let mut i = cursor.min(chars.len()) - 1;
    while i > 0 && chars[i].is_whitespace() {
        i -= 1;
    }
    while i > 0 && !chars[i - 1].is_whitespace() {
        i -= 1;
    }
    i
}

/// Move to the next word boundary (start of the following word).
pub fn word_right(s: &str, cursor: usize) -> usize {
    let chars: Vec<char> = s.chars().collect();
    let mut i = cursor.min(chars.len());
    while i < chars.len() && !chars[i].is_whitespace() {
        i += 1;
    }
    while i < chars.len() && chars[i].is_whitespace() {
        i += 1;
    }
    i
}

/// Identifier under `cursor` (char offset), or empty.
pub fn word_at(s: &str, cursor: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.is_empty() {
        return String::new();
    }
    let mut i = cursor.min(chars.len());
    if i == chars.len() || !is_ident(chars[i]) {
        if i == 0 {
            return String::new();
        }
        i -= 1;
        if !is_ident(chars[i]) {
            return String::new();
        }
    }
    let mut start = i;
    while start > 0 && is_ident(chars[start - 1]) {
        start -= 1;
    }
    let mut end = i + 1;
    while end < chars.len() && is_ident(chars[end]) {
        end += 1;
    }
    chars[start..end].iter().collect()
}

/// Indent (`add`) or outdent the lines covering `lo..hi` (char offsets).
/// Returns (home, delete, insert).
pub fn indent_block(s: &str, lo: usize, hi: usize, add: bool) -> (usize, usize, String) {
    let (home, end) = block_span(s, lo, hi);
    let block = chars_between(s, home, end);
    let new_block: String = block
        .split('\n')
        .map(|line| {
            if add {
                format!("    {line}")
            } else if let Some(rest) = line.strip_prefix("    ") {
                rest.to_string()
            } else if let Some(rest) = line.strip_prefix('\t') {
                rest.to_string()
            } else if let Some(rest) = line.strip_prefix(' ') {
                rest.to_string()
            } else {
                line.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    (home, end - home, new_block)
}

fn block_span(s: &str, lo: usize, hi: usize) -> (usize, usize) {
    let home = line_home(s, lo);
    let end = if hi > lo {
        line_end(s, hi.saturating_sub(1))
    } else {
        line_end(s, lo)
    };
    (home, end)
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Inclusive-exclusive range if `anchor` and `cursor` differ.
pub fn selection_range(anchor: usize, cursor: usize) -> Option<(usize, usize)> {
    if anchor == cursor {
        None
    } else {
        Some((anchor.min(cursor), anchor.max(cursor)))
    }
}

pub fn selected(s: &str, anchor: Option<usize>, cursor: usize) -> Option<String> {
    let (lo, hi) = selection_range(anchor?, cursor)?;
    Some(chars_between(s, lo, hi))
}

pub fn selection_len(anchor: Option<usize>, cursor: usize) -> usize {
    match anchor.and_then(|a| selection_range(a, cursor)) {
        Some((lo, hi)) => hi - lo,
        None => 0,
    }
}

/// Paint-only caret `|` and selection `« »`. Does not change the doc.
#[allow(dead_code)]
pub fn decorate(s: &str, cursor: usize, anchor: Option<usize>) -> String {
    decorate_find(s, cursor, anchor, None)
}

/// Like [`decorate`], wrapping the current find hit in `‹ ›`.
pub fn decorate_find(s: &str, cursor: usize, anchor: Option<usize>, query: Option<&str>) -> String {
    let mut chars: Vec<char> = s.chars().collect();
    let cursor = cursor.min(chars.len());
    if let Some(a) = anchor.and_then(|a| selection_range(a.min(chars.len()), cursor)) {
        let (lo, hi) = a;
        chars.insert(hi, '»');
        chars.insert(lo, '«');
        let painted = if cursor >= hi {
            cursor + 2
        } else if cursor > lo {
            cursor + 1
        } else {
            cursor
        };
        chars.insert(painted.min(chars.len()), '|');
    } else if let Some(qlen) = find_hit_len(&chars, cursor, query) {
        chars.insert(cursor + qlen, '›');
        chars.insert(cursor, '‹');
        chars.insert(cursor + 1, '|');
    } else {
        chars.insert(cursor, '|');
    }
    chars.into_iter().collect()
}

fn find_hit_len(chars: &[char], cursor: usize, query: Option<&str>) -> Option<usize> {
    let q = query.filter(|q| !q.is_empty())?;
    let q: Vec<char> = q.chars().collect();
    let end = cursor.checked_add(q.len())?;
    if end <= chars.len() && chars[cursor..end] == q[..] {
        Some(q.len())
    } else {
        None
    }
}

pub fn ensure_newline(s: &str) -> String {
    if s.ends_with('\n') {
        s.to_string()
    } else {
        format!("{s}\n")
    }
}

pub fn chars_between(s: &str, lo: usize, hi: usize) -> String {
    s.chars().skip(lo).take(hi.saturating_sub(lo)).collect()
}

#[allow(dead_code)]
pub fn char_of_byte(s: &str, byte: usize) -> usize {
    s.get(..byte.min(s.len()))
        .map(|t| t.chars().count())
        .unwrap_or_else(|| s.chars().count())
}

pub fn byte_of_char(s: &str, chars: usize) -> usize {
    s.char_indices()
        .nth(chars)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

pub fn line_indent(s: &str, cursor: usize) -> String {
    let home = line_home(s, cursor);
    s.chars()
        .skip(home)
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

/// Toggle `// ` on the lines covering `lo..hi` (char offsets).
/// If every non-empty line is already a comment, strip; otherwise add.
pub fn toggle_block_comment(s: &str, lo: usize, hi: usize) -> (usize, usize, String) {
    let (home, end) = block_span(s, lo, hi);
    let block = chars_between(s, home, end);
    let uncomment = block
        .split('\n')
        .filter(|line| !line.trim().is_empty())
        .all(|line| line.trim_start().starts_with("//"));
    let new_block: String = block
        .split('\n')
        .map(|line| toggle_comment_line(line, uncomment))
        .collect::<Vec<_>>()
        .join("\n");
    (home, end - home, new_block)
}

fn toggle_comment_line(line: &str, uncomment: bool) -> String {
    let indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return line.to_string();
    }
    if uncomment {
        if let Some(rest) = trimmed.strip_prefix("// ") {
            format!("{indent}{rest}")
        } else if let Some(rest) = trimmed.strip_prefix("//") {
            format!("{indent}{rest}")
        } else {
            line.to_string()
        }
    } else {
        format!("{indent}// {trimmed}")
    }
}

/// Toggle a `// ` prefix on the current line. Returns (home, delete, insert).
#[allow(dead_code)]
pub fn toggle_line_comment(s: &str, cursor: usize) -> (usize, usize, String) {
    toggle_block_comment(s, cursor, cursor)
}
pub fn move_vertical(s: &str, cursor: usize, delta: isize) -> usize {
    if delta == 0 {
        return clamp_cursor(s, cursor);
    }
    let home = line_home(s, cursor);
    let col = cursor.saturating_sub(home);
    let lines = line_starts(s);
    let current = match lines.iter().rposition(|&start| start <= cursor) {
        Some(i) => i,
        None => return 0,
    };
    let target = if delta < 0 {
        current.saturating_sub((-delta) as usize)
    } else {
        (current + delta as usize).min(lines.len().saturating_sub(1))
    };
    let start = lines[target];
    let end = if target + 1 < lines.len() {
        lines[target + 1].saturating_sub(1)
    } else {
        s.chars().count()
    };
    (start + col).min(end)
}

fn line_starts(s: &str) -> Vec<usize> {
    let mut out = vec![0];
    for (i, ch) in s.chars().enumerate() {
        if ch == '\n' {
            out.push(i + 1);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "ab\ncd\ne";

    fn code_card(id: &str, x: f64, y: f64, text: &str) -> literate_page::Card {
        literate_page::Card {
            id: id.into(),
            x,
            y,
            w: SourceLayout::PAGE.max_w,
            h: 0.0,
            kind: literate_page::CELL_KIND_CODE.into(),
            text: text.into(),
            rot: 0.0,
            m: None,
            crop: None,
            hidden: false,
            opacity: 1.0,
            internal: false,
            script: String::new(),
            props: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn cards_map_global_offsets() {
        // Two stacked code cards plus a prose card that must not join the
        // concat or eat offsets.
        let cards = vec![
            code_card("a", 48.0, 72.0, "ab\ncd"),
            literate_page::Card {
                kind: literate_page::CELL_KIND_PROSE.into(),
                ..code_card("p", 48.0, 500.0, "*note*")
            },
            code_card("b", 48.0, 600.0, "xy"),
        ];
        let layout = CardsLayout::of(&cards, 1.0);
        assert_eq!(layout.views.len(), 2);
        // Card b starts after a's 5 chars + the virtual "\n\n".
        assert_eq!(layout.views[1].start, 7);
        assert_eq!(layout.views[1].first_line, 4); // 2 lines + blank + 1
                                                   // Global → local.
        assert_eq!(layout.local(0), Some((0, 0)));
        assert_eq!(layout.local(5), Some((0, 5)));
        assert_eq!(layout.local(7), Some((1, 0)));
        assert_eq!(layout.local(9), Some((1, 2)));
        assert_eq!(layout.local(6), None); // the virtual separator
                                           // Click in card b's second column maps to its global start + 1.
        let v = &layout.views[1];
        let click_x = v.layout.x + v.layout.gutter() + v.layout.char_w * 1.2;
        let click_y = v.layout.y + 2.0;
        assert_eq!(layout.cursor_at(click_x, click_y), 8);
        assert!(layout.hit(click_x, click_y));
        // A click between the cards hits nothing and returns 0.
        assert!(!layout.hit(click_x, 350.0));
        // The function band lands on the card holding the line range:
        // global line 4 is card b's first line.
        let (bx, by, text) = layout.band(4, 1).unwrap();
        assert_eq!(bx, 48.0 - SourceLayout::BAND_PAD);
        assert_eq!(by, 600.0);
        assert_eq!(text, "▌");
    }

    #[test]
    fn cards_anchor_insert_nearest() {
        let cards = vec![
            code_card("a", 48.0, 72.0, "ab\ncd"),
            code_card("b", 48.0, 600.0, "xy\nz"),
        ];
        let layout = CardsLayout::of(&cards, 1.0);
        // Anchor beside card a's second line → end of "cd" (offset 5).
        assert_eq!(
            layout.anchor_insert(72.0 + SourceLayout::PAGE.line_px() + 2.0),
            5
        );
        // Anchor beside card b's first line → end of "xy" = 7 + 2.
        assert_eq!(layout.anchor_insert(600.0 + 2.0), 9);
        // Beyond everything clamps to the last card's end.
        assert_eq!(layout.anchor_insert(9999.0), 7 + 4);
        // Lasso overlap picks the intersecting card.
        assert_eq!(
            layout
                .view_overlapping(0.0, 590.0, 200.0, 640.0)
                .map(|v| v.id.as_str()),
            Some("b")
        );
        assert!(layout.view_overlapping(0.0, 300.0, 100.0, 320.0).is_none());
    }

    #[test]
    fn home_and_end() {
        assert_eq!(line_home(SRC, 0), 0);
        assert_eq!(line_home(SRC, 4), 3);
        assert_eq!(line_end(SRC, 0), 2);
        assert_eq!(line_end(SRC, 4), 5);
        assert_eq!(line_end(SRC, 6), 7);
        assert_eq!(line_text(SRC, 0), "ab");
        assert_eq!(line_text(SRC, 4), "cd");
        assert_eq!(line_text(SRC, 6), "e");
        assert!(!line_is_blank(SRC, 0));
        assert!(line_is_blank("a\n\nb", 2));
    }

    #[test]
    fn vertical_keeps_column() {
        // cursor on 'b' (col 1) → down to 'd'
        assert_eq!(move_vertical(SRC, 1, 1), 4);
        // 'd' → up to 'b'
        assert_eq!(move_vertical(SRC, 4, -1), 1);
        // last line is shorter: col 1 from 'd' goes to the end of "e"
        assert_eq!(move_vertical(SRC, 4, 1), 7);
    }

    #[test]
    fn line_numbers_are_stable() {
        let numbered = with_line_numbers("a\nb\n");
        assert!(numbered.contains("  1 · a"), "{numbered}");
        assert!(numbered.contains("  2 · b"), "{numbered}");
        let marked = numbered_source_from("a\nb\n", 1, Some((2, 2)), None);
        assert!(marked.contains("  2 ▎ b"), "{marked}");
        assert!(marked.contains("  1 · a"), "{marked}");
        assert_eq!(gutter_bar(2, Some((2, 2))), "▎");
        assert_eq!(gutter_bar(1, Some((2, 2))), "·");
        assert_eq!(
            SourceLayout::PAGE.gutter(),
            SourceLayout::GUTTER_COLS * SourceLayout::PAGE.char_w
        );
    }

    #[test]
    fn cursor_at_line_is_1_based() {
        assert_eq!(cursor_at_line(SRC, 1), 0);
        assert_eq!(cursor_at_line(SRC, 2), 3);
        assert_eq!(cursor_at_line(SRC, 3), 6);
        assert_eq!(cursor_at_line(SRC, 99), 7);
        assert_eq!(line_number(SRC, 0), 1);
        assert_eq!(line_number(SRC, 4), 2);
        assert_eq!(line_number(SRC, 6), 3);
        assert_eq!(line_count(SRC), 3);
        assert_eq!(clamp_line(SRC, 0), 1);
        assert_eq!(clamp_line(SRC, 99), 3);
        assert_eq!(loc(SRC, 0), (1, 1));
        assert_eq!(loc(SRC, 4), (2, 2));
        assert_eq!(loc_label(SRC, 4), "L2:2");
        assert_eq!(matching_brace("fn x() { a }", 4), Some(5));
        assert_eq!(matching_brace("fn x() { a }", 7), Some(11));
        assert_eq!(matching_brace("fn x() { a }", 11), Some(7));
        assert_eq!(matching_brace("fn x() { a }", 12), Some(7));
        assert_eq!(matching_brace("a(b(c))", 1), Some(6));
        assert_eq!(matching_brace(r#"fn x(")") { }"#, 10), Some(12));
        assert_eq!(matching_brace("fn x() { // )\n}", 7), Some(14));
        assert_eq!(matching_brace("fn x() { /* } */ }", 7), Some(17));
        assert_eq!(matching_brace("abc", 1), None);
    }

    #[test]
    fn click_in_gutter_lands_on_line_home() {
        let layout = SourceLayout::PAGE;
        // First line, in the number gutter.
        let c = layout.cursor_at(SRC, layout.x + 4.0, layout.y + 2.0);
        assert_eq!(c, 0);
        // Second line, a couple of characters in.
        let y2 = layout.y + layout.line_px() + 2.0;
        let x = layout.x + layout.gutter() + layout.char_w * 1.2;
        assert_eq!(layout.line_at(y2), 2);
        assert_eq!(layout.col_at(x), 1);
        assert_eq!(layout.cursor_at(SRC, x, y2), 4);
        assert!(layout.hit(SRC, x, y2));
        assert!(layout.in_gutter(layout.x + 4.0));
        assert!(layout.in_gutter(layout.band_x()));
        assert!(layout.in_gutter(layout.x - 8.0));
        assert!(!layout.in_gutter(layout.x + layout.gutter() + 1.0));
        assert_eq!(SourceLayout::band_text(2, 3), "\n▌\n▌\n▌");
        assert_eq!(SourceLayout::band_text(1, 1), "▌");
        assert!(!layout.hit(SRC, layout.x + layout.max_w + 20.0, y2));
        let bigger = layout.scaled(1.5);
        assert!((bigger.size - layout.size * 1.5).abs() < 0.01);
        assert!((bigger.char_w - layout.char_w * 1.5).abs() < 0.01);
    }

    #[test]
    fn anchor_insert_lands_beside_the_ink() {
        let layout = SourceLayout::PAGE;
        // Ink beside line 2 -> splice at the end of line 2.
        let y2 = layout.y + layout.line_px() + 2.0;
        assert_eq!(layout.anchor_insert(SRC, y2), 5);
        // Ink below the source clamps to the document end (append).
        let far = layout.y + 99.0 * layout.line_px();
        assert_eq!(layout.anchor_insert(SRC, far), SRC.len());
        // Ink above the source clamps to the end of line 1.
        assert_eq!(layout.anchor_insert(SRC, 0.0), 2);
        // Empty source -> 0.
        assert_eq!(layout.anchor_insert("", 500.0), 0);
    }

    #[test]
    fn results_hit_index_is_row_major() {
        let r = ResultsLayout::PAGE;
        assert_eq!(r.hit_index(r.x + 1.0, r.y + 1.0, 2), Some(0));
        assert_eq!(r.hit_index(r.x + 1.0, r.y + r.line_h + 1.0, 2), Some(1));
        assert_eq!(r.index_at(r.y + r.line_h + 1.0), Some(1));
        assert_eq!(r.hit_index(r.x - 10.0, r.y + 1.0, 2), None);
        assert_eq!(r.hit_index(r.x + 1.0, r.y + 1.0, 0), None);
        let i = ResultsLayout::INSPECT;
        assert_eq!(i.hit_index(i.x + 1.0, i.y + 1.0, 3), Some(0));
        assert_ne!(i.y, r.y);
        assert_eq!(ResultsLayout::for_inspect(false).y, r.y);
        assert_eq!(ResultsLayout::for_inspect(true).y, i.y);
    }

    #[test]
    fn next_match_wraps() {
        let s = "ab x ab";
        assert_eq!(next_match(s, "ab", 0), Some(0));
        assert_eq!(next_match(s, "ab", 1), Some(5));
        assert_eq!(next_match(s, "ab", 6), Some(0));
        assert_eq!(next_match(s, "nope", 0), None);
        assert_eq!(prev_match(s, "ab", 5), Some(0));
        assert_eq!(prev_match(s, "ab", 0), Some(5));
        assert_eq!(prev_match(s, "ab", 6), Some(5));
        assert_eq!(prev_match(s, "nope", 7), None);
        assert_eq!(match_nth(s, "ab", 0), Some((1, 2)));
        assert_eq!(match_nth(s, "ab", 5), Some((2, 2)));
        assert_eq!(match_nth(s, "ab", 2), None);
        assert_eq!(match_count(s, "ab"), 2);
        assert_eq!(match_count(s, "nope"), 0);
        assert_eq!(match_count(s, ""), 0);
        assert!(match_at(s, "ab", 0));
        assert!(!match_at(s, "ab", 1));
    }

    #[test]
    fn char_index_past_end_is_len() {
        assert_eq!(char_index("hi", 99), 2);
        assert_eq!(char_index("hi", 1), 1);
        assert_eq!(char_of_byte("abé", 0), 0);
        assert_eq!(char_of_byte("abé", 2), 2);
        assert_eq!(char_of_byte("abé", 4), 3);
        assert_eq!(byte_of_char("abé", 0), 0);
        assert_eq!(byte_of_char("abé", 2), 2);
        assert_eq!(byte_of_char("abé", 3), 4);
    }

    #[test]
    fn word_jumps() {
        let s = "fn square(n: int)";
        assert_eq!(word_right(s, 0), 3); // after "fn "
        assert_eq!(word_left(s, 10), 3);
        assert_eq!(word_right(s, 16), 17);
        assert_eq!(word_left(s, 0), 0);
    }

    #[test]
    fn word_at_reads_the_identifier() {
        let s = "fn square(n: int)";
        assert_eq!(word_at(s, 4), "square");
        assert_eq!(word_at(s, 9), "square");
        assert_eq!(word_at(s, 0), "fn");
        assert_eq!(word_at(s, 10), "n");
        assert_eq!(word_at(s, 12), "");
    }

    #[test]
    fn indent_block_adds_and_strips_spaces() {
        let s = "ab\ncd\ne";
        let (home, del, ins) = indent_block(s, 0, 5, true);
        assert_eq!(home, 0);
        assert_eq!(del, 5);
        assert_eq!(ins, "    ab\n    cd");
        let (home, _, ins) = indent_block("    ab\n    cd", 0, 13, false);
        assert_eq!(home, 0);
        assert_eq!(ins, "ab\ncd");
    }

    #[test]
    fn decorate_marks_caret_and_selection() {
        assert_eq!(decorate("abcde", 2, None), "ab|cde");
        assert_eq!(decorate("abcde", 5, Some(2)), "ab«cde»|");
        assert_eq!(decorate("abcde", 2, Some(5)), "ab|«cde»");
        assert_eq!(decorate("abcde", 2, Some(2)), "ab|cde");
        assert_eq!(decorate_find("abab", 0, None, Some("ab")), "‹|ab›ab");
        assert_eq!(decorate_find("abab", 2, None, Some("ab")), "ab‹|ab›");
        assert_eq!(decorate_find("abab", 1, None, Some("ab")), "a|bab");
        assert_eq!(selected("abcde", Some(2), 5).as_deref(), Some("cde"));
        assert_eq!(selection_len(Some(2), 5), 3);
        assert_eq!(selected("abcde", None, 2), None);
        assert_eq!(selection_len(None, 2), 0);
        assert_eq!(selected("abcde", Some(2), 2), None);
        assert_eq!(selection_len(Some(2), 2), 0);
    }

    #[test]
    fn indent_follows_spaces() {
        assert_eq!(line_indent("    fn x", 4), "    ");
        assert_eq!(line_indent("fn x", 0), "");
        assert_eq!(ensure_newline("fn x"), "fn x\n");
        assert_eq!(ensure_newline("fn x\n"), "fn x\n");
    }

    #[test]
    fn toggle_comment_adds_and_removes() {
        let (home, del, ins) = toggle_line_comment("fn x() {}", 0);
        assert_eq!(home, 0);
        assert_eq!(del, 9);
        assert_eq!(ins, "// fn x() {}");
        let src = "// fn x() {}";
        let (_, _, ins) = toggle_line_comment(src, 0);
        assert_eq!(ins, "fn x() {}");
        let s = "fn a()\nfn b()";
        let (_, _, ins) = toggle_block_comment(s, 0, s.chars().count());
        assert_eq!(ins, "// fn a()\n// fn b()");
        let (_, _, ins) = toggle_block_comment(&ins, 0, ins.chars().count());
        assert_eq!(ins, "fn a()\nfn b()");
    }
}
