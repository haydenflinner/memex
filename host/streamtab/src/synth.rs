//! A deterministic synthetic table for demos, benchmarks and the browser
//! test: every cell is a closed-form function of its row number, so a test
//! can name the exact value at row 999,990 without reading the file.
//!
//! Columns: `id,city,qty,price,day`.
//! - `id` = r
//! - `city` = CITIES[(7r + r/1000) mod 8]
//! - `qty` = 37r mod 1000
//! - `price` = (7919r mod 100000) / 100, two decimals
//! - `day` = 2026-01-01 plus (r mod 365) days, ISO date

pub const HEADER: &str = "id,city,qty,price,day";
pub const CITIES: [&str; 8] = ["Oslo", "Lima", "Pune", "Kyiv", "Baku", "Rome", "Cairo", "Quito"];
const MONTH_DAYS: [u64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

pub fn city(r: u64) -> &'static str {
    CITIES[((7 * r + r / 1000) % 8) as usize]
}
pub fn qty(r: u64) -> u64 {
    (37 * r) % 1000
}
/// price in cents
pub fn price_cents(r: u64) -> u64 {
    (7919 * r) % 100_000
}
pub fn day(r: u64) -> String {
    let mut d = r % 365;
    let mut m = 0;
    while d >= MONTH_DAYS[m] {
        d -= MONTH_DAYS[m];
        m += 1;
    }
    format!("2026-{:02}-{:02}", m + 1, d + 1)
}

/// Row `r` as text cells.
pub fn row(r: u64) -> [String; 5] {
    let c = price_cents(r);
    [r.to_string(), city(r).to_string(), qty(r).to_string(), format!("{}.{:02}", c / 100, c % 100), day(r)]
}

/// Append row `r` as a CSV line.
pub fn push_row(out: &mut Vec<u8>, r: u64) {
    use std::io::Write;
    let c = price_cents(r);
    let d = r % 365;
    let mut dd = d;
    let mut m = 0;
    while dd >= MONTH_DAYS[m] {
        dd -= MONTH_DAYS[m];
        m += 1;
    }
    let _ = writeln!(out, "{r},{},{},{}.{:02},2026-{:02}-{:02}", city(r), qty(r), c / 100, c % 100, m + 1, dd + 1);
}

/// The whole file for `rows` rows, header first.
pub fn csv(rows: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity((rows as usize) * 40 + 32);
    out.extend_from_slice(HEADER.as_bytes());
    out.push(b'\n');
    for r in 0..rows {
        push_row(&mut out, r);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn row_formula_matches_the_bytes() {
        let t = crate::Table::open(super::csv(10_000)).unwrap();
        for r in [0u64, 1, 59, 365, 4095, 4096, 9999] {
            assert_eq!(t.window(r, 1)[0], super::row(r).to_vec());
        }
        assert_eq!(super::day(0), "2026-01-01");
        assert_eq!(super::day(364), "2026-12-31");
        assert_eq!(super::day(59), "2026-03-01");
    }
}
