//! Ventures: the legible arrangement behind a shared business.
//!
//! A venture is not money movement and it is not a new transaction
//! kind. It is a small machine-readable arrangement, plus the split
//! arithmetic and memo convention that tie a row of ordinary ledger
//! `pay` entries back to one order. The page carries the arrangement
//! in prose and in `share:` lines; the ledger carries the signed
//! payments. Anyone reading the page can see exactly what was agreed
//! and which transaction ids settled each share.
//!
//! Memo shape (under the ledger's 140-code-unit cap):
//!   lit/venture/1/<venture>/<order>/<role>

use crate::{Entry, Kind, MAX_AMOUNT};
use literate_names::is_id;
use serde::{Deserialize, Serialize};

pub const MEMO_PREFIX: &str = "lit/venture/1";
pub const MAX_LABEL: usize = 32;

fn label_ok(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= MAX_LABEL
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && s.as_bytes()[0].is_ascii_alphanumeric()
}

/// One participant's share. `percent` is a whole percent; the shares
/// of one venture total exactly 100.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub role: String,
    pub person: String,
    pub percent: u64,
}

/// The arrangement as a page states it. `prose` is the human text
/// around the machine lines; it is kept so a parsed card can be shown
/// or rewritten without pretending the prose is secondary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Venture {
    pub id: String,
    pub title: String,
    pub prose: String,
    pub shares: Vec<Share>,
}

/// One whole-jack allocation of an order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allocation {
    pub role: String,
    pub person: String,
    pub percent: u64,
    pub amount: u64,
    pub memo: String,
}

/// What the ledger readback found for one participant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settlement {
    pub role: String,
    pub person: String,
    pub amount: u64,
    pub txs: Vec<String>,
}

pub fn check_venture(v: &Venture) -> Result<(), &'static str> {
    if !label_ok(&v.id) {
        return Err("bad venture id");
    }
    if v.shares.is_empty() {
        return Err("no shares");
    }
    let mut total = 0u64;
    for (i, s) in v.shares.iter().enumerate() {
        if !label_ok(&s.role) || !is_id(&s.person) {
            return Err("bad share");
        }
        if s.percent == 0 || s.percent > 100 {
            return Err("bad percent");
        }
        if v.shares[..i].iter().any(|o| o.role == s.role) {
            return Err("duplicate share");
        }
        total += s.percent;
    }
    if total != 100 {
        return Err("shares must total 100");
    }
    Ok(())
}

// r[impl venture.legible]
/// Parse the machine lines of a venture card. Lines the format does
/// not own stay in `prose`, so the arrangement can read like a page
/// first and a record second.
pub fn parse_card(text: &str) -> Result<Venture, &'static str> {
    let mut id = String::new();
    let mut title = String::new();
    let mut shares = Vec::new();
    let mut prose = Vec::new();
    for line in text.lines() {
        let line = line.trim_end();
        if let Some(rest) = line.strip_prefix("venture:") {
            id = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("title:") {
            title = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("share:") {
            let parts: Vec<&str> = rest.split_whitespace().collect();
            if parts.len() != 3 {
                return Err("bad share line");
            }
            shares.push(Share {
                role: parts[0].to_string(),
                person: parts[1].to_string(),
                percent: parts[2].parse().map_err(|_| "bad percent")?,
            });
        } else if !line.starts_with("order:") {
            prose.push(line);
        }
    }
    let v = Venture {
        id,
        title,
        prose: prose.join("\n").trim().to_string(),
        shares,
    };
    check_venture(&v)?;
    Ok(v)
}

/// The machine lines of a venture card. Prose belongs around them;
/// this helper is for tests and for minting a new card, not for
/// rewriting a human's page wholesale.
pub fn format_machine(v: &Venture) -> String {
    let mut out = format!("venture: {}\ntitle: {}\n", v.id, v.title);
    for s in &v.shares {
        out.push_str(&format!("share: {} {} {}\n", s.role, s.person, s.percent));
    }
    out
}

/// The memo binding one payment to one share of one order.
pub fn memo(venture: &str, order: &str, role: &str) -> Result<String, &'static str> {
    if !label_ok(venture) || !label_ok(order) || !label_ok(role) {
        return Err("bad venture memo label");
    }
    Ok(format!("{MEMO_PREFIX}/{venture}/{order}/{role}"))
}

/// Split `amount` whole jacks across the venture. Each share first
/// gets the floor of its exact percentage; leftover jacks go one at a
/// time to the largest fractional remainders, ties in card order. The
/// rule is deterministic and always sums to the order amount. A small
/// order can legitimately give a small share zero.
// r[impl venture.ledger-settlement]
pub fn split(v: &Venture, order: &str, amount: u64) -> Result<Vec<Allocation>, &'static str> {
    check_venture(v)?;
    if !label_ok(order) {
        return Err("bad order id");
    }
    if amount == 0 || amount > MAX_AMOUNT {
        return Err("bad amount");
    }
    let mut rows: Vec<(usize, u64, u128)> = Vec::new();
    let mut floor_sum = 0u64;
    for (i, s) in v.shares.iter().enumerate() {
        let exact = (amount as u128) * (s.percent as u128);
        let floor = exact / 100;
        floor_sum += floor as u64;
        rows.push((i, floor as u64, exact % 100));
    }
    let mut left = amount - floor_sum;
    rows.sort_by_key(|(i, _, rem)| (std::cmp::Reverse(*rem), *i));
    let mut extra: Vec<u64> = v.shares.iter().map(|_| 0).collect();
    for (i, _, _) in rows.iter().copied().filter(|(_, _, rem)| *rem > 0) {
        if left == 0 {
            break;
        }
        extra[i] += 1;
        left -= 1;
    }
    v.shares
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let floor = rows
                .iter()
                .find(|(r, _, _)| *r == i)
                .map(|(_, f, _)| *f)
                .unwrap_or(0);
            Ok(Allocation {
                role: s.role.clone(),
                person: s.person.clone(),
                percent: s.percent,
                amount: floor + extra[i],
                memo: memo(&v.id, order, &s.role)?,
            })
        })
        .collect()
}

/// Parse `lit/venture/1/<venture>/<order>/<role>`.
pub fn parse_memo(memo: &str) -> Option<(&str, &str, &str)> {
    let rest = memo.strip_prefix(MEMO_PREFIX)?.strip_prefix('/')?;
    let mut parts = rest.split('/');
    let v = parts.next()?;
    let o = parts.next()?;
    let r = parts.next()?;
    if parts.next().is_some() || !label_ok(v) || !label_ok(o) || !label_ok(r) {
        return None;
    }
    Some((v, o, r))
}

/// Read back what settled one order. Only `pay` entries from
/// `customer`, carrying this venture and order's memo and naming the
/// participant the venture expects for the role, count. The answer is
/// in card order and includes zero rows, so a missing share is visible
/// instead of silently absent.
// r[impl venture.ledger-settlement]
pub fn settlement(
    entries: impl IntoIterator<Item = Entry>,
    v: &Venture,
    order: &str,
    customer: &str,
) -> Result<Vec<Settlement>, &'static str> {
    check_venture(v)?;
    if !label_ok(order) || !is_id(customer) {
        return Err("bad settlement query");
    }
    let mut out: Vec<Settlement> = v
        .shares
        .iter()
        .map(|s| Settlement {
            role: s.role.clone(),
            person: s.person.clone(),
            amount: 0,
            txs: Vec::new(),
        })
        .collect();
    for e in entries {
        if e.tx.kind != Kind::Pay || e.tx.from != customer {
            continue;
        }
        let Some((vn, on, role)) = parse_memo(&e.tx.memo) else {
            continue;
        };
        if vn != v.id || on != order {
            continue;
        }
        if let Some(row) = out
            .iter_mut()
            .find(|s| s.role == role && s.person == e.tx.to)
        {
            row.amount += e.tx.amount;
            row.txs.push(e.tx.id.clone());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(c: u8) -> String {
        format!("{c:02x}").repeat(32)
    }

    fn coop() -> Venture {
        Venture {
            id: "rooftop-meals".into(),
            title: "Rooftop meals".into(),
            prose: "Courier 70%, kitchen 20%, platform 10%.".into(),
            shares: vec![
                Share {
                    role: "courier".into(),
                    person: id(1),
                    percent: 70,
                },
                Share {
                    role: "kitchen".into(),
                    person: id(2),
                    percent: 20,
                },
                Share {
                    role: "platform".into(),
                    person: id(3),
                    percent: 10,
                },
            ],
        }
    }

    #[test]
    fn card_round_trip_and_bad_totals() {
        let v = coop();
        let parsed = parse_card(&format!("{}\n{}", v.prose, format_machine(&v))).unwrap();
        assert_eq!(parsed, v);
        let mut bad = v.clone();
        bad.shares[0].percent = 69;
        assert_eq!(
            parse_card(&format_machine(&bad)),
            Err("shares must total 100")
        );
    }

    #[test]
    fn exact_and_rounded_splits_sum_to_the_order() {
        let v = coop();
        let ten = split(&v, "order-1", 10).unwrap();
        assert_eq!(ten.iter().map(|a| a.amount).collect::<Vec<_>>(), [7, 2, 1]);
        assert_eq!(
            ten.iter().map(|a| &a.memo).collect::<Vec<_>>(),
            [
                "lit/venture/1/rooftop-meals/order-1/courier",
                "lit/venture/1/rooftop-meals/order-1/kitchen",
                "lit/venture/1/rooftop-meals/order-1/platform",
            ]
        );
        // 5 at 70/20/10 is exactly 3.5/1/0.5. The tie breaks in card
        // order, so courier takes the second remainder jack.
        let five = split(&v, "order-2", 5).unwrap();
        assert_eq!(five.iter().map(|a| a.amount).collect::<Vec<_>>(), [4, 1, 0]);
        assert_eq!(five.iter().map(|a| a.amount).sum::<u64>(), 5);
    }

    #[test]
    fn memos_parse_exactly() {
        assert_eq!(
            parse_memo("lit/venture/1/rooftop-meals/order-1/courier"),
            Some(("rooftop-meals", "order-1", "courier"))
        );
        assert_eq!(
            parse_memo("lit/venture/1/rooftop-meals/order-1/courier/extra"),
            None
        );
        assert_eq!(parse_memo("lit/venture/1/Rooftop/order-1/courier"), None);
    }
}
