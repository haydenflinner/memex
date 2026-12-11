//! A Nina page in a native window, opened from the launcher.
//!
//! `home` opens the landing page and `open <page>` opens any page, in this
//! same process: no browser. The window reads the page through the quick
//! thin and refreshes while it has focus. `[[page]]` links and `open:
//! <page>` lines navigate inside the window.
//!
//! A card with the `locked` property is the owner's. The window draws
//! locked cards in their own section, "yours", above the cards an agent may
//! edit, so the landing page shows both: what you chose, and what your
//! agent suggests. The thin bridge refuses agent writes to locked cards
//! (`thin.lock.bridge-refuses`); this window only shows the boundary.

use super::*;
use gpui_kit::component::h_flex;
use gpui_kit::{AnyWindowHandle, FontWeight, StatefulInteractiveElement as _, TitlebarOptions, WeakEntity};

pub struct PageView {
    thin: Arc<Thin>,
    page: String,
    back: Vec<String>,
    cards: Vec<Value>,
    visible_to: String,
    error: Option<String>,
    loading: bool,
    loaded_at: Option<Instant>,
}

/// One line of a card, cut into text and `[[page]]` link pieces.
fn pieces(line: &str) -> Vec<(bool, String)> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find("[[") {
        let Some(len) = rest[start + 2..].find("]]") else { break };
        if start > 0 { out.push((false, rest[..start].to_string())); }
        out.push((true, rest[start + 2..start + 2 + len].trim().to_string()));
        rest = &rest[start + 4 + len..];
    }
    if !rest.is_empty() { out.push((false, rest.to_string())); }
    out
}

/// The page an `open: <page>` line names.
fn open_line(line: &str) -> Option<String> {
    let rest = line.trim().strip_prefix("open:")?.trim().trim_start_matches("[[").trim_end_matches("]]").trim();
    (!rest.is_empty()).then(|| rest.to_string())
}

impl PageView {
    pub fn new(thin: Arc<Thin>, page: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        window.set_window_title(&format!("Nina — {page}"));
        cx.spawn_in(window, async move |this, cx| loop {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            let alive = this.update_in(cx, |this, window, cx| {
                if window.is_window_active() { this.reload(window, cx); }
            });
            if alive.is_err() { break; }
        }).detach();
        let mut view = Self { thin, page, back: vec![], cards: vec![], visible_to: String::new(), error: None, loading: false, loaded_at: None };
        view.reload(window, cx);
        view
    }

    pub fn navigate(&mut self, page: String, window: &mut Window, cx: &mut Context<Self>) {
        if page == self.page { self.reload(window, cx); return; }
        self.back.push(std::mem::replace(&mut self.page, page));
        self.cards.clear();
        self.loaded_at = None;
        window.set_window_title(&format!("Nina — {}", self.page));
        self.reload(window, cx);
    }

    fn go_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.back.pop() {
            self.page = page;
            self.cards.clear();
            window.set_window_title(&format!("Nina — {}", self.page));
            self.reload(window, cx);
        }
    }

    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading { return; }
        self.loading = true;
        let (thin, page) = (self.thin.clone(), self.page.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = cx.background_executor().spawn({
                let page = page.clone();
                async move { thin.op("readpage", json!({"page": page, "mode": "full"})) }
            }).await;
            _ = this.update(cx, |this, cx| {
                this.loading = false;
                if this.page != page { return; }
                match result {
                    Ok(v) => {
                        this.cards = v["cards"].as_array().cloned().unwrap_or_default().into_iter()
                            .filter(|c| c["hidden"].as_bool() != Some(true) && c["internal"].as_bool() != Some(true)).collect();
                        this.visible_to = v["visible_to"].as_str().unwrap_or("").to_string();
                        this.error = None;
                        this.loaded_at = Some(Instant::now());
                    }
                    Err(e) => this.error = Some(e),
                }
                cx.notify();
            });
        }).detach();
    }

    fn link(&self, id: String, label: String, page: String, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let blue = cx.theme().blue;
        div().id(SharedString::from(id)).cursor_pointer().text_color(blue).hover(|d| d.underline())
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(page.clone(), window, cx)))
            .child(label).into_any_element()
    }

    fn card(&self, index: usize, card: &Value, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let theme = cx.theme();
        let (fg, muted, border, blue) = (theme.foreground, theme.muted_foreground, theme.border, theme.blue);
        let locked = card["props"]["locked"].as_str().map(str::to_string);
        let kind = card["kind"].as_str().unwrap_or("md").to_string();
        let text = card["text"].as_str().unwrap_or("").to_string();
        let mut body: Vec<gpui_kit::AnyElement> = Vec::new();
        match kind.as_str() {
            "file" => {
                let mut lines = text.lines();
                let name = lines.next().unwrap_or("file");
                let mime = lines.next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
                body.push(div().text_sm().text_color(fg).child(format!("⎙ {} · {mime}", feed::short_name(name))).into_any_element());
            }
            "code" | "mimas" | "nina" => {
                body.push(div().p_2().rounded_md().bg(theme.muted).text_xs().font_family("Menlo").text_color(fg)
                    .child(text.lines().take(24).collect::<Vec<_>>().join("\n")).into_any_element());
            }
            _ => {
                for (li, line) in text.lines().enumerate().take(60) {
                    let trimmed = line.trim();
                    if trimmed.is_empty() { continue; }
                    if let Some(page) = open_line(trimmed) {
                        let id = format!("open-{index}-{li}");
                        body.push(h_flex().gap_1().text_sm().child(div().text_color(muted).child("open"))
                            .child(self.link(id, format!("{page} →"), page.clone(), cx)).into_any_element());
                        continue;
                    }
                    if li == 0 {
                        // `## capture · <utc>` and `## reply · <utc> · who`
                        // are metadata: a quiet line with local time.
                        let meta = trimmed.strip_prefix("## capture · ").map(|s| ("you", s))
                            .or_else(|| trimmed.strip_prefix("## reply · ").map(|s| ("reply", s)));
                        if let Some((who, rest)) = meta {
                            let (stamp, speaker) = rest.rsplit_once(" · ").filter(|(s, _)| feed::parse_stamp(s).is_some())
                                .map(|(s, w)| (s, w.to_string())).unwrap_or((rest, who.to_string()));
                            let when = feed::when(feed::parse_stamp(stamp), timing::now_ms());
                            body.push(div().text_xs().text_color(muted).child(format!("{speaker} · {when}")).into_any_element());
                            continue;
                        }
                    }
                    let heading = trimmed.starts_with('#');
                    let shown = feed::plain(trimmed.trim_start_matches('#').trim());
                    let row = h_flex().flex_wrap().gap_x_1()
                        .when(heading, |d| d.text_sm().font_weight(FontWeight::SEMIBOLD))
                        .when(!heading, |d| d.text_sm())
                        .text_color(fg);
                    let parts = pieces(&shown);
                    let row = parts.into_iter().enumerate().fold(row, |row, (pi, (is_link, piece))| {
                        if is_link { row.child(self.link(format!("link-{index}-{li}-{pi}"), piece.clone(), piece, cx)) }
                        else { row.child(div().child(piece)) }
                    });
                    body.push(row.into_any_element());
                }
            }
        }
        v_flex()
            .w_full()
            .gap_0p5()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(if locked.is_some() { blue.opacity(0.5) } else { border })
            .when(locked.is_some(), |d| d.bg(blue.opacity(0.04)))
            .child(h_flex().gap_1p5().text_xs().text_color(muted)
                .child(kind.clone())
                .when_some(locked, |d, how| d.child(div().text_color(blue).child(if how == "page" { "🔒 page locked" } else { "🔒 yours" }))))
            .children(body)
            .into_any_element()
    }
}

impl Render for PageView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, border, bg) = (theme.muted_foreground, theme.border, theme.background);
        let cards = self.cards.clone();
        let (mine, theirs): (Vec<(usize, &Value)>, Vec<(usize, &Value)>) =
            cards.iter().enumerate().partition(|(_, c)| c["props"]["locked"].is_string());
        let split = !mine.is_empty();
        let section = |label: &str| div().pt_2().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(muted).child(label.to_string());
        let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
        if split {
            rows.push(section("YOURS · LOCKED — the agent bridge cannot change these").into_any_element());
            rows.extend(mine.iter().map(|(i, c)| self.card(*i, c, cx)));
            rows.push(section("AGENT · EDITABLE — follow it or not").into_any_element());
        }
        rows.extend(theirs.iter().map(|(i, c)| self.card(*i, c, cx)));
        if cards.is_empty() {
            rows.push(div().py_6().text_center().text_sm().text_color(muted).child(
                if self.loaded_at.is_none() { "reading the page…" } else { "This page has no cards." }).into_any_element());
        }
        v_flex()
            .size_full()
            .bg(bg)
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .when(!self.back.is_empty(), |d| d.child(
                        div().id("page-back").cursor_pointer().text_sm().text_color(muted).child("← back")
                            .on_click(cx.listener(|this, _, window, cx| this.go_back(window, cx)))))
                    .child(div().text_base().font_weight(FontWeight::SEMIBOLD).child(self.page.clone()))
                    .child(div().flex_1().text_xs().text_color(muted).child(format!("{} cards · {}", self.cards.len(), self.visible_to)))
                    .when_some(self.error.clone(), |d, e| d.child(div().text_xs().text_color(cx.theme().danger).child(e)))
                    .child(div().id("page-refresh").cursor_pointer().text_sm().text_color(muted).child("⟳")
                        .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)))),
            )
            .child(v_flex().flex_1().min_h_0().p_4().gap_2().overflow_y_scrollbar().children(rows))
    }
}

/// Seed cards for a landing page that does not exist yet: one locked card
/// for the owner's picks and one the agent may rewrite.
const HOME_MINE: &str = "## yours\n\nYour picks. The agent bridge cannot change this card.\n\n- [[quick-notes]] your captures\n- [[quick-replies]] agent replies\n\nopen: quick-notes";
const HOME_AGENT: &str = "## agent's pick\n\nYour agent rewrites this card with what it thinks you should open next. Follow it or not.\n\nopen: quick-replies";

fn ensure_home(thin: &Thin, page: &str) -> Result<(), String> {
    thin.op("create", json!({"name": page}))?;
    let read = thin.op("readpage", json!({"page": page}))?;
    if read["cards"].as_array().is_some_and(|c| !c.is_empty()) { return Ok(()); }
    let mine = thin.op("insert_once", json!({"page": page, "kind": "md", "text": HOME_MINE, "idempotency_key": format!("home-seed:{page}:mine")}))?;
    let id = mine["id"].as_str().ok_or("home seed returned no card id")?;
    thin.op("prop", json!({"page": page, "card": id, "key": "locked", "value": "card"}))?;
    thin.op("insert_once", json!({"page": page, "kind": "md", "text": HOME_AGENT, "idempotency_key": format!("home-seed:{page}:agent")}))?;
    Ok(())
}

impl CaptureView {
    /// Open `page` in the native page window, reusing it when it is open.
    pub(crate) fn open_page_window(&mut self, page: String, home: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thin) = self.thin.clone() else {
            self.state = CaptureState::Error("the sync client is still starting".into());
            return;
        };
        self.state = CaptureState::Info(format!("opening {page}…").into());
        cx.spawn_in(window, async move |this, cx| {
            let seeded = if home {
                let (thin, page) = (thin.clone(), page.clone());
                cx.background_executor().spawn(async move { ensure_home(&thin, &page) }).await
            } else { Ok(()) };
            _ = this.update_in(cx, |this, window, cx| {
                if let Err(e) = seeded { logline(&format!("home-seed-error={e}")); }
                if let Some((handle, view)) = this.page_window.clone() {
                    let reused = view.update(cx, |_, _| ()).is_ok() && handle.update(cx, |_, window, cx| {
                        window.activate_window();
                        _ = view.update(cx, |view, cx| view.navigate(page.clone(), window, cx));
                    }).is_ok();
                    if reused {
                        cx.activate(true);
                        this.state = CaptureState::Info(format!("{page} is open in its Nina window").into());
                        this.hide(window, cx);
                        return;
                    }
                }
                let options = WindowOptions {
                    titlebar: Some(TitlebarOptions { title: Some(format!("Nina — {page}").into()), ..Default::default() }),
                    window_bounds: Some(WindowBounds::centered(size(px(820.), px(760.)), cx)),
                    kind: WindowKind::Normal,
                    focus: true,
                    show: true,
                    is_resizable: true,
                    ..Default::default()
                };
                let slot: Rc<RefCell<Option<WeakEntity<PageView>>>> = Rc::new(RefCell::new(None));
                let inner = slot.clone();
                let opened = cx.open_window(options, move |window, cx| {
                    let view = cx.new(|cx| PageView::new(thin.clone(), page.clone(), window, cx));
                    *inner.borrow_mut() = Some(view.downgrade());
                    cx.new(|cx| Root::new(view, window, cx))
                });
                match (opened, slot.borrow_mut().take()) {
                    (Ok(handle), Some(view)) => {
                        this.page_window = Some((handle.into(), view));
                        cx.activate(true);
                        this.hide(window, cx);
                    }
                    (Err(e), _) => this.state = CaptureState::Error(format!("could not open the page window: {e}").into()),
                    _ => {}
                }
                cx.notify();
            });
        }).detach();
    }

    /// `lock page#card` locks one card; `lock page` locks the whole page
    /// with a `locked: page` card. The bridge accepts a new lock and
    /// refuses every later change to it.
    pub(crate) fn lock_target(&mut self, target: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thin) = self.thin.clone() else { return };
        self.state = CaptureState::Info(format!("locking {target}…").into());
        cx.spawn_in(window, async move |this, cx| {
            let result: Result<String, String> = cx.background_executor().spawn(async move {
                let (page, selector) = config::split_summon_target(&target);
                match selector {
                    Some(sel) => {
                        let read = thin.op("readpage", json!({"page": page, "mode": "full"}))?;
                        let cards = read["cards"].as_array().cloned().unwrap_or_default();
                        let card = select_card(&cards, &sel)?;
                        let id = card["id"].as_str().ok_or("card without id")?.to_string();
                        thin.op("prop", json!({"page": page, "card": id, "key": "locked", "value": "card"}))?;
                        Ok(format!("locked {page}#{} — the agent bridge cannot change it", &id[..id.len().min(8)]))
                    }
                    None => {
                        let card = thin.op("insert", json!({"page": page, "kind": "md",
                            "text": "## locked\n\nThe owner locked this page. The agent bridge does not write it."}))?;
                        let id = card["id"].as_str().ok_or("lock card without id")?.to_string();
                        thin.op("prop", json!({"page": page, "card": id, "key": "locked", "value": "page"}))?;
                        Ok(format!("locked page {page} — the agent bridge cannot write it"))
                    }
                }
            }).await;
            _ = this.update(cx, |this, cx| {
                this.state = match result {
                    Ok(s) => CaptureState::Info(s.into()),
                    Err(e) => CaptureState::Error(SharedString::from(e)),
                };
                cx.notify();
            });
        }).detach();
    }
}

pub type PageWindow = (AnyWindowHandle, WeakEntity<PageView>);

use std::cell::RefCell;
use std::rc::Rc;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_and_open_lines_parse() {
        assert_eq!(pieces("see [[quick-notes]] now"), vec![(false, "see ".into()), (true, "quick-notes".into()), (false, " now".into())]);
        assert_eq!(pieces("no links"), vec![(false, "no links".into())]);
        assert_eq!(open_line("open: [[home]]"), Some("home".into()));
        assert_eq!(open_line("opened the door"), None);
    }
}
