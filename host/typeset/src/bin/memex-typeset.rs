//! `memex-typeset`: compile a Typst project to PDF, PNG pages or HTML with
//! the engine this crate links, so a spec build needs no `typst` program.
//!
//! ```text
//! memex-typeset compile [--root DIR] [--format pdf|png|html] [--ppi N]
//!     [--font-path DIR]... [--ignore-system-fonts] [--memex-fences LIST]
//!     <input.typ> <output>
//! ```
//!
//! The flags are the ones `typst compile` takes, plus `--memex-fences`.
//! `--memex-fences` takes the card kinds of a `.memex` page with commas
//! between them. With it, each `.memex` file of the project is read as its
//! Typst prose: the lines of each card become comments, so a line number
//! in a diagnostic is the line number in the page. Without it a `.memex`
//! file is read as it is. `--root` defaults to the
//! directory of the input, and the input must be inside it. For PNG the
//! output path names one file for each page: `{p}` is the page number,
//! `{0p}` is the number with leading zeros and `{t}` is the page count.
//! Warnings and errors go to standard error. The exit code is 0 on
//! success, 1 when the document does not compile and 2 for a bad command
//! line. `tools/memex-spec/typeset.lina` builds the command line.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    std::process::exit(native::run(std::env::args().skip(1).collect()));
}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    use literate_typeset::{inject_font, set_system_fonts, ProjectFormat, Typesetter};

    const USAGE: &str = "usage: memex-typeset compile [--root DIR] [--format pdf|png|html] \
[--ppi N] [--font-path DIR]... [--ignore-system-fonts] [--memex-fences LIST] \
<input.typ> <output>";

    /// The parsed command line.
    #[derive(Debug, PartialEq)]
    pub struct Args {
        pub root: Option<PathBuf>,
        pub format: Option<String>,
        pub ppi: f32,
        pub font_paths: Vec<PathBuf>,
        pub ignore_system_fonts: bool,
        pub memex_fences: Vec<String>,
        pub input: PathBuf,
        pub output: PathBuf,
    }

    /// Read the command line. `Err` holds the message for the user.
    pub fn parse(argv: &[String]) -> Result<Args, String> {
        let mut it = argv.iter();
        match it.next().map(String::as_str) {
            Some("compile") => {}
            Some("-h") | Some("--help") => return Err(USAGE.to_string()),
            Some(other) => return Err(format!("unknown command '{other}'\n{USAGE}")),
            None => return Err(USAGE.to_string()),
        }
        let mut root = None;
        let mut format = None;
        let mut ppi = 144.0_f32;
        let mut font_paths = Vec::new();
        let mut ignore_system_fonts = false;
        let mut memex_fences: Vec<String> = Vec::new();
        let mut rest: Vec<String> = Vec::new();
        while let Some(arg) = it.next() {
            let (name, inline) = match arg.split_once('=') {
                Some((n, v)) if n.starts_with("--") => (n, Some(v.to_string())),
                _ => (arg.as_str(), None),
            };
            let mut value = |what: &str| -> Result<String, String> {
                match inline.clone().or_else(|| it.next().cloned()) {
                    Some(v) => Ok(v),
                    None => Err(format!("{what} needs a value")),
                }
            };
            match name {
                "--root" => root = Some(PathBuf::from(value("--root")?)),
                "--format" | "-f" => format = Some(value("--format")?),
                "--ppi" => {
                    let raw = value("--ppi")?;
                    ppi = raw
                        .parse::<f32>()
                        .ok()
                        .filter(|p| p.is_finite() && *p > 0.0)
                        .ok_or_else(|| format!("--ppi takes a number above 0, not '{raw}'"))?;
                }
                "--font-path" => font_paths.push(PathBuf::from(value("--font-path")?)),
                "--ignore-system-fonts" => ignore_system_fonts = true,
                "--memex-fences" => {
                    let list = value("--memex-fences")?;
                    let kinds = list.split(',').map(str::trim).filter(|k| !k.is_empty());
                    memex_fences.extend(kinds.map(str::to_string));
                }
                "-h" | "--help" => return Err(USAGE.to_string()),
                _ if name.starts_with('-') && name.len() > 1 => {
                    return Err(format!("unknown flag '{name}'\n{USAGE}"));
                }
                _ => rest.push(arg.clone()),
            }
        }
        if rest.len() != 2 {
            return Err(format!("pass one input and one output\n{USAGE}"));
        }
        Ok(Args {
            root,
            format,
            ppi,
            font_paths,
            ignore_system_fonts,
            memex_fences,
            input: PathBuf::from(&rest[0]),
            output: PathBuf::from(&rest[1]),
        })
    }

    /// The export format: `--format`, or else the output's extension.
    pub fn format_of(args: &Args) -> Result<ProjectFormat, String> {
        let ext = args
            .output
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let name = args.format.clone().unwrap_or(ext);
        match name.as_str() {
            "pdf" => Ok(ProjectFormat::Pdf),
            "png" => Ok(ProjectFormat::Png { ppi: args.ppi }),
            "html" => Ok(ProjectFormat::Html),
            other => Err(format!("unknown format '{other}' (pdf, png or html)")),
        }
    }

    /// The path of page `page` of `total`: `{p}`, `{0p}` and `{t}` filled in.
    pub fn page_path(template: &str, page: usize, total: usize) -> String {
        let width = total.to_string().len();
        template
            .replace("{0p}", &format!("{page:0width$}"))
            .replace("{p}", &page.to_string())
            .replace("{t}", &total.to_string())
    }

    /// Every file under `dir`, by its path relative to `root` with `/`
    /// between the parts. `skip` is a directory below `root` to leave out
    /// (the output directory). Hidden entries are left out too.
    fn collect_files(
        root: &Path,
        dir: &Path,
        skip: Option<&Path>,
        out: &mut HashMap<String, Vec<u8>>,
    ) -> Result<(), String> {
        let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
            let path = entry.path();
            let name = entry.file_name();
            if name.to_string_lossy().starts_with('.') {
                continue;
            }
            if path.is_dir() {
                if skip.is_some_and(|s| s == path.as_path()) {
                    continue;
                }
                collect_files(root, &path, skip, out)?;
            } else if path.is_file() {
                let Ok(rel) = path.strip_prefix(root) else {
                    continue;
                };
                let key = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                out.insert(key, data);
            }
        }
        Ok(())
    }

    /// Give every font file under `dir` to the typesetter. Returns the
    /// number of faces it found.
    fn load_fonts(dir: &Path) -> Result<usize, String> {
        let mut faces = 0;
        let mut paths: Vec<PathBuf> = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(d) = stack.pop() {
            let entries = std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))?;
            for entry in entries {
                let path = entry.map_err(|e| format!("{}: {e}", d.display()))?.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    paths.push(path);
                }
            }
        }
        // A sorted order keeps the font book the same on every machine.
        paths.sort();
        for path in paths {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "otc") {
                continue;
            }
            let data = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            faces += inject_font(data);
        }
        Ok(faces)
    }

    fn compile(args: &Args) -> Result<(), Vec<String>> {
        let one = |msg: String| vec![format!("error: {msg}")];
        let format = format_of(args).map_err(one)?;
        let input = args
            .input
            .canonicalize()
            .map_err(|e| one(format!("{}: {e}", args.input.display())))?;
        let root = match &args.root {
            Some(r) => r
                .canonicalize()
                .map_err(|e| one(format!("{}: {e}", r.display())))?,
            None => input
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("/")),
        };
        let main_rel = input
            .strip_prefix(&root)
            .map_err(|_| {
                one(format!(
                    "{} is not inside the root {}",
                    input.display(),
                    root.display()
                ))
            })?
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let source = std::fs::read_to_string(&input)
            .map_err(|e| one(format!("{}: {e}", input.display())))?;

        if args.ignore_system_fonts {
            set_system_fonts(false);
        }
        for dir in &args.font_paths {
            load_fonts(dir).map_err(|e| one(format!("--font-path {e}")))?;
        }

        // The output directory holds earlier builds, not project files.
        let out_dir = args.output.parent().filter(|p| !p.as_os_str().is_empty());
        if let Some(dir) = out_dir {
            std::fs::create_dir_all(dir).map_err(|e| one(format!("{}: {e}", dir.display())))?;
        }
        let skip = out_dir.and_then(|d| d.canonicalize().ok());
        let mut files = HashMap::new();
        collect_files(&root, &root, skip.as_deref(), &mut files).map_err(one)?;

        let mut ts = Typesetter::new();
        let export = ts.export_project(&main_rel, &source, &files, format, &args.memex_fences)?;
        for w in &export.warnings {
            eprintln!("{w}");
        }
        let template = args.output.to_string_lossy().into_owned();
        let total = export.outputs.len();
        let paged = matches!(format, ProjectFormat::Png { .. });
        if paged && total > 1 && !template.contains("{p}") && !template.contains("{0p}") {
            return Err(one(format!(
                "the document has {total} pages; put {{p}} or {{0p}} in the PNG output path"
            )));
        }
        for (i, bytes) in export.outputs.iter().enumerate() {
            let path = if paged {
                page_path(&template, i + 1, total)
            } else {
                template.clone()
            };
            std::fs::write(&path, bytes).map_err(|e| one(format!("{path}: {e}")))?;
        }
        Ok(())
    }

    /// Run the command line and return the exit code.
    pub fn run(argv: Vec<String>) -> i32 {
        let args = match parse(&argv) {
            Ok(a) => a,
            Err(msg) => {
                eprintln!("memex-typeset: {msg}");
                let help = argv.iter().any(|a| a == "-h" || a == "--help");
                return if help { 0 } else { 2 };
            }
        };
        match compile(&args) {
            Ok(()) => 0,
            Err(errors) => {
                for e in errors {
                    eprintln!("{e}");
                }
                1
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn words(s: &str) -> Vec<String> {
            s.split_whitespace().map(str::to_string).collect()
        }

        #[test]
        fn parses_the_spec_command_lines() {
            let a = parse(&words(
                "compile --ignore-system-fonts --font-path fonts --format png --ppi 80 main.typ build/png/p-{0p}.png",
            ))
            .unwrap();
            assert!(a.ignore_system_fonts);
            assert_eq!(a.font_paths, vec![PathBuf::from("fonts")]);
            assert_eq!(a.ppi, 80.0);
            assert_eq!(format_of(&a).unwrap(), ProjectFormat::Png { ppi: 80.0 });
            let b = parse(&words("compile --root=. main.typ build/out.pdf")).unwrap();
            assert_eq!(b.root, Some(PathBuf::from(".")));
            assert_eq!(format_of(&b).unwrap(), ProjectFormat::Pdf);
            let c = parse(&words("compile --format html main.typ out.htm")).unwrap();
            assert_eq!(format_of(&c).unwrap(), ProjectFormat::Html);
            assert!(c.memex_fences.is_empty());
            let d = parse(&words(
                "compile --memex-fences lina,data --memex-fences=prose, main.typ out.pdf",
            ))
            .unwrap();
            assert_eq!(d.memex_fences, vec!["lina", "data", "prose"]);
        }

        #[test]
        fn refuses_a_bad_command_line() {
            assert!(parse(&words("render main.typ out.pdf")).is_err());
            assert!(parse(&words("compile main.typ")).is_err());
            assert!(parse(&words("compile --ppi 0 main.typ out.png")).is_err());
            assert!(parse(&words("compile --jobs 2 main.typ out.pdf")).is_err());
            let a = parse(&words("compile main.typ out.txt")).unwrap();
            assert!(format_of(&a).is_err());
        }

        #[test]
        fn numbers_png_pages_as_typst_does() {
            assert_eq!(page_path("p-{0p}.png", 7, 120), "p-007.png");
            assert_eq!(page_path("p-{p}-of-{t}.png", 7, 120), "p-7-of-120.png");
            assert_eq!(page_path("one.png", 1, 1), "one.png");
        }
    }
}
