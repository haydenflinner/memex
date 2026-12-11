//! `widget` cards as `let`s, the way the app's compile sees a page.
//!
//! The app puts the widget `let`s ahead of a page's own source before it
//! compiles, so a code card may read a slider's value by the widget's
//! name. The grammar and the `let`s are `literate_page::widgets`, the
//! one implementation the web also reaches through wasm (H11).

use literate_page::Card;
#[cfg(test)]
use literate_page::widgets::binds;

/// The `let` block for the page's widget cards, `""` when there are none.
/// A name the page already binds, or an earlier widget, wins.
// r[impl program.assembly]
pub fn widget_lets(cards: &[Card], own: &str) -> String {
    literate_page::widgets::widget_lets(cards.iter().map(|c| (c.kind.as_str(), c.text.as_str())), own)
}

/// The program the app compiles for a page: widget `let`s, a blank
/// line, then the page's own source.
pub fn page_program(cards: &[Card], own: &str) -> String {
    page_program_parts(cards, own).0
}

/// [`page_program`] and the length of the generated block in front of
/// the page's own text (the splice's `pre_len`; 0 with no widgets).
// r[impl program.assembly.head]
pub fn page_program_parts(cards: &[Card], own: &str) -> (String, usize) {
    let lets = widget_lets(cards, own);
    if lets.is_empty() {
        (own.to_string(), 0)
    } else {
        (format!("{lets}\n\n{own}"), lets.len() + 2)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(kind: &str, text: &str) -> Card {
        Card {
            id: String::new(),
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            kind: kind.into(),
            text: text.into(),
            rot: 0.0,
            m: None,
            crop: None,
            hidden: false,
            opacity: 1.0,
            internal: false,
            script: String::new(),
            props: Default::default(),
        }
    }

    // r[verify program.assembly]
    #[test]
    fn widget_cards_become_lets_like_the_app() {
        let cards = [
            card("widget", "a10\nnumber 50..550 = 141"),
            card("widget", "rate\nnumber 0..1 step 0.1 = 0.5"),
            card("widget", "status\ndropdown [open, done] = done"),
            card("widget", "ok\ncheck = true"),
            card("widget", "tags\nmulti [a, b, c] = a, c"),
            card("widget", "note\narea = \"one\\ntwo\""),
            card("widget", "draft\nform → orders\n  item: text = \"pen\"\n  qty: number = 5"),
            card("widget", "a10\nnumber 0..9 = 1"), // a second a10: the first wins
            card("widget", "taken\nnumber 0..9 = 1"), // the page binds it
            card("widget", "not a widget\nnumber = 1"),
            card("code", "let x = 1"),
        ];
        let own = "let taken = 3\nlet y = a10 + 1";
        let got = widget_lets(&cards, own);
        assert_eq!(
            got,
            [
                "let a10 = 141",
                "let rate = 0.5",
                "let status = \"done\"",
                "let ok = true",
                "let tags: [str] = [\"a\", \"c\"]",
                "let note = \"one\\ntwo\"",
                "struct __wgt_draft { item: str, qty: int }",
                "let draft = __wgt_draft { item = \"pen\", qty = 5 }",
            ]
            .join("\n")
        );
        assert_eq!(page_program(&cards, own), format!("{got}\n\n{own}"));
        assert_eq!(page_program(&[card("code", "let x = 1")], "let x = 1"), "let x = 1");
        assert_eq!(widget_lets(&[card("widget", "n\nnumber 0..9 = ")], ""), "let n = null");
    }

    #[test]
    fn binds_matches_whole_words() {
        assert!(binds("let a10 = 1", "a10"));
        assert!(binds("fn a10() {}", "a10"));
        assert!(!binds("let a100 = 1", "a10"));
        assert!(!binds("outlet a10 = 1", "a10"));
        assert!(!binds("let x = a10", "a10"));
    }
}
