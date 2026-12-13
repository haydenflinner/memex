pub fn split_summon_target(target: &str) -> (String, Option<String>) {
    let target = target.trim();
    match target.split_once('#') {
        Some((page, selector)) if !page.trim().is_empty() && !selector.trim().is_empty() => {
            (page.trim().to_string(), Some(selector.trim().to_string()))
        }
        _ => (target.to_string(), None),
    }
}

pub fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.as_bytes() {
        let safe = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if safe {
            out.push(*byte as char);
        } else {
            out.push('%');
            out.push_str(&format!("{byte:02X}"));
        }
    }
    out
}

pub fn page_url(base: &str, page: &str) -> String {
    let base = if base.ends_with('/') {
        base.to_string()
    } else {
        format!("{base}/")
    };
    format!("{base}#/{}", percent_encode(page))
}
