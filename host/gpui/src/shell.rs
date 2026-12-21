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

use crate::doc_worker::WorkerEvent;
use crate::ext_client::{
    DaemonState, DaemonUpdate, DecisionItem, ExternalDaemonClient, SseFrame, TimelineRow,
};
use crate::prose_tile::ProseTileCache;
use crate::rendertree::{RtEvent, RtNode};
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

    pub fn prev(self) -> Self {
        match self {
            Self::AgentChat => Self::WorkspaceSplit,
            Self::NeedsYou => Self::AgentChat,
            Self::WorkspaceSplit => Self::NeedsYou,
        }
    }
}

/// Complete state of the zero-reader-chrome native desktop shell.
pub struct FullAppState {
    pub view: ActiveView,
    pub theme: ThemeKind,
    pub reader_chrome: bool,
    pub daemon_state: DaemonState,
    pub status_notice: Option<String>,
    pub last_rt_event: Option<RtEvent>,
    pub committed_rev: u64,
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

fn disconnected_render_tree() -> RtNode {
    RtNode {
        el: "card".into(),
        text: None,
        action: None,
        field: None,
        value: None,
        payload: None,
        style: Vec::new(),
        gap: Some(8.0),
        pad: Some(12.0),
        grow: false,
        disabled: false,
        title: Some("Workspace Disconnected".into()),
        testid: Some("gpui-disconnected-card".into()),
        kids: vec![RtNode {
            el: "alert".into(),
            text: Some(
                "No live daemon render tree attached. Start memex-agentsd or pass --daemon HOST:PORT."
                    .into(),
            ),
            action: None,
            field: None,
            value: None,
            payload: None,
            style: vec!["warn".into()],
            gap: None,
            pad: Some(10.0),
            grow: false,
            disabled: false,
            title: Some("DISCONNECTED".into()),
            testid: Some("gpui-disconnected-alert".into()),
            kids: Vec::new(),
        }],
    }
}

impl FullAppState {
    // r[impl native.gpui.full-app-mode]
    pub fn new() -> Self {
        Self {
            view: ActiveView::AgentChat,
            theme: ThemeKind::Charcoal,
            reader_chrome: false,
            daemon_state: DaemonState::Disconnected,
            status_notice: None,
            last_rt_event: None,
            committed_rev: 0,
            inbox_count: 0,
            tasks_done: 0,
            tasks_total: 0,
            tasks_expanded: false,
            active_workers: 0,
            timeline: Vec::new(),
            composer_text: String::new(),
            recording: false,
            recording_secs: 0,
            decisions: Vec::new(),
            decision_idx: 0,
            step_idx: 0,
            description_expanded: false,
            rope_card: RopeCard::new("card-main", ""),
            render_tree: disconnected_render_tree(),
            prose_cache: ProseTileCache::new(64),
            tty_pane: TtyPane::new(80, 24),
            shokado: ShokadoViewport::new(1920, 1080),
        }
    }

    /// Append text straight to the composer with 0ms debounce.
    pub fn push_composer_text(&mut self, text: &str) {
        self.composer_text.push_str(text);
    }

    /// Delete the last UTF-8 scalar from the composer buffer.
    pub fn pop_composer_char(&mut self) -> bool {
        self.composer_text.pop().is_some()
    }

    /// Submit composer text to the live loopback daemon. Fails honestly when
    /// disconnected rather than faking a delivered message.
    pub fn submit_composer_to(&mut self, client: &mut ExternalDaemonClient) -> Result<(), String> {
        let trimmed = self.composer_text.trim().to_owned();
        if trimmed.is_empty() {
            return Err("Message is empty".into());
        }
        if self.daemon_state != DaemonState::Connected {
            let msg = "Daemon disconnected — message not sent".to_owned();
            self.status_notice = Some(msg.clone());
            return Err(msg);
        }
        match client.send_message("home", &trimmed) {
            Ok(_) => {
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
                self.status_notice = None;
                Ok(())
            }
            Err(err) => {
                self.daemon_state = client.state;
                self.status_notice = Some(format!("Send failed: {err}"));
                Err(err)
            }
        }
    }

    /// Submit the selected option of the active decision to the loopback daemon.
    pub fn submit_active_decision_to(
        &mut self,
        client: &mut ExternalDaemonClient,
    ) -> Result<(), String> {
        if self.daemon_state != DaemonState::Connected {
            let msg = "Daemon disconnected — decision not submitted".to_owned();
            self.status_notice = Some(msg.clone());
            return Err(msg);
        }
        let Some(dec) = self.active_decision() else {
            return Err("No active decision".into());
        };
        let Some(step) = dec.steps.get(self.step_idx) else {
            return Err("No active decision step".into());
        };
        let Some(opt_idx) = step.selected_option else {
            let msg = "Select an option before submitting".to_owned();
            self.status_notice = Some(msg.clone());
            return Err(msg);
        };
        let Some(opt) = step.options.get(opt_idx) else {
            return Err("Selected option out of range".into());
        };
        let dec_number = dec.number;
        let opt_id = opt.id.clone();
        let has_more_steps = self.step_idx + 1 < dec.steps.len();

        match client.reply_decision(dec_number, &opt_id) {
            Ok(_) => {
                self.status_notice = Some(format!("Submitted #{dec_number} ({opt_id})"));
                if has_more_steps {
                    self.step_idx += 1;
                } else if self.decision_idx < self.decisions.len() {
                    self.decisions.remove(self.decision_idx);
                    self.inbox_count = self.decisions.len() as u32;
                    if self.decision_idx >= self.decisions.len() {
                        self.decision_idx = 0;
                    }
                    self.step_idx = 0;
                    self.description_expanded = false;
                }
                Ok(())
            }
            Err(err) => {
                self.daemon_state = client.state;
                self.status_notice = Some(format!("Decision reply failed: {err}"));
                Err(err)
            }
        }
    }

    /// Apply a background [`DaemonUpdate`] (connection state or SSE frame).
    /// Returns `true` when visible UI state changed and callers should notify GPUI.
    pub fn apply_daemon_update(&mut self, update: DaemonUpdate) -> bool {
        match update {
            DaemonUpdate::StateChanged(next) => {
                if self.daemon_state == next {
                    return false;
                }
                self.daemon_state = next;
                if next == DaemonState::Disconnected {
                    self.active_workers = 0;
                    self.status_notice = Some("Daemon disconnected".into());
                } else if next == DaemonState::Connected {
                    self.status_notice = None;
                }
                true
            }
            DaemonUpdate::SseEvent(frame) => self.apply_sse_frame(&frame),
        }
    }

    fn apply_sse_frame(&mut self, frame: &SseFrame) -> bool {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&frame.data) else {
            return false;
        };
        let kind = frame
            .event
            .as_deref()
            .or_else(|| val.get("kind").and_then(|v| v.as_str()))
            .unwrap_or("");
        match kind {
            "timeline" | "message" | "agent_event" => {
                if let Ok(row) = serde_json::from_value::<TimelineRow>(val.clone()) {
                    self.timeline.push(row);
                    return true;
                }
                if let Some(summary) = val
                    .get("summary")
                    .or_else(|| val.get("text"))
                    .and_then(|v| v.as_str())
                {
                    let id = val
                        .get("id")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned)
                        .or_else(|| frame.id.clone())
                        .unwrap_or_else(|| format!("ev-{}", self.timeline.len() + 1));
                    let detail = val
                        .get("detail")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned);
                    let timestamp = val
                        .get("timestamp")
                        .and_then(|v| v.as_str())
                        .unwrap_or("live")
                        .to_owned();
                    self.timeline.push(TimelineRow {
                        id,
                        kind: kind.to_owned(),
                        summary: summary.to_owned(),
                        detail,
                        timestamp,
                        collapsed: true,
                    });
                    return true;
                }
                false
            }
            "decision" | "needs_you" | "approval" => {
                if let Ok(item) = serde_json::from_value::<DecisionItem>(val) {
                    if let Some(existing) =
                        self.decisions.iter_mut().find(|d| d.number == item.number)
                    {
                        *existing = item;
                    } else {
                        self.decisions.push(item);
                    }
                    self.inbox_count = self.decisions.len() as u32;
                    return true;
                }
                false
            }
            "status" | "snapshot" | "tasks" => {
                let mut changed = false;
                if let Some(done) = val.get("tasks_done").and_then(|v| v.as_u64()) {
                    self.tasks_done = done as u32;
                    changed = true;
                }
                if let Some(total) = val.get("tasks_total").and_then(|v| v.as_u64()) {
                    self.tasks_total = total as u32;
                    changed = true;
                }
                if let Some(workers) = val.get("active_workers").and_then(|v| v.as_u64()) {
                    self.active_workers = workers as u32;
                    changed = true;
                }
                if let Some(inbox) = val.get("inbox_count").and_then(|v| v.as_u64()) {
                    self.inbox_count = inbox as u32;
                    changed = true;
                }
                changed
            }
            "render_tree" => {
                if let Ok(tree) = serde_json::from_value::<RtNode>(val) {
                    self.render_tree = tree;
                    return true;
                }
                false
            }
            "tty_line" => {
                if let Some(line) = val.get("line").and_then(|v| v.as_str()) {
                    self.tty_pane.push_line(line);
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    /// Apply a completed background [`WorkerEvent`] from [`crate::doc_worker::DocWorker`].
    pub fn apply_worker_event(&mut self, ev: WorkerEvent) -> bool {
        match ev {
            WorkerEvent::DeltaCommitted { rev, .. } => {
                if rev > self.committed_rev {
                    self.committed_rev = rev;
                    return true;
                }
                false
            }
            WorkerEvent::TileUnavailable { reason, .. } => {
                self.status_notice = Some(reason);
                true
            }
        }
    }

    /// Record and apply an interactive [`RtEvent`] dispatched from `render_tree_gpui`.
    pub fn handle_rt_event(&mut self, ev: RtEvent) {
        match &ev {
            RtEvent::Toggle { field, checked } => {
                set_node_bool_field(&mut self.render_tree, field, *checked);
                self.status_notice = Some(format!("Toggled {field} = {checked}"));
            }
            RtEvent::Click { action, .. } => {
                self.status_notice = Some(format!("Dispatched action: {action}"));
            }
            RtEvent::Input { field, value } => {
                set_node_str_field(&mut self.render_tree, field, value);
                self.status_notice = Some(format!("Focused input: {field}"));
            }
        }
        self.last_rt_event = Some(ev);
    }

    pub fn toggle_row(&mut self, idx: usize) {
        if let Some(row) = self.timeline.get_mut(idx) {
            row.collapsed = !row.collapsed;
        }
    }

    pub fn toggle_description(&mut self) {
        self.description_expanded = !self.description_expanded;
    }

    pub fn select_step(&mut self, idx: usize) {
        if let Some(dec) = self.active_decision() {
            if idx < dec.steps.len() {
                self.step_idx = idx;
            }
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

fn set_node_bool_field(node: &mut RtNode, field: &str, checked: bool) {
    if node.field.as_deref() == Some(field) {
        node.value = Some(serde_json::Value::Bool(checked));
    }
    for kid in &mut node.kids {
        set_node_bool_field(kid, field, checked);
    }
}

fn set_node_str_field(node: &mut RtNode, field: &str, value: &str) {
    if node.field.as_deref() == Some(field) {
        node.value = Some(serde_json::Value::String(value.to_owned()));
    }
    for kid in &mut node.kids {
        set_node_str_field(kid, field, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext_client::{DecisionOption, DecisionStep};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    // r[verify native.gpui.full-app-mode]
    #[test]
    fn full_app_mode_starts_honestly_disconnected_with_zero_demo_data() {
        let mut st = FullAppState::new();
        assert!(!st.reader_chrome);
        assert_eq!(st.daemon_state, DaemonState::Disconnected);
        assert_eq!(st.inbox_count, 0);
        assert_eq!(st.tasks_done, 0);
        assert_eq!(st.tasks_total, 0);
        assert_eq!(st.active_workers, 0);
        assert!(st.timeline.is_empty());
        assert!(st.decisions.is_empty());
        assert_eq!(st.header_badge_text(), "No decisions pending");
        assert!(st.rope_card.text().is_empty());

        assert_eq!(st.view, ActiveView::AgentChat);
        st.view = st.view.next();
        assert_eq!(st.view, ActiveView::NeedsYou);
        st.view = st.view.next();
        assert_eq!(st.view, ActiveView::WorkspaceSplit);
        st.view = st.view.prev();
        assert_eq!(st.view, ActiveView::NeedsYou);
        st.view = st.view.prev();
        assert_eq!(st.view, ActiveView::AgentChat);
    }

    #[test]
    fn sse_events_populate_live_timeline_decisions_and_tasks() {
        let mut st = FullAppState::new();
        assert!(st.apply_daemon_update(DaemonUpdate::StateChanged(DaemonState::Connected)));
        assert_eq!(st.daemon_state, DaemonState::Connected);

        let status_frame = SseFrame {
            id: Some("1".into()),
            event: Some("status".into()),
            data: r#"{"tasks_done":2,"tasks_total":5,"active_workers":1}"#.into(),
        };
        assert!(st.apply_daemon_update(DaemonUpdate::SseEvent(status_frame)));
        assert_eq!(st.tasks_done, 2);
        assert_eq!(st.tasks_total, 5);
        assert_eq!(st.active_workers, 1);

        let timeline_frame = SseFrame {
            id: Some("2".into()),
            event: Some("agent_event".into()),
            data: r#"{"summary":"Built artifact","detail":"0 errors","timestamp":"10:01"}"#.into(),
        };
        assert!(st.apply_daemon_update(DaemonUpdate::SseEvent(timeline_frame)));
        assert_eq!(st.timeline.len(), 1);
        assert_eq!(st.timeline[0].summary, "Built artifact");

        let decision = DecisionItem {
            number: 42,
            title: "Ship native handlers".into(),
            description: "Confirm live wiring".into(),
            status: "Needs you".into(),
            chat_label: "Home".into(),
            steps: vec![DecisionStep {
                tab_label: "Step 1".into(),
                question: "Proceed?".into(),
                options: vec![
                    DecisionOption {
                        id: "yes".into(),
                        label: "Yes".into(),
                        recommended: true,
                        is_other: false,
                    },
                    DecisionOption {
                        id: "no".into(),
                        label: "No".into(),
                        recommended: false,
                        is_other: false,
                    },
                ],
                selected_option: Some(0),
            }],
        };
        let dec_frame = SseFrame {
            id: Some("3".into()),
            event: Some("decision".into()),
            data: serde_json::to_string(&decision).expect("serialize decision"),
        };
        assert!(st.apply_daemon_update(DaemonUpdate::SseEvent(dec_frame)));
        assert_eq!(st.inbox_count, 1);
        assert_eq!(st.header_badge_text(), "#42 · 1 of 1 · Needs you");
    }

    #[test]
    fn disconnected_submit_refuses_fake_delivery_and_connected_posts_real_http() {
        let mut st = FullAppState::new();
        let mut offline_client = ExternalDaemonClient::new("127.0.0.1:1", None);
        st.push_composer_text("Run checks");
        let err = st
            .submit_composer_to(&mut offline_client)
            .expect_err("must fail while disconnected");
        assert!(err.contains("disconnected"));
        assert!(st.timeline.is_empty());
        assert_eq!(st.composer_text, "Run checks");

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("addr").to_string();
        let server = thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"ok\":true}";
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
            let _ = stream.shutdown(std::net::Shutdown::Write);
        });

        let mut live_client = ExternalDaemonClient::new(addr, None);
        st.daemon_state = DaemonState::Connected;
        st.submit_composer_to(&mut live_client)
            .expect("live loopback submit succeeds");
        let _ = server.join();
        assert!(st.composer_text.is_empty());
        assert_eq!(st.timeline.last().unwrap().summary, "Run checks");
    }
}
