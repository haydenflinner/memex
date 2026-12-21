//! Direct in-process Alacritty terminal grid pane.
//!
//! Reads the live `literate_tty::Session` grid via non-blocking `try_lock`
//! (`snapshot_try`) rather than loopback JSON so a PTY burst never stalls an
//! 8.3 ms UI frame.

/// One packed cell ready for atlas glyph / quad emission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneCell {
    pub ch: char,
    pub fg_rgb: (u8, u8, u8),
    pub bg_rgb: (u8, u8, u8),
    pub bold: bool,
    pub inverse: bool,
}

impl Default for PaneCell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg_rgb: (0xe8, 0xe8, 0xec),
            bg_rgb: (0x12, 0x12, 0x14),
            bold: false,
            inverse: false,
        }
    }
}

/// Non-blocking terminal viewport state with dirty-row tracking.
pub struct TtyPane {
    pub cols: usize,
    pub rows: usize,
    pub cursor_x: usize,
    pub cursor_y: usize,
    pub cursor_visible: bool,
    pub last_seq: u64,
    pub cells: Vec<PaneCell>,
    dirty_rows: Vec<bool>,
    pub skipped_locks: u64,
    pub frames_applied: u64,
}

impl TtyPane {
    pub fn new(cols: usize, rows: usize) -> Self {
        let c = cols.max(1);
        let r = rows.max(1);
        Self {
            cols: c,
            rows: r,
            cursor_x: 0,
            cursor_y: 0,
            cursor_visible: true,
            last_seq: 0,
            cells: vec![PaneCell::default(); c * r],
            dirty_rows: vec![true; r],
            skipped_locks: 0,
            frames_applied: 0,
        }
    }

    pub fn dirty_row_count(&self) -> usize {
        self.dirty_rows.iter().filter(|d| **d).count()
    }

    pub fn clear_dirty(&mut self) {
        for d in &mut self.dirty_rows {
            *d = false;
        }
    }

    /// Whether a live PTY session or cell feed has written at least one frame.
    pub fn has_live_output(&self) -> bool {
        self.frames_applied > 0 || self.last_seq > 0
    }

    /// Snapshot the visible cell grid as trimmed rows for native rendering.
    pub fn render_lines(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.rows);
        for row in 0..self.rows {
            let base = row * self.cols;
            let mut line = String::with_capacity(self.cols);
            for col in 0..self.cols {
                line.push(self.cells[base + col].ch);
            }
            out.push(line.trim_end().to_owned());
        }
        out
    }

    /// Write one raw line of text at the bottom (scrolls up by 1 row).
    /// Used by headless tests and the PTY flood benchmark.
    pub fn push_line(&mut self, line: &str) {
        if self.rows > 1 {
            let row_w = self.cols;
            self.cells.copy_within(row_w.., 0);
            for d in &mut self.dirty_rows {
                *d = true;
            }
        }
        let base = (self.rows - 1) * self.cols;
        for col in 0..self.cols {
            self.cells[base + col] = PaneCell::default();
        }
        for (col, ch) in line.chars().take(self.cols).enumerate() {
            self.cells[base + col].ch = ch;
        }
        self.cursor_x = line.chars().count().min(self.cols.saturating_sub(1));
        self.cursor_y = self.rows - 1;
        self.dirty_rows[self.rows - 1] = true;
        self.last_seq += 1;
    }

    /// Poll a live `literate_tty::Session` using non-blocking `try_lock`.
    // r[impl native.gpui.in-process-tty]
    #[cfg(feature = "tty")]
    pub fn poll_session(&mut self, session: &literate_tty::Session) -> bool {
        if session.current_seq() == self.last_seq {
            return false;
        }
        let Some(snap) = session.snapshot_try() else {
            self.skipped_locks += 1;
            return false;
        };
        if snap.cols != self.cols || snap.rows != self.rows {
            self.cols = snap.cols.max(1);
            self.rows = snap.rows.max(1);
            self.cells
                .resize(self.cols * self.rows, PaneCell::default());
            self.dirty_rows.resize(self.rows, true);
        }
        for row in 0..self.rows {
            let mut row_changed = false;
            for col in 0..self.cols {
                let idx = row * self.cols + col;
                if let Some(src) = snap.cells.get(idx) {
                    let next = PaneCell {
                        ch: src.ch,
                        fg_rgb: src.fg_rgb,
                        bg_rgb: src.bg_rgb,
                        bold: src.bold,
                        inverse: src.inverse,
                    };
                    if self.cells[idx] != next {
                        self.cells[idx] = next;
                        row_changed = true;
                    }
                }
            }
            if row_changed {
                self.dirty_rows[row] = true;
            }
        }
        self.cursor_x = snap.cursor_x;
        self.cursor_y = snap.cursor_y;
        self.cursor_visible = snap.cursor_visible;
        self.last_seq = snap.seq;
        self.frames_applied += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify native.gpui.in-process-tty]
    #[test]
    fn tty_pane_tracks_dirty_rows_and_scrolls() {
        let mut pane = TtyPane::new(20, 4);
        pane.clear_dirty();
        assert_eq!(pane.dirty_row_count(), 0);
        pane.push_line("hello tty");
        assert_eq!(pane.dirty_row_count(), 4);
        assert_eq!(pane.cells[3 * 20].ch, 'h');
        assert_eq!(pane.cells[3 * 20 + 6].ch, 't');
        pane.clear_dirty();
        assert_eq!(pane.dirty_row_count(), 0);
    }
}
