//! The panel's chat surface: a tab rail on the left, the composer, and the
//! conversation the current tab shows.
//!
//! - **Chat** shows threads: each capture with the replies to it, newest
//!   activity first.
//! - **Replies** shows only agent replies, newest first, each with the
//!   capture it answers. Its rail badge counts replies that were unread
//!   when this opening started.
//! - **Page** shows the summoned Nina target (`summon`).
//!
//! `r` + Enter pages to Replies, `chat` back to Chat, and Cmd-1/2/3 pick a
//! tab directly.

use super::*;
use crate::feed::{self, Item, Kind, Thread};
use gpui_kit::component::h_flex;
use gpui_kit::{FontWeight, Hsla, StatefulInteractiveElement as _};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab { Chat, Replies, Page }

impl Tab {
    fn label(self) -> &'static str {
        match self { Tab::Chat => "Chat", Tab::Replies => "Replies", Tab::Page => "Page" }
    }
    fn glyph(self) -> &'static str {
        match self { Tab::Chat => "✎", Tab::Replies => "↩", Tab::Page => "▤" }
    }
}

/// At most this many characters of a message body in a list row.
const CAPTURE_CHARS: usize = 320;
const REPLY_CHARS: usize = 900;

/// A body for a list row: blank lines dropped, and cut at `max`
/// characters unless the row is open. Returns the text and whether it was cut.
fn clip(text: &str, max: usize, open: bool) -> (String, bool) {
    let text = feed::plain(text);
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let joined = lines.join("\n");
    if open || joined.chars().count() <= max { return (joined, false); }
    let mut out: String = joined.chars().take(max).collect();
    out.push('…');
    (out, true)
}

/// The Memex mark: a small Redbud tile with the initial, the same mark the
/// web editor's bar and the app icon carry.
pub(crate) fn brand_mark(dark: bool) -> impl IntoElement {
    div()
        .flex_none()
        .w(px(20.))
        .h(px(20.))
        .rounded_md()
        .bg(crate::vtheme::accent_fill(dark))
        .text_color(crate::vtheme::on_accent(dark))
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .flex()
        .items_center()
        .justify_center()
        .shadow_sm()
        .child("M")
}

/// A key as a raised keycap, for the shortcut hints.
pub(crate) fn keycap(label: &str, cx: &Context<CaptureView>) -> impl IntoElement {
    let t = cx.theme();
    div()
        .flex_none()
        .min_w(px(18.))
        .h(px(18.))
        .px_1()
        .rounded(px(4.))
        .border_1()
        .border_color(t.border)
        .border_b_2()
        .bg(t.secondary)
        .text_color(t.foreground)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .child(label.to_string())
}

/// A keycap that sits on an accent fill (the Open Full Memex button).
pub(crate) fn keycap_on_accent(label: &str, dark: bool) -> impl IntoElement {
    let ink = crate::vtheme::on_accent(dark);
    div()
        .flex_none()
        .h(px(18.))
        .px_1()
        .rounded(px(4.))
        .bg(ink.opacity(0.16))
        .text_color(ink)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .justify_center()
        .child(label.to_string())
}

/// The footer hints: each key as a keycap with its word beside it.
pub(crate) fn hints(pairs: &[(&str, &str)], cx: &Context<CaptureView>) -> Vec<gpui_kit::AnyElement> {
    let muted = cx.theme().muted_foreground;
    pairs.iter().map(|(key, word)| {
        h_flex().flex_none().gap_1().items_center()
            .child(keycap(key, cx))
            .child(div().text_xs().text_color(muted).whitespace_nowrap().child(word.to_string()))
            .into_any_element()
    }).collect()
}

struct Palette {
    fg: Hsla,
    muted: Hsla,
    border: Hsla,
    agent: Hsla,
    unread_bg: Hsla,
    rail: Hsla,
    rail_active: Hsla,
}

impl CaptureView {
    fn palette(cx: &Context<Self>) -> Palette {
        let t = cx.theme();
        Palette {
            fg: t.foreground,
            muted: t.muted_foreground,
            border: t.border,
            agent: t.blue,
            unread_bg: t.blue.opacity(0.08),
            rail: t.sidebar,
            rail_active: t.sidebar_accent,
        }
    }

    pub(crate) fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.notify();
        }
    }

    pub(crate) fn render_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Self::palette(cx);
        let badge = self.fresh_replies.len();
        let summoned = self.summon_data.is_some();
        let tab_button = |tab: Tab, count: usize, cx: &mut Context<Self>| {
            let active = self.tab == tab;
            div()
                .id(SharedString::from(format!("tab-{}", tab.label())))
                .relative()
                .w_full()
                .py_2()
                .rounded_md()
                .cursor_pointer()
                .when(active, |d| d.bg(p.rail_active).shadow_sm().border_1().border_color(p.border))
                .when(!active, |d| d.border_1().border_color(gpui_kit::transparent_black()))
                .hover(|d| d.bg(p.rail_active))
                .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
                .child(
                    v_flex()
                        .items_center()
                        .gap_0p5()
                        .child(div().text_base().text_color(if active { p.agent } else { p.muted }).child(tab.glyph()))
                        .child(div().text_xs().text_color(if active { p.fg } else { p.muted })
                            .when(active, |d| d.font_weight(FontWeight::SEMIBOLD)).child(tab.label())),
                )
                .when(count > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .right(px(5.))
                            .min_w(px(16.))
                            .h(px(16.))
                            .px_1()
                            .rounded_full()
                            .bg(p.agent)
                            .text_color(gpui_kit::white())
                            .text_xs()
                            .font_weight(FontWeight::BOLD)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(if count > 99 { "99+".to_string() } else { count.to_string() }),
                    )
                })
        };
        let unread_dot = self.fresh_replies.iter().any(|id| self.feed.as_ref().is_some_and(|f| f.replies.iter().any(|r| &r.id == id)));
        v_flex()
            .w(px(68.))
            .h_full()
            .flex_none()
            .p_1p5()
            .gap_1()
            .bg(p.rail)
            .border_r_1()
            .border_color(p.border)
            .child(tab_button(Tab::Chat, 0, cx))
            .child(tab_button(Tab::Replies, badge, cx))
            .when(summoned || self.tab == Tab::Page, |d| d.child(tab_button(Tab::Page, 0, cx)))
            .child(div().flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .text_center()
                    .child(if self.thin.is_some() { "● sync" } else { "○ sync" }),
            )
            .when(unread_dot && self.tab != Tab::Replies, |d| d.child(
                div().text_xs().text_color(p.agent).text_center().child("r ⏎"),
            ))
    }

    fn time_cell(&self, at: Option<u128>, p: &Palette) -> impl IntoElement {
        div()
            .w(px(58.))
            .flex_none()
            .pt(px(1.))
            .text_xs()
            .text_color(p.muted)
            .child(feed::when(at, timing::now_ms()))
    }

    /// A press on a row opens it to its whole text, and a second press
    /// folds it again. A long reply was cut with no way to read the rest.
    pub(crate) fn toggle_open(&mut self, id: String, cx: &mut Context<Self>) {
        if !self.expanded.remove(&id) { self.expanded.insert(id); }
        cx.notify();
    }

    fn more_line(open: bool, cut: bool, p: &Palette) -> Option<gpui_kit::AnyElement> {
        (open || cut).then(|| div().text_xs().text_color(p.agent)
            .child(if open { "▴ fold" } else { "▾ read all" }).into_any_element())
    }

    fn reply_row(&self, item: &Item, quote: Option<String>, p: &Palette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let fresh = self.fresh_replies.contains(&item.id);
        let open = self.expanded.contains(&item.id);
        let (body, cut) = clip(&item.body, REPLY_CHARS, open);
        let id = item.id.clone();
        h_flex()
            .id(SharedString::from(format!("reply-{}-{}", item.id, quote.is_some())))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(id.clone(), cx)))
            .w_full()
            .items_start()
            .gap_2()
            .py_1()
            .rounded_sm()
            .when(fresh, |d| d.bg(p.unread_bg))
            .child(self.time_cell(item.at_ms, p))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .pl_2()
                    .border_l_2()
                    .border_color(p.agent)
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).text_color(p.agent).child(item.who.clone()))
                            .when(fresh, |d| d.child(div().text_xs().text_color(p.agent).child("● new")))
                            .when_some(quote, |d, q| d.child(div().flex_1().min_w_0().text_xs().text_color(p.muted)
                                .whitespace_nowrap().text_ellipsis().child(format!("↪ {q}")))),
                    )
                    .child(div().text_sm().text_color(p.fg).child(body))
                    .children(Self::more_line(open, cut, p)),
            )
            .into_any_element()
    }

    fn capture_row(&self, item: &Item, p: &Palette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let note = item.kind == Kind::Note;
        let open = self.expanded.contains(&item.id);
        let (body, cut) = clip(&item.body, CAPTURE_CHARS, open);
        let id = item.id.clone();
        h_flex()
            .id(SharedString::from(format!("capture-{}", item.id)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_open(id.clone(), cx)))
            .w_full()
            .items_start()
            .gap_2()
            .py_1()
            .child(self.time_cell(item.at_ms, p))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(div().text_sm().text_color(if note { p.muted } else { p.fg }).child(body))
                    .children(Self::more_line(open, cut, p))
                    .when_some(item.attachment.clone(), |d, a| d.child(div().text_xs().text_color(p.muted).child(format!("⎙ {a}")))),
            )
            .into_any_element()
    }

    fn thread_block(&self, thread: &Thread, p: &Palette, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        v_flex()
            .w_full()
            .py_1()
            .border_b_1()
            .border_color(p.border.opacity(0.6))
            .children(thread.capture.as_ref().map(|c| self.capture_row(c, p, cx)))
            .children(thread.replies.iter().map(|r| self.reply_row(r, None, p, cx)).collect::<Vec<_>>())
            .into_any_element()
    }

    fn empty(&self, text: &str, p: &Palette) -> gpui_kit::AnyElement {
        div().py_6().w_full().text_center().text_sm().text_color(p.muted).child(text.to_string()).into_any_element()
    }

    /// The rows of the active tab.
    pub(crate) fn render_tab(&self, provisional: Option<&SummonData>, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let p = Self::palette(cx);
        match self.tab {
            Tab::Chat => {
                let mut rows = Vec::new();
                if let Some(proof) = provisional {
                    // The acknowledged readback of the latest capture, until
                    // the page read includes it.
                    let item = Item { id: proof.target.clone(), page: String::new(), kind: Kind::Capture,
                        at_ms: self.last_trace.as_ref().and_then(|t| t.stages.enter_pressed_ms), who: "you".into(),
                        body: proof.lines.iter().filter(|l| !l.starts_with("## capture")).cloned().collect::<Vec<_>>().join("\n"),
                        reply_to: None, attachment: None, seen_ms: None, routed: false, index: u64::MAX, props: Default::default() };
                    rows.push(v_flex().w_full().py_1().border_b_1().border_color(p.border.opacity(0.6))
                        .child(self.capture_row(&item, &p, cx)).into_any_element());
                }
                match &self.feed {
                    Some(feed) if !feed.threads.is_empty() => {
                        let threads: Vec<_> = feed.threads.iter().take(40).cloned().collect();
                        rows.extend(threads.iter().map(|t| self.thread_block(t, &p, cx)).collect::<Vec<_>>());
                    }
                    Some(_) if rows.is_empty() => rows.push(self.empty("Nothing here yet. Type a thought and press Enter.", &p)),
                    None if rows.is_empty() => rows.push(self.empty("reading the conversation from Nina…", &p)),
                    _ => {}
                }
                rows
            }
            Tab::Replies => match &self.feed {
                Some(feed) if !feed.replies.is_empty() => {
                    let rows: Vec<(Item, Option<String>)> = feed.replies.iter().take(60).map(|r| (r.clone(),
                        r.reply_to.as_ref().and_then(|id| feed.capture(id)).map(|c| feed::plain(c.body.lines().next().unwrap_or("")))))
                        .collect();
                    rows.into_iter().map(|(r, quote)| v_flex().w_full().py_0p5().border_b_1().border_color(p.border.opacity(0.6))
                        .child(self.reply_row(&r, quote, &p, cx)).into_any_element()).collect()
                }
                Some(_) => vec![self.empty("No replies yet. Agents answer with orca orchestration reply.", &p)],
                None => vec![self.empty("reading replies from Nina…", &p)],
            },
            Tab::Page => match self.summon_data.as_ref() {
                Some(s) => {
                    let mut rows = vec![div().text_xs().text_color(p.muted).pb_1().child(format!("{} · {}", s.target, s.title)).into_any_element()];
                    rows.extend(s.lines.iter().map(|l| div().text_sm().text_color(p.fg).child(l.clone()).into_any_element()));
                    rows
                }
                None => vec![self.empty("Type summon to show a Nina page here.", &p)],
            },
        }
    }

    /// The command list for what is typed: Enter runs the highlighted row.
    /// With no match, the one row offers to write the text as a note.
    pub(crate) fn render_commands(&self, typed: &str, cx: &mut Context<Self>) -> Vec<gpui_kit::AnyElement> {
        let p = Self::palette(cx);
        let list = cmd::matches(typed);
        let active = cx.theme().list_active;
        let note_row = cmd::note_first(&list) as usize;
        let selected = self.selected.min(list.len() + note_row - 1);
        let mut rows: Vec<gpui_kit::AnyElement> = Vec::new();
        if note_row == 1 {
            let on = selected == 0;
            rows.push(h_flex().w_full().gap_2().px_2().py_1p5().rounded_md()
                .border_l_2()
                .border_color(if on { p.agent } else { gpui_kit::transparent_black() })
                .when(on, |d| d.bg(active))
                .child(div().text_sm().text_color(p.agent).child("✎"))
                .child(div().flex_1().min_w_0().text_sm().text_color(p.fg).whitespace_nowrap().text_ellipsis()
                    .child(format!("Write “{}” as a note", typed.lines().next().unwrap_or(""))))
                .child(div().text_xs().text_color(p.muted).child(if on { "⏎ or ⇥" } else { "⇥" }))
                .into_any_element());
            if !list.is_empty() {
                rows.push(div().pt_1().px_2().text_xs().text_color(p.muted).child("or did you mean").into_any_element());
            }
        }
        let detail = (selected >= note_row).then(|| cmd::suggestion(&list[selected - note_row].line, &self.config)).flatten();
        rows.extend(list.iter().take(8).enumerate().map(|(i, m)| {
            let on = i + note_row == selected;
            h_flex().w_full().gap_2().px_2().py_1().rounded_md()
                .border_l_2()
                .border_color(if on { p.agent } else { gpui_kit::transparent_black() })
                .when(on, |d| d.bg(active))
                .child(div().w(px(96.)).flex_none().text_sm().font_weight(FontWeight::SEMIBOLD)
                    .text_color(if on { p.agent } else { p.fg }).child(m.name))
                .child(div().flex_1().min_w_0().text_xs().text_color(p.muted).whitespace_nowrap().text_ellipsis()
                    .child(format!("{} — {}", m.usage, m.detail)))
                .when(on, |d| d.child(keycap("⏎", cx)))
                .into_any_element()
        }));
        if let Some(detail) = detail {
            rows.push(div().pt_1().px_2().text_xs().text_color(p.muted).child(detail).into_any_element());
        }
        rows
    }

    /// Reply ids drawn in the active tab.
    pub(crate) fn shown_replies(&self) -> Vec<String> {
        let Some(feed) = &self.feed else { return vec![] };
        match self.tab {
            Tab::Chat => feed.threads.iter().take(40).flat_map(|t| t.replies.iter().map(|r| r.id.clone())).collect(),
            Tab::Replies => feed.replies.iter().take(60).map(|r| r.id.clone()).collect(),
            Tab::Page => vec![],
        }
    }

    /// Capture card ids drawn in the active tab.
    pub(crate) fn shown_captures(&self) -> Vec<String> {
        let Some(feed) = &self.feed else { return vec![] };
        if self.tab != Tab::Chat { return vec![]; }
        feed.threads.iter().take(40).filter_map(|t| t.capture.as_ref().map(|c| c.id.clone())).collect()
    }
}
