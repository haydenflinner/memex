//! `version` and the shared flag parser (lexopt).

use crate::{Fail, R};

/// The ABI word is part of every fragment header and every task `need`:
/// a new engine build produces new fragments and nothing stale is reused.
pub const ABI: &str = "1-56.0.0";
pub const MEMEX_DF_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DATAFUSION_VERSION: &str = "56.0.0";
pub const ARROW_VERSION: &str = "60.1.0";

pub fn cmd_version(args: &[std::ffi::OsString]) -> R<()> {
    let mut abi_only = false;
    let mut p = lexopt::Parser::from_args(args.iter().map(|s| s.as_os_str()).collect::<Vec<_>>());
    while let Some(arg) = p.next().map_err(|e| Fail::usage(e.to_string()))? {
        match arg {
            lexopt::Arg::Long("abi") => abi_only = true,
            _ => return Err(Fail::usage("version takes only --abi")),
        }
    }
    if abi_only {
        println!("{ABI}");
        return Ok(());
    }
    println!(
        "{}",
        serde_json::json!({
            "abi": ABI,
            "memex_df": MEMEX_DF_VERSION,
            "datafusion": DATAFUSION_VERSION,
            "arrow": ARROW_VERSION,
            "datafusion_distributed": crate::distributed::DATAFUSION_DISTRIBUTED_VERSION,
            "target": std::env::consts::ARCH,
            "features": if cfg!(feature = "remote") { vec!["remote"] } else { Vec::<&str>::new() },
        })
    );
    Ok(())
}

/// Parsed flags: every `--name value` lands in `opts`, bare words in `pos`.
/// Unknown `--name` without a value is still taken (the command decides).
pub struct Args {
    pub opts: std::collections::BTreeMap<String, Vec<std::ffi::OsString>>,
    pub pos: Vec<std::ffi::OsString>,
}

impl Args {
    pub fn parse(argv: &[std::ffi::OsString]) -> R<Args> {
        let mut out = Args { opts: Default::default(), pos: Vec::new() };
        let mut i = 0;
        while i < argv.len() {
            let a = &argv[i];
            let s = a.to_str().ok_or_else(|| Fail::usage("argument is not utf-8"))?;
            if let Some(name) = s.strip_prefix("--") {
                if let Some((k, v)) = name.split_once('=') {
                    out.opts.entry(k.to_string()).or_default().push(v.into());
                } else {
                    // a known-value flag consumes the next word; a bare flag
                    // is kept with an empty value list marker of its own
                    if i + 1 < argv.len() && !argv[i + 1].to_str().map(|n| n.starts_with("--")).unwrap_or(false) {
                        out.opts.entry(name.to_string()).or_default().push(argv[i + 1].clone());
                        i += 1;
                    } else {
                        out.opts.entry(name.to_string()).or_default();
                    }
                }
            } else {
                out.pos.push(a.clone());
            }
            i += 1;
        }
        Ok(out)
    }

    /// The one value of `--name`, or `None` when absent or valueless.
    pub fn opt(&self, name: &str) -> R<Option<String>> {
        match self.opts.get(name) {
            None => Ok(None),
            Some(v) if v.is_empty() => Ok(None),
            Some(v) if v.len() == 1 => {
                Ok(Some(v[0].to_str().map(str::to_string).ok_or_else(|| Fail::usage(format!("--{name} is not utf-8")))?))
            }
            Some(_) => Err(Fail::usage(format!("--{name} given more than once"))),
        }
    }

    pub fn req(&self, name: &str) -> R<String> {
        self.opt(name)?.ok_or_else(|| Fail::usage(format!("missing --{name}")))
    }

    pub fn opt_u64(&self, name: &str) -> R<Option<u64>> {
        self.opt(name)?
            .map(|s| s.parse::<u64>().map_err(|_| Fail::usage(format!("--{name} is not a number: {s}"))))
            .transpose()
    }

    pub fn opt_usize(&self, name: &str) -> R<Option<usize>> {
        self.opt(name)?
            .map(|s| s.parse::<usize>().map_err(|_| Fail::usage(format!("--{name} is not a number: {s}"))))
            .transpose()
    }

    pub fn has(&self, name: &str) -> bool {
        self.opts.contains_key(name)
    }
}
