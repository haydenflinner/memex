//! Full-App Mode shell state for the three zero-reader-chrome views:
//!
//! 1. **Agent Chat** — full-screen timeline, sticky `Tasks` and `N workers >`
//!    pills, and a 0ms-debounce multiline/voice composer.
//! 2. **Needs you** — full-screen decision deck with `#N · 1 of K · Needs you`,
//!    collapsible description, `Status`/`Chat` pills, `Step 1|2` tabs,
//!    full-width `Recommended` radio cards + `Other`, and `Not now | 1/N | Skip`.
//! 3. **Workspace Split** — live `.memex` `IRenderTree@1` card, 0ms-debounce
//!    `RopeCard`, async Typst prose cache, in-process `TtyPane`, and zero-copy
//!    `ShokadoViewport`.

use crate::ext_client::{DaemonState, DecisionItem, DecisionOption, DecisionStep, TimelineRow};
use crate::prose_tile::ProseTileCache;
use crate::rendertree::RtNode;
use crate::rope_card::RopeCard;
use crate::shokado_view::ShokadoViewport;
use crate::theme::ThemeKind;
use crate::tty_pane::TtyPane;

/// Active Full-App Mode screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ActiveView {
    #[default]
    AgentChat,
    NeedsYou,
    WorkspaceSplit,
}

impl ActiveView {
    pub fn title(self) -> &'static str {
        match self {
            Self::AgentChat => "Home",
            Self::NeedsYou => "Needs you",
            Self::WorkspaceSplit => "Workspace",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::AgentChat => Self::NeedsYou,
            Self::NeedsYou => Self::WorkspaceSplit,
            Self::WorkspaceSplit => Self::AgentChat,
        }
    }
}

/// Complete state of the zero-reader-chrome native desktop shell.
pub struct FullAppState {
    pub view: ActiveView,
    pub theme: ThemeKind,
    pub reader_chrome: bool,
    pub daemon_state: DaemonState,
    pub inbox_count: u32,
    pub tasks_done: u32,
    pub tasks_total: u32,
    pub tasks_expanded: bool,
    pub active_workers: u32,
    pub timeline: Vec<TimelineRow>,
    pub composer_text: String,
    pub recording: bool,
    pub recording_secs: u32,
    pub decisions: Vec<DecisionItem>,
    pub decision_idx: usize,
    pub step_idx: usize,
    pub description_expanded: bool,
    pub rope_card: RopeCard,
    pub render_tree: RtNode,
    pub prose_cache: ProseTileCache,
    pub tty_pane: TtyPane,
    pub shokado: ShokadoViewport,
}

impl Default for FullAppState {
    fn default() -> Self {
        Self::new()
    }
}

impl FullAppState {
    // r[impl native.gpui.full-app-mode]
    pub fn new() -> Self {
        let sample_tree = RtNode::from_json(
            r#"{
                "el": "hstack",
                "gap": 8,
                "kids": [
                    { "el": "text", "text": "0" },
                    { "el": "button", "text": "Count", "action": "CountBox::bump" }
                ]
            }"#,
        )
        .unwrap_or(RtNode {
            el: "vstack".into(),
            text: None,
            action: None,
            field: None,
            value: None,
            payload: None,
            style: Vec::new(),
            gap: None,
            pad: None,
            grow: false,
            disabled: false,
            title: None,
            testid: None,
            kids: Vec::new(),
        });

        let seed_code = "struct CountBox { count: int = 0 }\n\nfn bump(c: CountBox) -> CountBox {\n    CountBox { count = c.count + 1 }\n}\n";

        Self {
            view: ActiveView::AgentChat,
            theme: ThemeKind::Charcoal,
            reader_chrome: false,
            daemon_state: DaemonState::Disconnected,
            inbox_count: 0,
            tasks_done: 3,
            tasks_total: 3,
            tasks_expanded: false,
            active_workers: 3,
            timeline: vec![
                TimelineRow {
                    id: "ev-1".into(),
                    kind: "moved".into(),
                    summary: "Moved Native GPUI shell to In progress".into(),
                    detail: Some("Zero reader chrome, direct GPU swapchain.".into()),
                    timestamp: "9:03 PM".into(),
                    collapsed: true,
                },
                TimelineRow {
                    id: "ev-2".into(),
                    kind: "worked".into(),
                    summary: "Worked for 20s".into(),
                    detail: Some("Ready for input at 120 Hz pacing.".into()),
                    timestamp: "9:12 PM".into(),
                    collapsed: true,
                },
            ],
            composer_text: String::new(),
            recording: false,
            recording_secs: 0,
            decisions: vec![DecisionItem {
                number: 383,
                title: "Native GPUI (1-frame GPU-composited) Memex shell & direct Shokado swapchain"
                    .into(),
                description: "Run editing, scrolling, terminal rendering, and direct Shokado viewports in one native process with zero reader chrome."
                    .into(),
                status: "Needs you".into(),
                chat_label: "Home Chat".into(),
                steps: vec![
                    DecisionStep {
                        tab_label: "Step 1".into(),
                        question: "Approve Option C (host/gpui + host/agents + zero-copy Shokado)?"
                            .into(),
                        options: vec![
                            DecisionOption {
                                id: "opt-c".into(),
                                label: "Approve Option C (Metal AIR/IOSurface & DX12/DXIL)".into(),
                                recommended: true,
                                is_other: false,
                            },
                            DecisionOption {
                                id: "opt-wait".into(),
                                label: "Hold until daily shell checks settle".into(),
                                recommended: false,
                                is_other: false,
                            },
                            DecisionOption {
                                id: "opt-other".into(),
                                label: "Other".into(),
                                recommended: false,
                                is_other: true,
                            },
                        ],
                        selected_option: Some(0),
                    },
                    DecisionStep {
                        tab_label: "Step 2".into(),
                        question: "Enable 120 Hz latency benchmark gate in Phase 2?".into(),
                        options: vec![
                            DecisionOption {
                                id: "opt-yes".into(),
                                label: "Require p50 <= 8.5 ms and 0 readback bytes".into(),
                                recommended: true,
                                is_other: false,
                            },
                            DecisionOption {
                                id: "opt-other-2".into(),
                                label: "Other".into(),
                                recommended: false,
                                is_other: true,
                            },
                        ],
                        selected_option: Some(0),
                    },
                ],
            }],
            decision_idx: 0,
            step_idx: 0,
            description_expanded: false,
            rope_card: RopeCard::new("card-main", seed_code),
            render_tree: sample_tree,
            prose_cache: ProseTileCache::new(64),
            tty_pane: TtyPane::new(80, 24),
            shokado: ShokadoViewport::new(1920, 1080),
        }
    }

    /// Append text straight to the composer with 0ms debounce.
    pub fn push_composer_text(&mut self, text: &str) {
        self.composer_text.push_str(text);
    }

    /// Submit composer text as a new timeline entry and clear the box.
    pub fn send_composer(&mut self) -> bool {
        let trimmed = self.composer_text.trim().to_owned();
        if trimmed.is_empty() {
            return false;
        }
        let id = format!("msg-{}", self.timeline.len() + 1);
        self.timeline.push(TimelineRow {
            id,
            kind: "user".into(),
            summary: trimmed,
            detail: None,
            timestamp: "now".into(),
            collapsed: false,
        });
        self.composer_text.clear();
        self.recording = false;
        self.recording_secs = 0;
        true
    }

    pub fn toggle_row(&mut self, idx: usize) {
        if let Some(row) = self.timeline.get_mut(idx) {
            row.collapsed = !row.collapsed;
        }
    }

    pub fn active_decision(&self) -> Option<&DecisionItem> {
        self.decisions.get(self.decision_idx)
    }

    pub fn active_decision_mut(&mut self) -> Option<&mut DecisionItem> {
        self.decisions.get_mut(self.decision_idx)
    }

    pub fn select_option(&mut self, opt_idx: usize) {
        let step_i = self.step_idx;
        if let Some(dec) = self.active_decision_mut() {
            if let Some(step) = dec.steps.get_mut(step_i) {
                if opt_idx < step.options.len() {
                    step.selected_option = Some(opt_idx);
                }
            }
        }
    }

    pub fn next_step(&mut self) {
        if let Some(dec) = self.active_decision() {
            if self.step_idx + 1 < dec.steps.len() {
                self.step_idx += 1;
            }
        }
    }

    pub fn skip_decision(&mut self) {
        if self.decisions.is_empty() {
            return;
        }
        self.decision_idx = (self.decision_idx + 1) % self.decisions.len();
        self.step_idx = 0;
        self.description_expanded = false;
    }

    pub fn header_badge_text(&self) -> String {
        if let Some(dec) = self.active_decision() {
            format!(
                "#{} · {} of {} · {}",
                dec.number,
                self.decision_idx + 1,
                self.decisions.len().max(1),
                dec.status
            )
        } else {
            "No decisions pending".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify native.gpui.full-app-mode]
    #[test]
    fn full_app_mode_has_zero_reader_chrome_and_cycles_views() {
        let mut st = FullAppState::new();
        assert!(!st.reader_chrome);
        assert_eq!(st.view, ActiveView::AgentChat);
        st.view = st.view.next();
        assert_eq!(st.view, ActiveView::NeedsYou);
        assert!(st.header_badge_text().contains("#383 · 1 of 1 · Needs you"));
        st.view = st.view.next();
        assert_eq!(st.view, ActiveView::WorkspaceSplit);
        st.view = st.view.next();
        assert_eq!(st.view, ActiveView::AgentChat);
    }

    #[test]
    fn composer_send_and_decision_step_selection() {
        let mut st = FullAppState::new();
        assert!(!st.send_composer());
        st.push_composer_text("Run latency bench");
        assert!(st.send_composer());
        assert!(st.composer_text.is_empty());
        assert_eq!(st.timeline.last().unwrap().summary, "Run latency bench");

        st.select_option(1);
        assert_eq!(
            st.active_decision().unwrap().steps[0].selected_option,
            Some(1)
        );
        st.next_step();
        assert_eq!(st.step_idx, 1);
    }
}
