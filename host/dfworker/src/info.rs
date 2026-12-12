//! `memex-df info --file F` — the IPC footer: rows, batches, batch_rows,
//! bytes, and the columns with the `num`/`text` kind a grid reports.

use crate::{arrowio, cli::Args, R};

pub fn cmd_info(argv: &[std::ffi::OsString]) -> R<()> {
    let args = Args::parse(argv)?;
    let file = args.req("file")?;
    let path = std::path::PathBuf::from(&file);
    let bytes = std::fs::metadata(&path)?.len();
    let mut ipc = arrowio::open_ipc(&path)?;
    let rows = ipc.total_rows()?;
    let schema = ipc.reader.schema();
    let cols: Vec<serde_json::Value> = schema
        .fields()
        .iter()
        .map(|f| serde_json::json!({"name": f.name(), "type": format!("{}", f.data_type()), "kind": arrowio::kind_of(f.data_type()), "nullable": f.is_nullable()}))
        .collect();
    println!(
        "{}",
        serde_json::json!({
            "rows": rows,
            "batches": ipc.batches,
            "batch_rows": ipc.first_rows,
            "bytes": bytes,
            "columns": cols,
        })
    );
    Ok(())
}
