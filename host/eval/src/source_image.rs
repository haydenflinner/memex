//! The source book has its own solver session. No VM run or host requests.
use crate::{capillary, symbols};
use regex::Regex;
use serde_json::{json, Value};
use solve::query::QueryDb;
use std::collections::BTreeMap;

type Files = BTreeMap<String, String>;

// r[impl page.source-target]
pub fn target(path: &str, source: &str) -> &'static str {
    if path
        .split('/')
        .any(|p| matches!(p, "checks" | "tools" | "deps" | "e2e" | "test"))
        || [
            "std::process",
            "std::fs",
            "std::sys",
            "std::http",
            "std::ws",
            "WebHost",
            "webhost::",
            "\"node:",
            "std::net",
            "std::env",
        ]
        .iter()
        .any(|s| source.contains(s))
    {
        "host-script"
    } else if path.starts_with("host/web/memex/")
        && !path.ends_with(".svelte.lina")
        && !path.ends_with("/liveimage.lina")
        && !path.ends_with("/js-globals.lina")
        && !source.contains("@ts(init)")
    {
        "browser-module"
    } else if source.contains("@ts(") || source.contains("@svelte(") {
        "host-script"
    } else {
        "pure-wasm"
    }
}

#[derive(Default)]
pub struct SourceImage {
    db: QueryDb,
    base: Files,
    overlay: Files,
}

impl SourceImage {
    pub fn put(&mut self, path: String, base: String, overlay: Option<String>) {
        self.base.insert(path.clone(), base);
        self.overlay.remove(&path);
        if let Some(text) = overlay {
            self.overlay.insert(path, text);
        }
    }

    fn text(&self, path: &str) -> Option<&str> {
        self.overlay
            .get(path)
            .or_else(|| self.base.get(path))
            .map(String::as_str)
    }

    // r[impl page.source-analysis]
    pub fn analyze(&mut self, path: &str, offset: usize) -> Value {
        let mut pages = Files::new();
        let mut pending = vec![path.to_owned()];
        let mut aliases = BTreeMap::new();
        while let Some(file) = pending.pop() {
            if pages.contains_key(&file) {
                continue;
            }
            let Some(src) = self.text(&file) else {
                continue;
            };
            // A bare kit name in a script means a sibling in the catalog.
            let mut normalized = src.to_owned();
            for request in parse::imports::requests(src).into_iter().rev() {
                let name = request.name;
                let rel = if name.starts_with('.') {
                    name.clone()
                } else {
                    format!("./{name}")
                };
                let child = parse::imports::child_name(&file, &rel);
                let key = format!("{}.lina", parse::imports::page_stem(&child));
                if let Some(alias) = request.alias {
                    aliases.insert(key.clone(), alias);
                }
                pending.push(key);
                let span = request.span;
                if name != rel {
                    if let Some(i) = src
                        .get(span.start..span.end)
                        .and_then(|part| part.find(&format!("\"{name}\"")))
                    {
                        normalized.insert_str(span.start + i + 1, "./");
                    }
                }
            }
            pages.insert(file, normalized);
        }
        let report = capillary::analyze(&mut self.db, path, &pages);
        let diagnostics = report
            .diagnostics
            .iter()
            .map(|d| format!("{} {}", d.code, d.message))
            .collect::<Vec<_>>();
        let src = self.text(path).unwrap_or_default();
        let mut result = json!({"target":target(path,src), "diagnostics":diagnostics, "stats":report.stats.to_string()});
        if offset > src.encode_utf16().count() {
            return result;
        }
        let byte = symbols::byte_at(src, offset);
        let site = |file: &str, s: &str, start: usize, end: usize, decl: bool| {
            json!({"path":file,"from":symbols::utf16_at(s,start),"to":symbols::utf16_at(s,end),
                "line":1+s[..start].matches('\n').count(),"isDeclaration":decl,
                "text":s[..start].rsplit('\n').next().unwrap().to_owned()+s[start..].split('\n').next().unwrap()})
        };
        // QueryDb reports incremental diagnostics. The solver's declaration
        // IDs distinguish shadowed names and retain the owning file's span.
        if pages.len() > 1 {
            let mut inputs = Vec::new();
            for key in pages
                .keys()
                .filter(|k| k.as_str() != path)
                .map(String::as_str)
                .chain([path])
            {
                let original = self.text(key).unwrap_or_default();
                let prefix = aliases
                    .get(key)
                    .map(|a| format!("module {a}; "))
                    .unwrap_or_default();
                let body = if key == path {
                    original.to_owned()
                } else {
                    parse::imports::module_source(original)
                };
                inputs.push((key, prefix.len(), prefix + &body));
            }
            let loaded = symbols::with_library(|lib| {
                solve::load_files(inputs.iter().map(|(k, _, s)| (*k, s.as_str())), lib)
            });
            // Failed solves can leave constants without a value. IR lowering
            // requires complete declarations, so use the source lookup below.
            if let Some((node, _)) = loaded
                .asts
                .last()
                .filter(|_| loaded.errors.is_empty())
                .and_then(|ast| ast.node_at(byte))
            {
                let res = solve::Resolutions::from(loaded.solver);
                if let Some(&id) = res.node_decs.get(&node) {
                    let dec = &res.decs[id];
                    let loc = dec.location;
                    let map = |index: usize, span: shared::Span, decl: bool| {
                        let &(key, shift, _) = inputs.get(index)?;
                        let s = self.text(key)?;
                        let start = span.start.checked_sub(shift)?;
                        let end = span.end.checked_sub(shift)?;
                        s.get(start..end)?;
                        Some(site(key, s, start, end, decl))
                    };
                    if let Some(def) =
                        map(loc.file_id, loc.span, true).filter(|_| !loc.span.is_empty())
                    {
                        result["definition"] = def;
                        result["ty"] = json!(res
                            .node_tys
                            .get(&node)
                            .map(|ty| ty.display(&res))
                            .unwrap_or_else(|| dec.ty.display(&res)));
                        let mut sites = vec![result["definition"].clone()];
                        for (index, ast) in loaded.asts.iter().enumerate() {
                            for (n, span) in symbols::idents(ast) {
                                if res.node_decs.get(&n) == Some(&id)
                                    && (index != loc.file_id || span != loc.span)
                                {
                                    sites.extend(map(index, span, false));
                                }
                            }
                        }
                        result["sites"] = json!(sites);
                        return result;
                    }
                }
            }
        }
        let word = Regex::new(r"[\p{L}_][\p{L}\p{N}_]*").unwrap();
        let Some(token) = word
            .find_iter(src)
            .find(|m| m.start() <= byte && byte < m.end())
        else {
            return result;
        };
        let name = token.as_str();
        let mut remote = name;
        let mut owner = path;
        let stub = Regex::new(&format!(r#"(?m)^\s*(?:async\s+)?(?:fn|const|struct|type)\s+{}\b[^\n]*?@ts\(import,\s*"([^"]+)"(?:,\s*"([^"]+)")?"#, name)).unwrap();
        if let Some(c) = stub.captures(src) {
            let spec = c.get(1).unwrap().as_str();
            let stem = spec
                .trim_end_matches(".ts")
                .trim_end_matches(".js")
                .trim_end_matches(".gen")
                .replace(".gen.svelte", ".svelte");
            let dep = parse::imports::child_name(path, &stem);
            let key = format!("{}.lina", parse::imports::page_stem(&dep));
            if let Some((file, _)) = self.base.get_key_value(&key) {
                owner = file;
                remote = c.get(2).map_or(name, |m| m.as_str());
            }
        }
        let declaration = |text: &str, ident: &str| {
            Regex::new(&format!(
                r"(?m)^\s*(?:pub\s+)?(?:async\s+)?(?:fn|const|struct|enum|type|pact)\s+({})\b",
                regex::escape(ident)
            ))
            .unwrap()
            .captures(text)
            .and_then(|c| c.get(1))
            .map(|m| m.start())
        };
        if owner == path && declaration(src, name).is_none() {
            let mut matches = pages
                .keys()
                .filter(|file| declaration(self.text(file).unwrap_or_default(), name).is_some());
            if let Some(file) = matches.next() {
                if matches.next().is_none() {
                    owner = file;
                }
            }
        }
        let text = self.text(owner).unwrap_or_default();
        let at = if owner == path {
            Some(byte)
        } else {
            declaration(text, remote)
        };
        let Some(at) = at else { return result };
        let mut sites = Vec::new();
        if let Ok(Some(info)) = symbols::symbol_at(text, at) {
            result["ty"] = json!(info.ty);
            if let Some(d) = info.declaration {
                result["definition"] = site(owner, text, d.start, d.end, true);
            }
            for o in info.occurrences {
                sites.push(site(owner, text, o.start, o.end, o.is_declaration));
            }
        }
        if let Some(start) = declaration(text, remote).filter(|_| result["definition"].is_null()) {
            let def = site(owner, text, start, start + remote.len(), true);
            result["ty"] = json!(def["text"]
                .as_str()
                .unwrap()
                .split('{')
                .next()
                .unwrap()
                .trim());
            result["definition"] = def.clone();
            sites.push(def);
        }
        if owner != path {
            if let Ok(Some(info)) = symbols::symbol_at(src, byte) {
                for o in info.occurrences {
                    sites.push(site(path, src, o.start, o.end, false));
                }
            } else {
                let (ast, _) = parse::inspect_module(path, src);
                for (_, span) in symbols::idents(&ast) {
                    if src.get(span.start..span.end) == Some(name) {
                        sites.push(site(path, src, span.start, span.end, false));
                    }
                }
            }
        }
        result["sites"] = json!(sites);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // r[verify page.source-analysis]
    #[test]
    fn sibling_overlay_and_revert() {
        let mut image = SourceImage::default();
        let entry = "use \"./kit\";\nfn cost() -> int { rate() }";
        image.put("a/main.lina".into(), entry.into(), None);
        let kit = "fn rate() -> int { 1 }";
        for (patch, line) in [(Some(format!("\n{kit}")), 2), (None, 1)] {
            image.put("a/kit.lina".into(), kit.into(), patch);
            let r = image.analyze("a/main.lina", entry.find("rate").unwrap());
            assert_eq!(r["definition"]["path"], "a/kit.lina");
            assert_eq!(r["definition"]["line"], line);
            assert!(r["ty"].as_str().unwrap().contains("int"));
        }
    }

    // r[verify page.source-analysis]
    #[test]
    fn imported_browser_alias_and_utf16_selection() {
        let mut image = SourceImage::default();
        let path = "host/web/memex/app/a.lina";
        let src = "fn cost() -> int @ts(import, \"../kit.gen.ts\", \"rate\") { 0 }\nfn total() -> int { cost() }";
        let dep = "host/web/memex/kit.lina";
        let kit = "// 🍐\nfn rate() -> int { 1 }";
        image.put(path.into(), src.into(), None);
        image.put(dep.into(), kit.into(), None);
        let result = image.analyze(path, src.rfind("cost").unwrap());
        let def = &result["definition"];
        assert_eq!(def["path"], dep);
        assert_eq!(def["from"], "// 🍐\nfn ".encode_utf16().count());
        assert_eq!(def["to"], "// 🍐\nfn rate".encode_utf16().count());

        let face = include_str!("../../web/memex/app/sourceface.lina");
        let bridge = include_str!("../../web/memex/app/cmbridge.lina");
        let entry = "host/web/memex/app/sourceface.lina";
        let target = "host/web/memex/app/cmbridge.lina";
        image.put(entry.into(), face.into(), None);
        image.put(target.into(), bridge.into(), None);
        let offset = face[..face.find("cmRt").unwrap()].encode_utf16().count();
        let inspected = image.analyze(entry, offset);
        assert_eq!(inspected["definition"]["path"], target);
        assert_eq!(inspected["definition"]["text"], "fn cmRt() -> JsAny {");
    }

    #[test]
    // r[verify page.source-target]
    fn effects_take_priority() {
        assert_eq!(target("host/web/memex/a.lina", ""), "browser-module");
        assert_eq!(
            target("host/web/memex/a.lina", "use std::process;"),
            "host-script"
        );
        assert_eq!(target("checks/a.lina", ""), "host-script");
        assert_eq!(target("kit.lina", "check true"), "pure-wasm");
    }
}
