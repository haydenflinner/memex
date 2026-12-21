//! Native interpreter for `ui::Face` / `IRenderTree@1`.
//!
//! Mirrors `host/web/src/RenderTree.svelte` so one declarative node tree
//! emitted by a `.memex` page runs identically on browsers and native GPUI.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Exhaustive `IRenderTree@1` element vocabulary supported by `render_tree_gpui`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RtKind {
    VStack,
    HStack,
    Card,
    Text,
    Heading,
    Badge,
    Button,
    Item,
    Input,
    Toggle,
    Progress,
    Alert,
    Table,
    Unknown,
}

impl RtKind {
    /// All 13 canonical `IRenderTree@1` element kind names.
    pub const ALL_KNOWN: [&'static str; 13] = [
        "vstack", "hstack", "card", "text", "heading", "badge", "button", "item", "input",
        "toggle", "progress", "alert", "table",
    ];
}

/// Declarative `IRenderTree@1` node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RtNode {
    pub el: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub value: Option<Value>,
    #[serde(default)]
    pub payload: Option<Value>,
    #[serde(default)]
    pub style: Vec<String>,
    #[serde(default)]
    pub gap: Option<f32>,
    #[serde(default)]
    pub pad: Option<f32>,
    #[serde(default)]
    pub grow: bool,
    #[serde(default)]
    pub disabled: bool,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub testid: Option<String>,
    #[serde(default)]
    pub kids: Vec<RtNode>,
}

impl RtNode {
    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }

    /// Count total nodes in this subtree for layout budgeting.
    pub fn node_count(&self) -> usize {
        1 + self.kids.iter().map(RtNode::node_count).sum::<usize>()
    }

    /// Flatten supported interactive controls for accessibility / dispatch checks.
    pub fn interactive_actions(&self, out: &mut Vec<String>) {
        if !self.disabled {
            if let Some(ref a) = self.action {
                out.push(a.clone());
            } else if let Some(ref f) = self.field {
                out.push(format!("field:{f}"));
            }
        }
        for k in &self.kids {
            k.interactive_actions(out);
        }
    }

    /// Classify this node into one of the 13 canonical `IRenderTree@1` kinds.
    pub fn kind(&self) -> RtKind {
        match self.el.as_str() {
            "vstack" => RtKind::VStack,
            "hstack" => RtKind::HStack,
            "card" => RtKind::Card,
            "text" => RtKind::Text,
            "heading" => RtKind::Heading,
            "badge" => RtKind::Badge,
            "button" => RtKind::Button,
            "item" => RtKind::Item,
            "input" => RtKind::Input,
            "toggle" => RtKind::Toggle,
            "progress" => RtKind::Progress,
            "alert" => RtKind::Alert,
            "table" => RtKind::Table,
            _ => RtKind::Unknown,
        }
    }

    /// Whether this element kind is part of the `IRenderTree@1` core vocabulary.
    pub fn is_known_kind(&self) -> bool {
        self.kind() != RtKind::Unknown
    }

    /// Normalized `[0.0, 1.0]` ratio for `progress` nodes.
    pub fn progress_ratio(&self) -> f32 {
        let raw = self
            .value
            .as_ref()
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
            })
            .unwrap_or(0.0);
        let normalized = if raw > 1.0 { raw / 100.0 } else { raw };
        (normalized as f32).clamp(0.0, 1.0)
    }

    /// Checked state for `toggle` nodes.
    pub fn is_checked(&self) -> bool {
        self.value
            .as_ref()
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }

    /// Extract structured row cells for `table` nodes from JSON `value` arrays
    /// or child node rows.
    pub fn table_rows(&self) -> Vec<Vec<String>> {
        if let Some(arr) = self.value.as_ref().and_then(Value::as_array) {
            let mut rows = Vec::with_capacity(arr.len());
            for row in arr {
                if let Some(cells) = row.as_array() {
                    rows.push(
                        cells
                            .iter()
                            .map(|c| {
                                c.as_str()
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| c.to_string())
                            })
                            .collect(),
                    );
                } else {
                    rows.push(vec![row
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| row.to_string())]);
                }
            }
            return rows;
        }
        self.kids
            .iter()
            .map(|row| {
                if row.kids.is_empty() {
                    vec![row.text.clone().unwrap_or_default()]
                } else {
                    row.kids
                        .iter()
                        .map(|c| c.text.clone().unwrap_or_default())
                        .collect()
                }
            })
            .collect()
    }
}

/// Event emitted when a user clicks, types, or toggles a rendered node.
#[derive(Clone, Debug, PartialEq)]
pub enum RtEvent {
    Click {
        action: String,
        payload: Option<Value>,
    },
    Input {
        field: String,
        value: String,
    },
    Toggle {
        field: String,
        checked: bool,
    },
}

/// Dispatch an interaction on a node into a typed [`RtEvent`].
pub fn dispatch_node(node: &RtNode, input_override: Option<&str>) -> Option<RtEvent> {
    if node.disabled {
        return None;
    }
    match node.el.as_str() {
        "button" | "item" => node.action.as_ref().map(|a| RtEvent::Click {
            action: a.clone(),
            payload: node.payload.clone(),
        }),
        "input" => node.field.as_ref().map(|f| RtEvent::Input {
            field: f.clone(),
            value: input_override
                .map(str::to_owned)
                .or_else(|| {
                    node.value
                        .as_ref()
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .unwrap_or_default(),
        }),
        "toggle" => node.field.as_ref().map(|f| {
            let cur = node
                .value
                .as_ref()
                .and_then(Value::as_bool)
                .unwrap_or(false);
            RtEvent::Toggle {
                field: f.clone(),
                checked: !cur,
            }
        }),
        _ => None,
    }
}

#[cfg(feature = "gpui")]
pub fn render_tree_gpui(
    node: &RtNode,
    palette: crate::theme::Palette,
    on_event: std::sync::Arc<dyn Fn(RtEvent, &mut gpui::Window, &mut gpui::App) + 'static>,
) -> gpui::AnyElement {
    use gpui::{
        div, px, relative, rgb, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
    };

    let base_text = node.text.clone().unwrap_or_default();
    let has_style = |name: &str| node.style.iter().any(|s| s == name);

    match node.kind() {
        RtKind::VStack => {
            let mut el = div().flex().flex_col();
            if node.grow {
                el = el.flex_1();
            }
            if let Some(g) = node.gap {
                el = el.gap(px(g));
            }
            if let Some(p) = node.pad {
                el = el.p(px(p));
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
        RtKind::HStack => {
            let mut el = div().flex().flex_row().items_center();
            if node.grow {
                el = el.flex_1();
            }
            if let Some(g) = node.gap {
                el = el.gap(px(g));
            }
            if let Some(p) = node.pad {
                el = el.p(px(p));
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
        RtKind::Card => {
            let mut el = div()
                .flex()
                .flex_col()
                .bg(rgb(palette.surface))
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(px(12.0))
                .p(px(node.pad.unwrap_or(12.0)));
            if node.grow {
                el = el.flex_1();
            }
            if let Some(g) = node.gap {
                el = el.gap(px(g));
            }
            if let Some(ref title) = node.title {
                el = el.child(
                    div()
                        .text_color(rgb(palette.fg))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(title.clone()),
                );
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
        RtKind::Text => {
            let fg = if has_style("muted") {
                palette.fg_muted
            } else if has_style("warn") {
                palette.warn_fg
            } else if has_style("danger") {
                palette.danger
            } else {
                palette.fg
            };
            let mut el = div().text_color(rgb(fg));
            if !base_text.is_empty() {
                el = el.child(base_text);
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
        RtKind::Heading => div()
            .text_color(rgb(palette.fg))
            .font_weight(gpui::FontWeight::BOLD)
            .child(base_text)
            .into_any_element(),
        RtKind::Badge => {
            let (bg, fg) = if has_style("warn") {
                (palette.surface_raised, palette.warn_fg)
            } else if has_style("danger") {
                (palette.surface_raised, palette.danger)
            } else {
                (palette.ok_bg, palette.ok_fg)
            };
            div()
                .bg(rgb(bg))
                .text_color(rgb(fg))
                .rounded(px(999.0))
                .px(px(8.0))
                .py(px(2.0))
                .child(base_text)
                .into_any_element()
        }
        RtKind::Button | RtKind::Item => {
            let mut el = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .bg(rgb(palette.surface_raised))
                .text_color(rgb(if node.disabled {
                    palette.fg_muted
                } else {
                    palette.fg
                }))
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(px(8.0))
                .px(px(10.0))
                .py(px(6.0));
            if node.disabled {
                el = el.opacity(0.5);
            } else if let Some(ev) = dispatch_node(node, None) {
                let cb = on_event.clone();
                el = el
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cb(ev.clone(), window, cx);
                    });
            }
            if !base_text.is_empty() {
                el = el.child(base_text);
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
        RtKind::Input => {
            let current = node
                .value
                .as_ref()
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let display = if current.is_empty() {
                if !base_text.is_empty() {
                    base_text
                } else {
                    node.title
                        .clone()
                        .or_else(|| node.field.clone())
                        .unwrap_or_else(|| "Input".to_owned())
                }
            } else {
                current.clone()
            };
            let mut el = div()
                .flex()
                .flex_row()
                .items_center()
                .bg(rgb(palette.bg))
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .text_color(rgb(if current.is_empty() || node.disabled {
                    palette.fg_muted
                } else {
                    palette.fg
                }))
                .child(display);
            if node.disabled {
                el = el.opacity(0.5);
            } else if let Some(ev) = dispatch_node(node, None) {
                let cb = on_event.clone();
                el = el
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cb(ev.clone(), window, cx);
                    });
            }
            el.into_any_element()
        }
        RtKind::Toggle => {
            let checked = node.is_checked();
            let indicator = if checked { "[x]" } else { "[ ]" };
            let mut el = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .bg(rgb(palette.surface_raised))
                .border_1()
                .border_color(rgb(if checked {
                    palette.accent
                } else {
                    palette.border
                }))
                .rounded(px(8.0))
                .px(px(10.0))
                .py(px(6.0))
                .child(
                    div()
                        .text_color(rgb(if checked {
                            palette.ok_fg
                        } else {
                            palette.fg_muted
                        }))
                        .child(indicator),
                )
                .child(
                    div()
                        .text_color(rgb(if node.disabled {
                            palette.fg_muted
                        } else {
                            palette.fg
                        }))
                        .child(base_text),
                );
            if node.disabled {
                el = el.opacity(0.5);
            } else if let Some(ev) = dispatch_node(node, None) {
                let cb = on_event.clone();
                el = el
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                        cb(ev.clone(), window, cx);
                    });
            }
            el.into_any_element()
        }
        RtKind::Progress => {
            let ratio = node.progress_ratio();
            let pct_label = if base_text.is_empty() {
                format!("{}%", (ratio * 100.0).round() as u32)
            } else {
                base_text
            };
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .w_full()
                .child(div().text_color(rgb(palette.fg_muted)).child(pct_label))
                .child(
                    div()
                        .w_full()
                        .h(px(8.0))
                        .bg(rgb(palette.bg))
                        .border_1()
                        .border_color(rgb(palette.border))
                        .rounded(px(999.0))
                        .overflow_hidden()
                        .child(div().h(px(8.0)).w(relative(ratio)).bg(rgb(palette.accent))),
                )
                .into_any_element()
        }
        RtKind::Alert => {
            let accent = if has_style("danger") || has_style("error") {
                palette.danger
            } else if has_style("ok") || has_style("success") {
                palette.ok_fg
            } else {
                palette.warn_fg
            };
            let mut el = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .bg(rgb(palette.surface_raised))
                .border_1()
                .border_color(rgb(accent))
                .rounded(px(10.0))
                .p(px(node.pad.unwrap_or(10.0)));
            if let Some(ref title) = node.title {
                el = el.child(
                    div()
                        .text_color(rgb(accent))
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(title.clone()),
                );
            }
            if !base_text.is_empty() {
                el = el.child(div().text_color(rgb(palette.fg)).child(base_text));
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
        RtKind::Table => {
            let mut el = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .bg(rgb(palette.surface))
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(px(8.0))
                .p(px(node.pad.unwrap_or(8.0)));
            for (r_idx, row) in node.table_rows().into_iter().enumerate() {
                let mut tr = div()
                    .flex()
                    .flex_row()
                    .gap(px(12.0))
                    .py(px(4.0))
                    .border_b_1()
                    .border_color(rgb(palette.border));
                for cell in row {
                    let mut td = div().flex_1().text_color(rgb(if r_idx == 0 {
                        palette.fg
                    } else {
                        palette.fg_muted
                    }));
                    if r_idx == 0 {
                        td = td.font_weight(gpui::FontWeight::SEMIBOLD);
                    }
                    tr = tr.child(td.child(cell));
                }
                el = el.child(tr);
            }
            el.into_any_element()
        }
        RtKind::Unknown => {
            let mut el = div().flex().flex_col().text_color(rgb(palette.fg_muted));
            if !base_text.is_empty() {
                el = el.child(base_text);
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette, on_event.clone()));
            }
            el.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_dispatch_counter_tree() {
        let raw = r#"{
            "el": "hstack",
            "gap": 8,
            "kids": [
                { "el": "text", "text": "42" },
                { "el": "button", "text": "Count", "action": "CountBox::bump" },
                { "el": "toggle", "text": "Live", "field": "live", "value": false }
            ]
        }"#;
        let tree = RtNode::from_json(raw).expect("parse render tree");
        assert!(tree.is_known_kind());
        assert_eq!(tree.node_count(), 4);
        let mut actions = Vec::new();
        tree.interactive_actions(&mut actions);
        assert_eq!(actions, vec!["CountBox::bump", "field:live"]);

        let click = dispatch_node(&tree.kids[1], None).expect("click event");
        assert_eq!(
            click,
            RtEvent::Click {
                action: "CountBox::bump".into(),
                payload: None,
            }
        );
        let toggle = dispatch_node(&tree.kids[2], None).expect("toggle event");
        assert_eq!(
            toggle,
            RtEvent::Toggle {
                field: "live".into(),
                checked: true,
            }
        );
    }

    #[test]
    fn all_thirteen_rtnode_kinds_classify_and_dispatch_honestly() {
        let mut seen = Vec::new();
        for kind_name in RtKind::ALL_KNOWN {
            let raw = serde_json::json!({ "el": kind_name }).to_string();
            let node = RtNode::from_json(&raw).expect("parse kind");
            assert!(node.is_known_kind(), "expected known kind: {kind_name}");
            assert_ne!(node.kind(), RtKind::Unknown);
            seen.push(node.kind());
        }
        assert_eq!(seen.len(), 13);

        let disabled_btn =
            RtNode::from_json(r#"{"el":"button","text":"Send","action":"send","disabled":true}"#)
                .expect("disabled btn");
        assert!(dispatch_node(&disabled_btn, None).is_none());

        let item = RtNode::from_json(
            r#"{"el":"item","text":"Row 1","action":"open_row","payload":{"id":7}}"#,
        )
        .expect("item");
        assert_eq!(
            dispatch_node(&item, None),
            Some(RtEvent::Click {
                action: "open_row".into(),
                payload: Some(serde_json::json!({"id": 7})),
            })
        );

        let input = RtNode::from_json(r#"{"el":"input","field":"query","value":"initial"}"#)
            .expect("input");
        assert_eq!(
            dispatch_node(&input, Some("typed")),
            Some(RtEvent::Input {
                field: "query".into(),
                value: "typed".into(),
            })
        );

        let progress = RtNode::from_json(r#"{"el":"progress","value":75}"#).expect("progress");
        assert!((progress.progress_ratio() - 0.75).abs() < 1e-6);

        let table = RtNode::from_json(r#"{"el":"table","value":[["Col A","Col B"],["v1","v2"]]}"#)
            .expect("table");
        assert_eq!(
            table.table_rows(),
            vec![
                vec!["Col A".to_owned(), "Col B".to_owned()],
                vec!["v1".to_owned(), "v2".to_owned()],
            ]
        );
    }
}
