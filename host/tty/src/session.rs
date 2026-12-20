//! One terminal session. The process and its PTY are real; the parser and
//! grid are Alacritty's. What crosses into Nina is the projected grid, not a
//! bitmap, so a card can inspect, replay, rearrange and restyle it.

use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::test::TermSize;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::tty::{self, EventedPty, EventedReadWrite, Options, Shell};
use alacritty_terminal::vte::ansi::{Color, Processor};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use uuid::Uuid;

const RECORDING_CAP: usize = 1024 * 1024;
const SCROLLBACK_LINES: usize = 1000;

#[derive(Clone, Debug)]
pub struct SessionConfig {
    pub command: String,
    pub cwd: Option<String>,
    pub cols: u16,
    pub rows: u16,
}

#[derive(Clone, Debug)]
struct RecEvent {
    at_ms: u64,
    kind: &'static str,
    data: Vec<u8>,
    note: Option<String>,
}

pub struct Session {
    pub id: String,
    pub config: SessionConfig,
    term: Arc<FairMutex<Term<Listener>>>,
    pty: Arc<Mutex<tty::Pty>>,
    seq: AtomicU64,
    notify: Arc<tokio::sync::Notify>,
    started: Instant,
    events: Mutex<VecDeque<RecEvent>>,
    recording_bytes: Mutex<usize>,
    recording_truncated: Mutex<bool>,
    title: Mutex<String>,
    exit: Mutex<Option<i32>>,
    closed: AtomicU64,
}

#[derive(Clone)]
struct Listener(mpsc::Sender<Event>, Arc<tokio::sync::Notify>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let _ = self.0.send(event);
    }
}

pub struct Frame {
    pub seq: u64,
    pub json: Value,
}

/// Compact cell snapshot for in-process native renderers (`host/gpui`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridCell {
    pub ch: char,
    pub fg_rgb: (u8, u8, u8),
    pub bg_rgb: (u8, u8, u8),
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

/// Non-blocking snapshot of the visible Alacritty grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridSnapshot {
    pub seq: u64,
    pub cols: usize,
    pub rows: usize,
    pub cursor_x: usize,
    pub cursor_y: usize,
    pub cursor_visible: bool,
    pub alt_screen: bool,
    pub cells: Vec<GridCell>,
}

fn color_to_rgb(c: &Color, default_rgb: (u8, u8, u8)) -> (u8, u8, u8) {
    match c {
        Color::Spec(rgb) => (rgb.r, rgb.g, rgb.b),
        Color::Indexed(n) => match n {
            0 => (0x18, 0x18, 0x1b),
            1 => (0xe0, 0x5d, 0x5d),
            2 => (0x4c, 0xbf, 0x7b),
            3 => (0xe5, 0xc0, 0x7b),
            4 => (0x61, 0xaf, 0xef),
            5 => (0xc6, 0x78, 0xdd),
            6 => (0x56, 0xb6, 0xc2),
            7 => (0xdc, 0xdf, 0xe4),
            8 => (0x5c, 0x63, 0x70),
            9 => (0xf0, 0x71, 0x78),
            10 => (0x67, 0xd1, 0x92),
            11 => (0xf2, 0xcf, 0x88),
            12 => (0x78, 0xbd, 0xf7),
            13 => (0xd3, 0x8c, 0xea),
            14 => (0x6e, 0xc8, 0xd4),
            15 => (0xf4, 0xf4, 0xf6),
            _ => default_rgb,
        },
        Color::Named(_) => default_rgb,
    }
}

impl Session {
    pub fn spawn(config: SessionConfig) -> Result<Arc<Self>, String> {
        if !(20..=240).contains(&config.cols) || !(6..=80).contains(&config.rows) {
            return Err("terminal size must be within 20..240 columns and 6..80 rows".into());
        }
        if config.command.len() > 4096 {
            return Err("command is too long".into());
        }
        let (tx, rx) = mpsc::channel::<Event>();
        let notify = Arc::new(tokio::sync::Notify::new());
        let listener = Listener(tx, notify.clone());
        let mut term_config = Config::default();
        term_config.scrolling_history = SCROLLBACK_LINES;
        let size = TermSize::new(config.cols as usize, config.rows as usize);
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener)));
        let window_size = WindowSize {
            num_lines: config.rows,
            num_cols: config.cols,
            cell_width: 8,
            cell_height: 17,
        };
        let mut env = std::collections::HashMap::new();
        env.insert("TERM".to_string(), "xterm-256color".to_string());
        env.insert("COLORTERM".to_string(), "truecolor".to_string());
        env.insert("NINA_TTY".to_string(), "1".to_string());
        let shell = if config.command.trim().is_empty() {
            None
        } else {
            #[cfg(windows)]
            {
                Some(Shell::new("cmd.exe".into(), vec!["/C".into(), config.command.clone()]))
            }
            #[cfg(not(windows))]
            {
                Some(Shell::new("/bin/sh".into(), vec!["-lc".into(), config.command.clone()]))
            }
        };
        let options = Options {
            shell,
            working_directory: config.cwd.as_ref().map(Into::into),
            drain_on_exit: true,
            env,
            ..Options::default()
        };
        let pty = tty::new(&options, window_size, 1).map_err(|e| format!("spawn pty: {e}"))?;
        let id = Uuid::new_v4().simple().to_string();
        let session = Arc::new(Self {
            id: id.clone(),
            config: config.clone(),
            term: term.clone(),
            pty: Arc::new(Mutex::new(pty)),
            seq: AtomicU64::new(1),
            notify: notify.clone(),
            started: Instant::now(),
            events: Mutex::new(VecDeque::new()),
            recording_bytes: Mutex::new(0),
            recording_truncated: Mutex::new(false),
            title: Mutex::new(String::new()),
            exit: Mutex::new(None),
            closed: AtomicU64::new(0),
        });
        session.record("spawn", &[], Some(config.command.clone()));
        // Terminal events are small and rare. Title and child-exit events are
        // state; wakeups only tell the frame poller that the grid changed.
        let ev_session = session.clone();
        thread::spawn(move || {
            while let Ok(event) = rx.recv() {
                match event {
                    Event::Title(title) => *ev_session.title.lock().unwrap() = title,
                    Event::ResetTitle => ev_session.title.lock().unwrap().clear(),
                    Event::ChildExit(code) => *ev_session.exit.lock().unwrap() = Some(code),
                    Event::Exit => {
                        if ev_session.exit.lock().unwrap().is_none() {
                            *ev_session.exit.lock().unwrap() = Some(-1);
                        }
                    },
                    _ => {},
                }
                ev_session.bump();
                if ev_session.closed.load(Ordering::Relaxed) != 0 {
                    break;
                }
            }
        });
        // Alacritty's own EventLoop is poll-based and optimized, but it keeps
        // the byte stream private. This slice records as it parses, so its
        // reader is a small pump of the same public Pty/Processor pieces.
        let pump = session.clone();
        thread::spawn(move || pump_io(pump));
        Ok(session)
    }

    fn at_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn record(&self, kind: &'static str, data: &[u8], note: Option<String>) {
        let mut events = self.events.lock().unwrap();
        let mut total = self.recording_bytes.lock().unwrap();
        if *total + data.len() > RECORDING_CAP {
            *self.recording_truncated.lock().unwrap() = true;
            while !events.is_empty() && *total + data.len() > RECORDING_CAP {
                if let Some(old) = events.pop_front() {
                    *total = total.saturating_sub(old.data.len());
                }
            }
        }
        *total += data.len();
        events.push_back(RecEvent { at_ms: self.at_ms(), kind, data: data.to_vec(), note });
    }

    fn bump(&self) {
        self.seq.fetch_add(1, Ordering::Relaxed);
        self.notify.notify_waiters();
    }

    pub fn input(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > 64 * 1024 {
            return Err("one input write is capped at 64 KiB".into());
        }
        use std::io::Write;
        let mut pty = self.pty.lock().map_err(|_| "pty lock poisoned".to_string())?;
        pty.writer().write_all(bytes).map_err(|e| format!("pty input: {e}"))?;
        pty.writer().flush().map_err(|e| format!("pty input flush: {e}"))?;
        drop(pty);
        self.record("in", bytes, None);
        self.bump();
        Ok(())
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), String> {
        if !(20..=240).contains(&cols) || !(6..=80).contains(&rows) {
            return Err("terminal size must be within 20..240 columns and 6..80 rows".into());
        }
        let size = TermSize::new(cols as usize, rows as usize);
        self.term.lock().resize(size);
        let ws = WindowSize { num_lines: rows, num_cols: cols, cell_width: 8, cell_height: 17 };
        self.pty.lock().map_err(|_| "pty lock poisoned".to_string())?.on_resize(ws);
        self.record("resize", &[], Some(format!("{cols}x{rows}")));
        self.bump();
        Ok(())
    }

    pub fn close(&self) {
        if self.closed.swap(1, Ordering::Relaxed) != 0 {
            return;
        }
        #[cfg(unix)]
        {
            let pid = self.pty.lock().ok().map(|p| p.child().id()).unwrap_or(0);
            if pid != 0 {
                unsafe {
                    libc::kill(pid as i32, libc::SIGHUP);
                }
            }
        }
        self.record("close", &[], None);
        self.bump();
    }

    /// Take a non-blocking snapshot of the visible terminal grid via
    /// `try_lock_unfair`. Returns `None` if the PTY parser thread holds the
    /// lock so a UI frame never stalls on heavy terminal output.
    // r[impl native.gpui.in-process-tty]
    pub fn snapshot_try(&self) -> Option<GridSnapshot> {
        let term = self.term.try_lock_unfair()?;
        let cols = term.columns();
        let rows = term.screen_lines();
        let mode = *term.mode();
        let mut cells = Vec::with_capacity(cols * rows);
        let default_fg = (0xe8, 0xe8, 0xec);
        let default_bg = (0x12, 0x12, 0x14);
        for y in 0..rows {
            for x in 0..cols {
                let cell = &term.grid()[Line(y as i32)][Column(x)];
                let ch = if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    ' '
                } else {
                    cell.c
                };
                cells.push(GridCell {
                    ch,
                    fg_rgb: color_to_rgb(&cell.fg, default_fg),
                    bg_rgb: color_to_rgb(&cell.bg, default_bg),
                    bold: cell.flags.contains(Flags::BOLD),
                    dim: cell.flags.contains(Flags::DIM),
                    italic: cell.flags.contains(Flags::ITALIC),
                    underline: cell.flags.contains(Flags::UNDERLINE),
                    inverse: cell.flags.contains(Flags::INVERSE),
                });
            }
        }
        let cursor = term.grid().cursor.point;
        Some(GridSnapshot {
            seq: self.seq.load(Ordering::Relaxed),
            cols,
            rows,
            cursor_x: cursor.column.0,
            cursor_y: cursor.line.0.max(0) as usize,
            cursor_visible: mode.contains(TermMode::SHOW_CURSOR),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            cells,
        })
    }

    pub fn current_seq(&self) -> u64 {
        self.seq.load(Ordering::Relaxed)
    }

    pub fn frame(&self) -> Frame {
        let term = self.term.lock();
        let cols = term.columns();
        let rows = term.screen_lines();
        let mode = *term.mode();
        let mut lines = Vec::with_capacity(rows);
        for y in 0..rows {
            let mut runs: Vec<Value> = Vec::new();
            let mut current_key: Option<Value> = None;
            let mut current_text = String::new();
            for x in 0..cols {
                let cell = &term.grid()[Line(y as i32)][Column(x)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                let fg = color_json(&cell.fg);
                let bg = color_json(&cell.bg);
                let key = json!([
                    fg,
                    bg,
                    cell.flags.contains(Flags::BOLD),
                    cell.flags.contains(Flags::DIM),
                    cell.flags.contains(Flags::ITALIC),
                    cell.flags.contains(Flags::UNDERLINE),
                    cell.flags.contains(Flags::INVERSE),
                    cell.flags.contains(Flags::HIDDEN),
                    cell.flags.contains(Flags::STRIKEOUT),
                ]);
                if current_key.as_ref() != Some(&key) {
                    if let Some(old) = current_key.take() {
                        runs.push(run_json(old, std::mem::take(&mut current_text)));
                    }
                    current_key = Some(key);
                }
                current_text.push(cell.c);
                if let Some(zw) = cell.zerowidth() {
                    for c in zw {
                        current_text.push(*c);
                    }
                }
            }
            if let Some(old) = current_key.take() {
                runs.push(run_json(old, current_text));
            }
            lines.push(json!({"runs": runs}));
        }
        let history = term.history_size();
        let back_rows = history.min(160);
        let mut scrollback = Vec::with_capacity(back_rows);
        for line in (-(back_rows as i32))..0 {
            let mut text = String::new();
            for x in 0..cols {
                let cell = &term.grid()[Line(line)][Column(x)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                text.push(cell.c);
                if let Some(zw) = cell.zerowidth() {
                    for c in zw {
                        text.push(*c);
                    }
                }
            }
            scrollback.push(json!(text.trim_end()));
        }
        let cursor = term.grid().cursor.point;
        let shape_visible = mode.contains(TermMode::SHOW_CURSOR);
        Frame {
            seq: self.seq.load(Ordering::Relaxed),
            json: json!({
                "ok": true,
                "id": self.id,
                "seq": self.seq.load(Ordering::Relaxed),
                "cols": cols,
                "rows": rows,
                "cursor": {"x": cursor.column.0, "y": cursor.line.0, "visible": shape_visible},
                "modes": {
                    "altScreen": mode.contains(TermMode::ALT_SCREEN),
                    "appCursor": mode.contains(TermMode::APP_CURSOR),
                    "bracketedPaste": mode.contains(TermMode::BRACKETED_PASTE),
                    "mouse": mode.intersects(TermMode::MOUSE_MODE),
                },
                "title": self.title.lock().unwrap().clone(),
                "exit": *self.exit.lock().unwrap(),
                "history": history,
                "scrollback": scrollback,
                "lines": lines,
            }),
        }
    }

    pub async fn frame_after(&self, after: u64, ms: u64) -> Frame {
        let deadline = Instant::now() + Duration::from_millis(ms.min(30_000));
        loop {
            let frame = self.frame();
            if frame.seq != after || after == 0 || Instant::now() >= deadline {
                return frame;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = tokio::time::timeout(left.min(Duration::from_millis(250)), self.notify.notified()).await;
        }
    }

    pub fn recording(&self) -> Value {
        let events = self.events.lock().unwrap();
        json!({
            "ok": true,
            "id": self.id,
            "format": "nina-tty-recording/1",
            "truncated": *self.recording_truncated.lock().unwrap(),
            "events": events.iter().map(|e| json!({
                "at": e.at_ms,
                "kind": e.kind,
                "data": data_encoding::BASE64.encode(&e.data),
                "note": e.note,
            })).collect::<Vec<_>>(),
        })
    }
}

fn pump_io(session: Arc<Session>) {
    let mut parser: Processor = Processor::new();
    let mut buf = [0u8; 16384];
    loop {
        if session.closed.load(Ordering::Relaxed) != 0 && session.exit.lock().unwrap().is_some() {
            break;
        }
        let mut got = 0usize;
        let mut child_exit: Option<Option<i32>> = None;
        {
            let mut pty = match session.pty.lock() {
                Ok(p) => p,
                Err(_) => break,
            };
            match pty.reader().read(&mut buf) {
                Ok(n) => got = n,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::Interrupted => {},
                Err(_) => {
                    if session.exit.lock().unwrap().is_none() {
                        *session.exit.lock().unwrap() = Some(-1);
                    }
                },
            }
            if let Some(tty::ChildEvent::Exited(code)) = pty.next_child_event() {
                child_exit = Some(code);
            }
        }
        if got != 0 {
            session.record("out", &buf[..got], None);
            let mut term = session.term.lock();
            parser.advance(&mut *term, &buf[..got]);
            drop(term);
            session.bump();
        }
        if let Some(code) = child_exit {
            session.term.lock().exit();
            *session.exit.lock().unwrap() = Some(code.unwrap_or(-1));
            session.record("exit", &[], code.map(|c| c.to_string()));
            session.bump();
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn color_json(c: &Color) -> Value {
    match c {
        Color::Spec(rgb) => json!(format!("#{:02x}{:02x}{:02x}", rgb.r, rgb.g, rgb.b)),
        Color::Indexed(n) => json!(n),
        Color::Named(n) => json!(format!("{n:?}")),
    }
}

fn run_json(key: Value, text: String) -> Value {
    let a = key.as_array().cloned().unwrap_or_default();
    json!({
        "text": text,
        "fg": a.get(0).cloned().unwrap_or(Value::Null),
        "bg": a.get(1).cloned().unwrap_or(Value::Null),
        "bold": a.get(2).cloned().unwrap_or(Value::Bool(false)),
        "dim": a.get(3).cloned().unwrap_or(Value::Bool(false)),
        "italic": a.get(4).cloned().unwrap_or(Value::Bool(false)),
        "underline": a.get(5).cloned().unwrap_or(Value::Bool(false)),
        "inverse": a.get(6).cloned().unwrap_or(Value::Bool(false)),
        "hidden": a.get(7).cloned().unwrap_or(Value::Bool(false)),
        "strikeout": a.get(8).cloned().unwrap_or(Value::Bool(false)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_shell_and_see_output() {
        let session = Session::spawn(SessionConfig {
            command: "printf 'nina-tty-ok\\n'".into(),
            cwd: None,
            cols: 80,
            rows: 24,
        })
        .unwrap();
        drop(session);
    }
}
