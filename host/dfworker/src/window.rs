//! `memex-df window --file F --offset N --limit K` — read one or two
//! record batches of an IPC file and print the window. Result files have
//! 4,096-row batches, so the block index is `offset / batch_rows`. The
//! footer plus the batches that cover the window are all that is read.

use crate::{arrowio, cli::Args, Fail, R};

/// Bytes charged to this process by `read` calls, from `/proc/self/io`.
fn rchar() -> u64 {
    std::fs::read_to_string("/proc/self/io")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("rchar:"))
                .and_then(|l| l["rchar:".len()..].trim().parse().ok())
        })
        .unwrap_or(0)
}

pub fn cmd_window(argv: &[std::ffi::OsString]) -> R<()> {
    let start = std::time::Instant::now();
    let read0 = rchar();
    let args = Args::parse(argv)?;
    let file = args.req("file")?;
    let offset = args.req("offset")?.parse::<u64>().map_err(|_| Fail::usage("--offset is not a number"))?;
    let limit = args.req("limit")?.parse::<usize>().map_err(|_| Fail::usage("--limit is not a number"))?;
    if limit > 8192 {
        return Err(Fail::usage(format!("--limit {limit}: at most 8192 rows per window")));
    }
    let path = std::path::PathBuf::from(&file);
    let mut ipc = arrowio::open_ipc(&path)?;
    let total = ipc.total_rows()?;
    if offset >= total || limit == 0 {
        println!(
            "{}",
            serde_json::json!({"offset": offset, "total": total, "rows": [], "read_bytes": rchar() - read0, "elapsed_ms": start.elapsed().as_secs_f64() * 1e3})
        );
        return Ok(());
    }
    let br = ipc.first_rows.max(1) as u64;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let want_end = (offset + limit as u64).min(total);
    let mut bi = offset / br;
    while (bi * br) < want_end && (bi as usize) < ipc.batches {
        let batch = arrowio::batch_at(&mut ipc.reader, bi as usize)?;
        let base = bi * br;
        let n = batch.num_rows() as u64;
        let a = offset.saturating_sub(base) as usize;
        let z = ((want_end - base) as usize).min(batch.num_rows());
        for r in a..z {
            let mut cells = Vec::with_capacity(batch.num_columns());
            for c in 0..batch.num_columns() {
                cells.push(arrowio::cell_text(batch.column(c), r)?);
            }
            rows.push(cells);
        }
        let covered = base + n;
        if covered >= want_end {
            break;
        }
        bi += 1;
    }
    println!(
        "{}",
        serde_json::json!({
            "offset": offset, "total": total, "rows": rows,
            "read_bytes": rchar() - read0,
            "elapsed_ms": start.elapsed().as_secs_f64() * 1e3,
        })
    );
    Ok(())
}
