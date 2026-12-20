//! Native interpreter for `ui::Face` / `IRenderTree@1`.
//!
//! Mirrors `host/web/src/RenderTree.svelte` so one declarative node tree
//! emitted by a `.memex` page runs identically on browsers and native GPUI.

use serde::{Deserialize, Serialize};
use serde_json::Value;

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

    /// Whether this element kind is part of the `IRenderTree@1` core vocabulary.
    pub fn is_known_kind(&self) -> bool {
        matches!(
            self.el.as_str(),
            "vstack"
                | "hstack"
                | "card"
                | "text"
                | "heading"
                | "badge"
                | "button"
                | "item"
                | "input"
                | "toggle"
                | "progress"
                | "alert"
                | "table"
        )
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
pub fn render_tree_gpui(node: &RtNode, palette: crate::theme::Palette) -> gpui::AnyElement {
    use gpui::{IntoElement, ParentElement, Styled, div, px, rgb};

    let base_text = node.text.clone().unwrap_or_default();
    match node.el.as_str() {
        "hstack" => {
            let mut el = div().flex().flex_row().items_center();
            if let Some(g) = node.gap {
                el = el.gap(px(g));
            }
            if let Some(p) = node.pad {
                el = el.p(px(p));
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette));
            }
            el.into_any_element()
        }
        "card" => {
            let mut el = div()
                .flex()
                .flex_col()
                .bg(rgb(palette.surface))
                .border_1()
                .border_color(rgb(palette.border))
                .rounded(px(12.0))
                .p(px(node.pad.unwrap_or(12.0)));
            if let Some(g) = node.gap {
                el = el.gap(px(g));
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette));
            }
            el.into_any_element()
        }
        "heading" => div()
            .text_color(rgb(palette.fg))
            .font_weight(gpui::FontWeight::BOLD)
            .child(base_text)
            .into_any_element(),
        "badge" => div()
            .bg(rgb(palette.ok_bg))
            .text_color(rgb(palette.ok_fg))
            .rounded(px(999.0))
            .px(px(8.0))
            .py(px(2.0))
            .child(base_text)
            .into_any_element(),
        "button" | "item" => div()
            .bg(rgb(palette.surface_raised))
            .text_color(rgb(palette.fg))
            .border_1()
            .border_color(rgb(palette.border))
            .rounded(px(8.0))
            .px(px(10.0))
            .py(px(6.0))
            .child(base_text)
            .into_any_element(),
        _ => {
            let mut el = div().flex().flex_col().text_color(rgb(palette.fg));
            if let Some(g) = node.gap {
                el = el.gap(px(g));
            }
            if !base_text.is_empty() {
                el = el.child(base_text);
            }
            for k in &node.kids {
                el = el.child(render_tree_gpui(k, palette));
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
}
