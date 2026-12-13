//! The splice: a page's program text, made from its own text and the
//! pages it includes. One implementation for every host
//! (r[impl include.twin]): the headless evaluator (`literate_eval::
//! splice_program`), the thin body (through eval) and the browser
//! (through the lite wasm module, `directiveSplice`).
//!
//! A page includes another page in one of two ways:
//!
//! - **Import**, `use "kit";`. The page's definitions are visible to the
//!   whole program. Wherever the line sits, the page is spliced ahead of
//!   the includer, in dependency order. Its top level never runs in the
//!   includer: the evaluator's slice (`imports::slice`, `use.defs`)
//!   keeps its definitions and the `let`s they read.
//! - **Embed**, `embed "slide";`. The page's whole text lands at that
//!   spot: after the card that holds the line, or after the line where
//!   there are no cards. Its top level runs in sequence with the
//!   includer's, checks included. Its own `use` lines are imports of
//!   the program; its own `embed` lines embed in place inside it.
//!
//! `use "kit" as k;` imports the page as the module `k`: its text opens
//! with `module k; ` on its first line (so its line numbers stay as
//! written), and the compiler solves that region as a module
//! (`lina.use.page.as`): `k::item` reaches its `pub` items, and its names
//! never collide with another kit's. A page imported bare and as `k` is
//! spliced once for each form.
//!
//! Each included text sits under a `//# page: NAME` mark and ends with a
//! blank line. The includer's own text sits under unnamed marks. An
//! embedded page cut by an embed of its own resumes under its own mark
//! again. A page is spliced once: an import seen twice is one import,
//! and an embed seen twice, an embed loop or a page both imported and
//! embedded is an error in [`Splice::errors`].

use std::collections::HashMap;

use crate::directives::{include_lines, include_sites};

/// Pages one splice may pull in. Real programs include tens of pages,
/// not thousands.
pub const MAX_INCLUDE_PAGES: usize = 256;
/// Bytes the spliced text may reach. Every consumer downstream (the
/// compiler, the dataflow pass, the session) shares it.
pub const MAX_SPLICED_BYTES: usize = 8 * 1024 * 1024;

pub use parse::imports::{child_name, page_mark, page_stem, slice, ImportTarget};

fn identity(name: &str) -> String {
    if name.ends_with(".lina") {
        name.trim_start_matches("./").to_lowercase()
    } else {
        page_stem(name).to_lowercase()
    }
}

/// One run of an included page's text in the splice: `src[at..]` holds
/// that page's text from byte `from` to byte `to`. An imported page, or
/// an embedded page with no embed of its own, is one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub name: String,
    pub at: usize,
    pub from: usize,
    pub to: usize,
    /// The run is part of an embedded page (its top level runs).
    pub embed: bool,
}

/// A run of the includer's own text that appears verbatim in the
/// splice: `text[from..to]` sits at `src[at..]`. One run when the page
/// embeds nothing; each embed cuts the text after the card (or line)
/// that holds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnSegment {
    pub from: usize,
    pub to: usize,
    pub at: usize,
}

/// A spliced program.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Splice {
    pub src: String,
    /// Every included page's runs, in emit order.
    pub includes: Vec<Region>,
    /// The includer's own runs, in order.
    pub segments: Vec<OwnSegment>,
    /// Where the includer's text begins: `segments[0].at`.
    pub own_at: usize,
    /// Include names that resolved to no page, then a pseudo-name for a
    /// limit the walk reached (`include.missing`, `include.limits`).
    pub missing: Vec<String>,
    /// Embeds the splice refused, one sentence each: a loop, a page
    /// embedded twice, a page both imported and embedded.
    pub errors: Vec<String>,
}

/// What to splice: the page's text, which may start with a generated
/// card block of `pre_len` bytes (widget, table and `page` lets, then a
/// blank line), the page's own name (`""` for none), extra imports the
/// host adds (`deps`: chart-kit for a chart card, cpp `#include`s) and
/// the byte offsets where each code card's text ends (`cuts`, empty
/// when the text has no cards).
#[derive(Debug, Clone, Copy, Default)]
pub struct SpliceInput<'a> {
    pub text: &'a str,
    pub pre_len: usize,
    pub selfname: &'a str,
    pub deps: &'a [String],
    pub cuts: &'a [usize],
}

/// Byte offsets where each code card's text ends in a text that joins
/// the cards with a blank line (`"\n\n"`) after `from` bytes of
/// generated block: the cuts an embed lands after. The web's `cardCuts`
/// counts the same in string indices.
pub fn card_cuts<'a>(texts: impl IntoIterator<Item = &'a str>, from: usize) -> Vec<usize> {
    let mut at = from;
    let mut out = Vec::new();
    for t in texts {
        at += t.len();
        out.push(at);
        at += 2;
    }
    out
}

/// An embedded page and the pages it embeds, each at the byte of its
/// text it lands after.
struct Node {
    name: String,
    src: String,
    kids: Vec<(usize, Node)>,
}

struct Walk<'r> {
    resolve: &'r mut dyn FnMut(&str) -> Option<String>,
    /// Pages spliced so far (imports and embeds), lowercase.
    graph: parse::imports::ImportWalk<String>,
    /// Pages embedded, lowercase, to their name as written.
    embedded: HashMap<String, String>,
    missing: Vec<String>,
    errors: Vec<String>,
    bytes: usize,
    capped: bool,
}

impl Walk<'_> {
    /// Count a page against the limits and read its text. `None` when it
    /// is missing or a limit is reached (both reported).
    fn fetch(&mut self, name: &str) -> Option<String> {
        if self.graph.count() > MAX_INCLUDE_PAGES {
            self.missing
                .push(format!("(include limit reached: {MAX_INCLUDE_PAGES} pages)"));
            self.capped = true;
            return None;
        }
        let Some(inc) = (self.resolve)(name) else {
            self.missing.push(name.to_string());
            return None;
        };
        if self.bytes + inc.len() > MAX_SPLICED_BYTES {
            self.missing.push(format!(
                "(include size limit reached: {MAX_SPLICED_BYTES} bytes)"
            ));
            self.capped = true;
            return None;
        }
        self.bytes += inc.len();
        Some(inc)
    }

    /// An import and the pages it includes, dependencies first. Every
    /// include line of an imported page, `embed` too, imports: an
    /// import brings definitions only. `alias` is the `as k` module
    /// name; each (page, alias) pair is spliced once.
    // r[impl include.order]
    // r[impl include.cycle]
    fn import(&mut self, name: &str, alias: Option<&str>, out: &mut Vec<Import>) {
        let key = identity(name);
        if self.capped || key.is_empty() {
            return;
        }
        if let Some(as_written) = self.embedded.get(&key) {
            // r[impl include.embed.once]
            let msg = format!(
                "\"{as_written}\" is both used and embedded: a page is spliced once, so drop its `use`"
            );
            if !self.errors.contains(&msg) {
                self.errors.push(msg);
            }
            return;
        }
        match self.graph.enter(key, alias) {
            Err(chain) => {
                self.errors.push(format!("cyclic `use`: {}", chain.join(" -> ")));
                return;
            }
            Ok(false) => return,
            Ok(true) => {}
        }
        let Some(inc) = self.fetch(name) else {
            self.graph.leave();
            return;
        };
        for dep in include_lines(&inc) {
            self.import(&child_name(name, &dep.name), dep.alias.as_deref(), out);
        }
        self.graph.leave();
        out.push(Import {
            name: name.to_string(),
            alias: alias.map(str::to_string),
            text: inc,
        });
    }

    /// An embedded page and the embeds inside it. `stack` is the chain of
    /// embeds that led here, the includer first.
    // r[impl include.embed.loop]
    fn embed(&mut self, name: &str, stack: &mut Vec<String>) -> Option<Node> {
        let key = identity(name);
        if self.capped || key.is_empty() {
            return None;
        }
        if let Some(k) = stack.iter().position(|s| identity(s) == key) {
            let chain: Vec<&str> = stack[k..]
                .iter()
                .map(|s| if s.is_empty() { "this page" } else { s.as_str() })
                .collect();
            self.errors.push(if chain.len() == 1 {
                format!("embed \"{name}\" in {name}: a page cannot embed itself")
            } else {
                format!("embed loop: {} → {name}; a page cannot embed itself", chain.join(" → "))
            });
            return None;
        }
        if self.embedded.contains_key(&key) {
            // r[impl include.embed.once]
            self.errors
                .push(format!("embed \"{name}\" twice: a page is embedded once"));
            return None;
        }
        if self.graph.enter(key.clone(), None) != Ok(true) {
            return None;
        }
        self.graph.leave();
        self.embedded.insert(key, name.to_string());
        let src = self.fetch(name)?;
        stack.push(name.to_string());
        let mut kids = Vec::new();
        for site in include_sites(&src, 0).into_iter().filter(|s| s.embed) {
            if let Some(kid) = self.embed(&child_name(name, &site.name), stack) {
                kids.push((site.end.min(src.len()), kid));
            }
        }
        stack.pop();
        Some(Node {
            name: name.to_string(),
            src,
            kids,
        })
    }
}

/// One imported page in the splice head: its name, its `as k` module
/// name, and its text.
struct Import {
    name: String,
    alias: Option<String>,
    text: String,
}

/// The imports `node` and the pages it embeds declare, in reading order.
fn node_uses(node: &Node, out: &mut Vec<(String, Option<String>)>) {
    for site in include_sites(&node.src, 0) {
        if !site.embed {
            out.push((child_name(&node.name, &site.name), site.alias));
        }
    }
    for (_, kid) in &node.kids {
        node_uses(kid, out);
    }
}

/// The splice text being written, and where each run landed.
#[derive(Default)]
struct Out {
    src: String,
    includes: Vec<Region>,
}

impl Out {
    fn import(&mut self, name: &str, alias: Option<&str>, inc: &str) {
        self.src.push_str(&page_mark(name));
        // r[impl lina.use.page.as] the module opens the kit's first line
        if let Some(k) = alias {
            self.src.push_str(&format!("module {k}; "));
        }
        self.includes.push(Region {
            name: name.to_string(),
            at: self.src.len(),
            from: 0,
            to: inc.len(),
            embed: false,
        });
        self.src.push_str(inc);
        self.src.push_str("\n\n");
    }

    /// A cut ends a card or a line: give the next mark a line of its own.
    fn sep(&mut self) {
        self.src
            .push_str(if self.src.ends_with('\n') { "\n" } else { "\n\n" });
    }

    // r[impl include.embed.place]
    // r[impl include.page-mark]
    fn embed(&mut self, node: &Node) {
        let mut from = 0;
        for (at, kids) in group(&node.kids) {
            self.run(node, from, at);
            self.sep();
            for kid in kids {
                self.embed(kid);
            }
            from = at;
        }
        self.run(node, from, node.src.len());
        self.src.push_str("\n\n");
    }

    fn run(&mut self, node: &Node, from: usize, to: usize) {
        self.src.push_str(&page_mark(&node.name));
        self.includes.push(Region {
            name: node.name.clone(),
            at: self.src.len(),
            from,
            to,
            embed: true,
        });
        self.src.push_str(&node.src[from..to]);
    }
}

/// `kids` grouped by the byte they land after, in text order.
fn group(kids: &[(usize, Node)]) -> Vec<(usize, Vec<&Node>)> {
    let mut out: Vec<(usize, Vec<&Node>)> = Vec::new();
    for (at, kid) in kids {
        match out.iter_mut().find(|(p, _)| p == at) {
            Some((_, v)) => v.push(kid),
            None => out.push((*at, vec![kid])),
        }
    }
    out.sort_by_key(|(at, _)| *at);
    out
}

/// The page and its includes as one program text. See the module doc
/// for the rule. `resolve` maps a page name to its text; a name it
/// cannot map is reported in [`Splice::missing`].
// r[impl include.import.hoist]
// r[impl program.assembly.head]
pub fn splice(input: SpliceInput<'_>, mut resolve: impl FnMut(&str) -> Option<String>) -> Splice {
    let text = input.text;
    let mut w = Walk {
        resolve: &mut resolve,
        graph: parse::imports::ImportWalk::new(),
        embedded: HashMap::new(),
        missing: Vec::new(),
        errors: Vec::new(),
        bytes: text.len(),
        capped: false,
    };
    if !input.selfname.is_empty() {
        let _ = w.graph.enter(identity(input.selfname), None);
    }
    let sites = include_sites(text, input.pre_len);
    // Embeds first, so an import of an embedded page is caught.
    let mut stack = vec![input.selfname.to_string()];
    let mut cuts = input.cuts.to_vec();
    cuts.sort_unstable();
    let mut points: Vec<(usize, Node)> = Vec::new();
    for site in sites.iter().filter(|s| s.embed) {
        let Some(node) = w.embed(&site.name, &mut stack) else {
            continue;
        };
        let cut = match cuts.iter().find(|&&c| c + 1 >= site.end) {
            Some(&c) => c,
            None if cuts.is_empty() => site.end,
            None => text.len(),
        };
        points.push((cut.min(text.len()), node));
    }
    let mut names: Vec<(String, Option<String>)> = sites
        .iter()
        .filter(|s| !s.embed)
        .map(|s| (s.name.clone(), s.alias.clone()))
        .collect();
    names.extend(input.deps.iter().map(|d| (d.clone(), None)));
    for (_, node) in &points {
        node_uses(node, &mut names);
    }
    let mut head = Vec::new();
    for (name, alias) in &names {
        w.import(name, alias.as_deref(), &mut head);
    }
    let missing = std::mem::take(&mut w.missing);
    let errors = std::mem::take(&mut w.errors);
    if head.is_empty() && points.is_empty() {
        return Splice {
            src: text.to_string(),
            includes: Vec::new(),
            segments: vec![OwnSegment {
                from: 0,
                to: text.len(),
                at: 0,
            }],
            own_at: 0,
            missing,
            errors,
        };
    }
    let mut out = Out::default();
    for imp in &head {
        out.import(&imp.name, imp.alias.as_deref(), &imp.text);
    }
    let mut segments = Vec::new();
    let mut from = 0;
    for (at, nodes) in group(&points) {
        out.src.push_str(&page_mark(""));
        segments.push(OwnSegment {
            from,
            to: at,
            at: out.src.len(),
        });
        out.src.push_str(&text[from..at]);
        out.sep();
        for node in nodes {
            out.embed(node);
        }
        from = at;
    }
    out.src.push_str(&page_mark(""));
    segments.push(OwnSegment {
        from,
        to: text.len(),
        at: out.src.len(),
    });
    out.src.push_str(&text[from..]);
    Splice {
        own_at: segments[0].at,
        src: out.src,
        includes: out.includes,
        segments,
        missing,
        errors,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pages<'a>(list: &'a [(&'a str, &'a str)]) -> impl FnMut(&str) -> Option<String> + 'a {
        move |n| {
            list.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(n))
                .map(|(_, v)| v.to_string())
        }
    }

    fn run(text: &str, list: &[(&str, &str)]) -> Splice {
        splice(SpliceInput { text, ..Default::default() }, pages(list))
    }

    #[test]
    fn no_includes_is_the_text() {
        let sp = run("let a = 1\n", &[]);
        assert_eq!(sp.src, "let a = 1\n");
        assert_eq!(sp.segments, [OwnSegment { from: 0, to: 10, at: 0 }]);
    }

    // r[verify include.import.hoist]
    #[test]
    fn a_use_after_code_is_still_an_import() {
        let own = "let a = 1\nuse \"kit\";\nlet b = 2\n";
        let sp = run(own, &[("kit", "fn k() -> int { 3 }")]);
        assert_eq!(
            sp.src,
            format!("//# page: kit\nfn k() -> int {{ 3 }}\n\n//# page: \n{own}")
        );
        assert_eq!(sp.own_at, sp.src.len() - own.len());
        assert!(sp.errors.is_empty() && sp.missing.is_empty());
    }

    // r[verify lina.use.page.as]
    #[test]
    fn an_as_import_opens_its_kit_with_the_module() {
        let own = "use \"kit-a\" as a;\nuse \"kit-b\" as b;\nlet x = a::helper() + b::helper()\n";
        let ka = "pub fn helper() -> int { 1 }";
        let kb = "use \"base\";\npub fn helper() -> int { 2 }";
        let sp = run(own, &[("kit-a", ka), ("kit-b", kb), ("base", "fn b() -> int { 0 }")]);
        let want = format!(
            "//# page: kit-a\nmodule a; {ka}\n\n//# page: base\nfn b() -> int {{ 0 }}\n\n//# page: kit-b\nmodule b; {kb}\n\n//# page: \n{own}"
        );
        assert_eq!(sp.src, want);
        let r = &sp.includes[0];
        assert_eq!(&sp.src[r.at..r.at + ka.len()], ka, "a region still maps the kit's own bytes");
        // one page bare and as a module: spliced once for each form
        let own = "use \"kit-a\";\nuse \"kit-a\" as a;\nuse \"kit-a\" as a;\n";
        let sp = run(own, &[("kit-a", ka)]);
        assert_eq!(sp.includes.len(), 2);
        assert_eq!(sp.src.matches("module a; ").count(), 1);
    }

    // r[verify include.order]
    #[test]
    fn imports_come_dependencies_first() {
        let own = "use \"b\";\nuse \"a\";\n";
        let sp = run(own, &[("a", "use \"c\";\nlet a = 1"), ("b", "use \"a\";\nlet b = 2"), ("c", "let c = 3")]);
        let order: Vec<&str> = sp.includes.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(order, ["c", "a", "b"]);
    }

    // r[verify include.embed.place]
    #[test]
    fn an_embed_lands_after_its_line_or_card() {
        let own = "use \"kit\";\nconst WHO = 3\nembed \"run\";\nlet after = 1\n";
        let run_src = "use \"kit\";\nlet x = WHO\ncheck x == 3";
        let list = [("kit", "fn k() -> int { 1 }"), ("run", run_src)];
        let sp = run(own, &list);
        let want = format!(
            "//# page: kit\nfn k() -> int {{ 1 }}\n\n\
             //# page: \nuse \"kit\";\nconst WHO = 3\nembed \"run\";\n\n\
             //# page: run\n{run_src}\n\n\
             //# page: \nlet after = 1\n"
        );
        assert_eq!(sp.src, want);
        assert_eq!(sp.segments.len(), 2);
        let r = sp.includes.iter().find(|r| r.name == "run").unwrap();
        assert!(r.embed);
        assert_eq!(&sp.src[r.at..r.at + run_src.len()], run_src);
        // with cards: after the card that holds the line
        let card1 = "const WHO = 3\nembed \"run\";\nlet mid = 0";
        let own = format!("{card1}\n\nlet after = 1");
        let sp = splice(
            SpliceInput { text: &own, cuts: &[card1.len(), own.len()], ..Default::default() },
            pages(&list),
        );
        assert_eq!(sp.segments[0].to, card1.len(), "{}", sp.src);
        assert!(sp.src.contains(&format!("let mid = 0\n\n//# page: run\n")));
    }

    // r[verify include.embed.place]
    #[test]
    fn embeds_nest_and_their_imports_hoist() {
        let own = "embed \"deck\";\n";
        let deck = "let title = 1\nembed \"slide\";\nlet end = 2";
        let slide = "use \"pic\";\nlet s = dot()";
        let sp = run(own, &[("deck", deck), ("slide", slide), ("pic", "fn dot() -> int { 1 }")]);
        let want = "//# page: pic\nfn dot() -> int { 1 }\n\n\
                    //# page: \nembed \"deck\";\n\n\
                    //# page: deck\nlet title = 1\nembed \"slide\";\n\n\
                    //# page: slide\nuse \"pic\";\nlet s = dot()\n\n\
                    //# page: deck\nlet end = 2\n\n\
                    //# page: \n";
        assert_eq!(sp.src, want);
        let runs: Vec<(&str, usize, usize)> =
            sp.includes.iter().map(|r| (r.name.as_str(), r.from, r.to)).collect();
        assert_eq!(runs[0], ("pic", 0, 21));
        assert_eq!(runs[1], ("deck", 0, 29));
        assert_eq!(runs[3], ("deck", 29, deck.len()));
    }

    // r[verify include.embed.loop]
    #[test]
    fn an_embed_loop_is_an_error_that_names_the_chain() {
        let sp = splice(
            SpliceInput { text: "embed \"a\";\n", selfname: "deck", ..Default::default() },
            pages(&[("a", "embed \"b\";"), ("b", "embed \"deck\";")]),
        );
        assert_eq!(sp.errors, ["embed loop: deck → a → b → deck; a page cannot embed itself"]);
        let sp = splice(
            SpliceInput { text: "embed \"deck\";\n", selfname: "deck", ..Default::default() },
            pages(&[]),
        );
        assert_eq!(sp.errors, ["embed \"deck\" in deck: a page cannot embed itself"]);
        let sp = run("embed \"a\";\n", &[("a", "embed \"a\";")]);
        assert_eq!(sp.errors, ["embed \"a\" in a: a page cannot embed itself"]);
    }

    // r[verify include.embed.once]
    #[test]
    fn a_page_is_spliced_once() {
        let sp = run("embed \"s\";\nembed \"s\";\n", &[("s", "let s = 1")]);
        assert_eq!(sp.errors, ["embed \"s\" twice: a page is embedded once"]);
        assert_eq!(sp.src.matches("//# page: s\n").count(), 1);
        let sp = run("use \"s\";\nembed \"s\";\n", &[("s", "let s = 1")]);
        assert_eq!(
            sp.errors,
            ["\"s\" is both used and embedded: a page is spliced once, so drop its `use`"]
        );
        assert_eq!(sp.src.matches("//# page: s\n").count(), 1, "the embed wins");
        // two imports of one page are one import
        let sp = run("use \"k\";\nuse \"K\";\n", &[("k", "let k = 1")]);
        assert!(sp.errors.is_empty());
        assert_eq!(sp.includes.len(), 1);
    }

    // r[verify include.import.hoist]
    #[test]
    fn an_imported_page_s_embed_imports() {
        // a kit that embeds a page brings only definitions: the embedded
        // page comes in as an import too
        let sp = run("use \"kit\";\n", &[("kit", "embed \"demo\";\nfn k() -> int { 1 }"), ("demo", "let d = 1")]);
        let order: Vec<(&str, bool)> = sp.includes.iter().map(|r| (r.name.as_str(), r.embed)).collect();
        assert_eq!(order, [("demo", false), ("kit", false)]);
    }

    // r[verify include.missing]
    #[test]
    fn missing_pages_are_named_once() {
        let sp = run("use \"gone\";\nembed \"lost\";\nuse \"gone\";\n", &[]);
        assert_eq!(sp.missing, ["lost", "gone"]);
    }

    // r[verify include.limits]
    #[test]
    fn the_walk_is_bounded() {
        let names: Vec<String> = (0..300).map(|i| format!("p{i}")).collect();
        let own: String = names.iter().map(|n| format!("use \"{n}\";\n")).collect();
        let sp = splice(SpliceInput { text: &own, ..Default::default() }, |_| Some("let x = 1".into()));
        assert!(sp.missing.iter().any(|m| m.contains("include limit reached")), "{:?}", sp.missing);
        let big = "x".repeat(MAX_SPLICED_BYTES);
        let sp = splice(SpliceInput { text: "embed \"big\";\n", ..Default::default() }, |_| Some(big.clone()));
        assert!(sp.missing.iter().any(|m| m.contains("size limit")), "{:?}", sp.missing);
    }

    #[test]
    fn the_card_block_is_not_a_site() {
        let pre = "let w = 1";
        let text = format!("{pre}\n\nuse \"kit\";\nlet a = 2\n");
        let sp = splice(
            SpliceInput { text: &text, pre_len: pre.len() + 2, ..Default::default() },
            pages(&[("kit", "fn k() -> int { 1 }")]),
        );
        assert!(sp.src.starts_with("//# page: kit\n"), "{}", sp.src);
        assert!(sp.src.ends_with(&format!("//# page: \n{text}")));
    }
}
