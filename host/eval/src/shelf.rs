//! Source spans for the shelf editor. Parse declarations without running the page.
use parse::{ExprKind, FieldKey, ItemKind, Literal, Member, Parser, StmtKind, lex::Lexer};
use shared::Located;

pub fn shelf_fields(source: &str) -> String {
    // A card can end at the last literal. Terminate its final statement
    // without shifting any of the offsets into the original text.
    let terminated = format!("{source}\n");
    let source = terminated.as_str();
    let (ast, errors) = Parser::new(Lexer::new(source, 0, "<shelf>".into())).into_ast();
    if !errors.is_empty() {
        return "[]".into();
    }
    let mut schemas = std::collections::HashMap::new();
    let mut choices = std::collections::HashMap::new();
    let mut native = false;
    let mut legacy = false;
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        match item.kind() {
            ItemKind::Struct(s) => {
                native |= item.attrs().iter().any(|a| a.name.lexeme == "tag")
                    || s.fields.iter().any(|f| f.attrs.tag);
                let marker = source.get(..stmt.location().span.start)
                    .and_then(|prefix| prefix.trim_end().lines().last())
                    .is_some_and(|line| line.trim() == "// @tag");
                legacy |= marker;
                schemas.insert(s.name.lexeme.as_str(), (s, marker));
            }
            ItemKind::Enum(e) => {
                let labels: Vec<_> = e.members.iter().filter_map(|(name, variant)| {
                    match variant {
                        Member::Struct(fields) if fields.is_empty() => Some(name.lexeme.as_str()),
                        Member::Tuple(args) if args.is_empty() => Some(name.lexeme.as_str()),
                        _ => None,
                    }
                }).collect();
                choices.insert(e.head.lexeme.as_str(), labels);
            }
            _ => {}
        }
    }
    let mut fields = Vec::new();
    for stmt in ast.own_stmts() {
        let StmtKind::Let(binding) = stmt.kind() else { continue };
        let ExprKind::Literal(Literal::Struct(record)) = binding.right.kind() else { continue };
        let Some(name) = record.name.as_ident() else { continue };
        let Some((schema, marker)) = schemas.get(name.lexeme.as_str()) else { continue };
        if !native && legacy && !*marker { continue; }
        for (key, value) in &record.fields {
            let FieldKey::Ident(id) = key else { continue };
            let Some(field) = schema.fields.iter().find(|f| {
                matches!(&f.name, FieldKey::Ident(i) if i.lexeme == id.lexeme)
            }) else { continue };
            let attrs = &field.attrs;
            if native && !(attrs.struct_tag || attrs.tag) { continue; }
            if !attrs.secret.is_empty() || !attrs.pii.is_empty() { continue; }
            let span = value.location().span;
            let Some(raw) = source.get(span.start..span.end) else { continue };
            let kind = field.annotation.to_string();
            fields.push(serde_json::json!({
                "schema": name.lexeme, "id": id.lexeme, "kind": kind,
                "choices": choices.get(kind.as_str()), "raw": raw,
                "start": source[..span.start].encode_utf16().count(),
            }));
        }
    }
    serde_json::Value::Array(fields).to_string()
}
