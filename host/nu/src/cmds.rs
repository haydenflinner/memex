//! Vendored `nu-command` subset, `include!`d verbatim from the sibling
//! nushell checkout. Wrapping each file in a same-named `pub mod` keeps
//! its `use super::`/`use crate::` paths working: this crate's root
//! re-exports in `lib.rs` mirror `nu-command`'s lib.rs flat namespace.
//!
//! Excluded on purpose: par_each/shuffle/tee (rayon, rand, threads),
//! filesystem/network/sqlite/xlsx trees, and the `to`/`from` umbrella
//! commands (each subcommand registers by its full "to json" name).

macro_rules! vend {
    ($path:literal) => {
        include!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../deps/nushell/crates/nu-command/src/",
            $path
        ));
    };
}

pub(crate) mod sort_utils {
    vend!("sort_utils.rs");
}

pub(crate) mod filters {
    pub(crate) mod utils {
        vend!("filters/utils.rs");
    }
    pub mod all {
        vend!("filters/all.rs");
    }
    pub mod any {
        vend!("filters/any.rs");
    }
    pub mod append {
        vend!("filters/append.rs");
    }
    pub mod chunk_by {
        vend!("filters/chunk_by.rs");
    }
    pub mod chunks {
        vend!("filters/chunks.rs");
    }
    pub mod columns {
        vend!("filters/columns.rs");
    }
    pub mod combinations {
        vend!("filters/combinations.rs");
    }
    pub mod compact {
        vend!("filters/compact.rs");
    }
    pub mod default_ {
        vend!("filters/default.rs");
    }
    pub mod difference {
        vend!("filters/difference.rs");
    }
    pub mod each {
        vend!("filters/each.rs");
    }
    pub mod empty {
        vend!("filters/empty.rs");
    }
    pub mod enumerate {
        vend!("filters/enumerate.rs");
    }
    pub mod every {
        vend!("filters/every.rs");
    }
    pub mod filter {
        vend!("filters/filter.rs");
    }
    pub mod find {
        vend!("filters/find.rs");
    }
    pub mod first {
        vend!("filters/first.rs");
    }
    pub mod flatten {
        vend!("filters/flatten.rs");
    }
    pub mod get {
        vend!("filters/get.rs");
    }
    pub mod group_by {
        vend!("filters/group_by.rs");
    }
    pub mod headers {
        vend!("filters/headers.rs");
    }
    pub mod insert {
        vend!("filters/insert.rs");
    }
    pub mod interleave {
        vend!("filters/interleave.rs");
    }
    pub mod intersect {
        vend!("filters/intersect.rs");
    }
    pub mod is_empty {
        vend!("filters/is_empty.rs");
    }
    pub mod is_not_empty {
        vend!("filters/is_not_empty.rs");
    }
    pub mod items {
        vend!("filters/items.rs");
    }
    pub mod join {
        vend!("filters/join.rs");
    }
    pub mod last {
        vend!("filters/last.rs");
    }
    pub mod length {
        vend!("filters/length.rs");
    }
    pub mod lines {
        vend!("filters/lines.rs");
    }
    pub mod move_ {
        vend!("filters/move_.rs");
    }
    pub mod peek {
        vend!("filters/peek.rs");
    }
    pub mod permutations {
        vend!("filters/permutations.rs");
    }
    pub mod prepend {
        vend!("filters/prepend.rs");
    }
    pub mod reduce {
        vend!("filters/reduce.rs");
    }
    pub mod reject {
        vend!("filters/reject.rs");
    }
    pub mod rename {
        vend!("filters/rename.rs");
    }
    pub mod reverse {
        vend!("filters/reverse.rs");
    }
    pub mod select {
        vend!("filters/select.rs");
    }
    pub mod slice {
        vend!("filters/slice.rs");
    }
    pub mod sort {
        vend!("filters/sort.rs");
    }
    pub mod sort_by {
        vend!("filters/sort_by.rs");
    }
    pub mod transpose {
        vend!("filters/transpose.rs");
    }
    pub mod union {
        vend!("filters/union.rs");
    }
    pub mod uniq {
        vend!("filters/uniq.rs");
    }
    pub mod uniq_by {
        vend!("filters/uniq_by.rs");
    }
    pub mod update {
        vend!("filters/update.rs");
    }
    pub mod upsert {
        vend!("filters/upsert.rs");
    }
    pub mod values {
        vend!("filters/values.rs");
    }
    pub mod where_ {
        vend!("filters/where_.rs");
    }
    pub mod drop {
        pub mod drop_ {
            vend!("filters/drop/drop_.rs");
        }
        pub mod column {
            vend!("filters/drop/column.rs");
        }
        pub mod nth {
            vend!("filters/drop/nth.rs");
        }
        pub use column::DropColumn;
        pub use drop_::Drop;
        pub use nth::DropNth;
    }
    pub mod skip {
        pub mod skip_ {
            vend!("filters/skip/skip_.rs");
        }
        pub mod skip_until {
            vend!("filters/skip/skip_until.rs");
        }
        pub mod skip_while {
            vend!("filters/skip/skip_while.rs");
        }
        pub use skip_::Skip;
        pub use skip_until::SkipUntil;
        pub use skip_while::SkipWhile;
    }
    pub mod take {
        pub mod take_ {
            vend!("filters/take/take_.rs");
        }
        pub mod take_until {
            vend!("filters/take/take_until.rs");
        }
        pub mod take_while {
            vend!("filters/take/take_while.rs");
        }
        pub mod take_while_include {
            vend!("filters/take/take_while_include.rs");
        }
        pub use take_::Take;
        pub use take_until::TakeUntil;
        pub use take_while::TakeWhile;
    }
    pub mod merge {
        pub mod merge_ {
            vend!("filters/merge/merge_.rs");
        }
        pub mod deep {
            vend!("filters/merge/deep.rs");
        }
        pub use deep::MergeDeep;
        pub use merge_::Merge;
    }

    /// `uniq_by.rs` does `pub use super::uniq;` then calls `uniq(…)`, the
    /// fn and the module share the name in different namespaces.
    pub(crate) use uniq::uniq;
}

pub(crate) mod formats {
    /// The vendored KDL conversion module, a real `#[path]` file mod at
    /// the crate root, re-exported so `crate::formats::kdl` resolves.
    pub(crate) use crate::formats_kdl as kdl;
    /// `to::toml`'s converter is `pub(crate)`; `toml_utils` names it
    /// through `crate::formats::` like real nu-command does.
    pub(crate) use to::toml::nu_value_to_toml_value;

    pub mod nu_xml_format {
        vend!("formats/nu_xml_format.rs");
    }
    pub(crate) mod toml_utils {
        vend!("formats/toml_utils.rs");
    }
    pub(crate) use toml_utils::{preserve_toml_document, read_toml_source_from_metadata};

    pub mod to {
        pub mod delimited {
            vend!("formats/to/delimited.rs");
        }
        pub mod json {
            vend!("formats/to/json.rs");
        }
        pub mod nuon {
            vend!("formats/to/nuon.rs");
        }
        pub mod csv {
            vend!("formats/to/csv.rs");
        }
        pub mod tsv {
            vend!("formats/to/tsv.rs");
        }
        pub mod text {
            vend!("formats/to/text.rs");
        }
        pub mod md {
            vend!("formats/to/md.rs");
        }
        pub mod toml {
            vend!("formats/to/toml.rs");
        }
        pub mod yaml {
            vend!("formats/to/yaml.rs");
        }
        pub mod xml {
            vend!("formats/to/xml.rs");
        }
        pub mod kdl {
            vend!("formats/to/kdl.rs");
        }
    }
    pub mod from {
        pub mod delimited {
            vend!("formats/from/delimited.rs");
        }
        pub mod json {
            vend!("formats/from/json.rs");
        }
        pub mod nuon {
            vend!("formats/from/nuon.rs");
        }
        pub mod csv {
            vend!("formats/from/csv.rs");
        }
        pub mod tsv {
            vend!("formats/from/tsv.rs");
        }
        pub mod ssv {
            vend!("formats/from/ssv.rs");
        }
        pub mod md {
            vend!("formats/from/md.rs");
        }
        pub mod toml {
            vend!("formats/from/toml.rs");
        }
        pub mod yaml {
            vend!("formats/from/yaml.rs");
        }
        pub mod xml {
            vend!("formats/from/xml.rs");
        }
        pub mod kdl {
            vend!("formats/from/kdl.rs");
        }
        /// `toml_utils` reaches this through `crate::formats::from::`.
        pub(crate) use toml::convert_toml_datetime_to_value as toml_datetime_to_value;
    }
}

pub(crate) mod env {
    // The `export-env` keyword: `std/log`, `std/dirs` and `std/help`
    // register their env through it.
    pub mod export_env {
        vend!("env/export_env.rs");
    }
    // `config use-colors` for prelude's `banner`.
    pub mod config {
        pub mod config_use_colors {
            vend!("env/config/config_use_colors.rs");
        }
    }
}

pub(crate) mod debug {
    pub(crate) mod util {
        vend!("debug/util.rs");
    }
    pub mod metadata {
        vend!("debug/metadata.rs");
    }
    pub mod metadata_access {
        vend!("debug/metadata_access.rs");
    }
    pub mod metadata_set {
        vend!("debug/metadata_set.rs");
    }
    // `view source`/`view span` only — `std/assert` renders failing
    // code through the first, `std/iter` reads source slices through
    // the second. files/blocks/ir stay out: they read debugger state
    // wasm lacks.
    pub mod view {
        vend!("debug/view.rs");
    }
    pub mod view_source {
        vend!("debug/view_source.rs");
    }
    pub mod view_span {
        vend!("debug/view_span.rs");
    }
}

pub(crate) mod strings {
    pub mod split {
        /// The private `split` helper lives in nu-command's
        /// `strings/split/mod.rs`, children reach it via `use super::split`.
        fn split<I>(s: &str, sep_bounds: I) -> impl Iterator<Item = &str>
        where
            I: IntoIterator<Item = (usize, usize)>,
        {
            use itertools::Itertools;

            itertools::chain!([(0, 0)], sep_bounds, [(s.len(), 0)])
                .tuple_windows()
                .map(|(a, b)| &s[(a.1)..(b.0)])
        }
        pub mod command {
            vend!("strings/split/command.rs");
        }
        pub mod chars {
            vend!("strings/split/chars.rs");
        }
        pub mod column {
            vend!("strings/split/column.rs");
        }
        pub mod list {
            vend!("strings/split/list.rs");
        }
        pub mod row {
            vend!("strings/split/row.rs");
        }
        pub mod words {
            vend!("strings/split/words.rs");
        }
    }
    pub mod str_ {
        pub mod case {
            pub mod str_ {
                vend!("strings/str_/case/str_.rs");
            }
            pub mod capitalize {
                vend!("strings/str_/case/capitalize.rs");
            }
            pub mod downcase {
                vend!("strings/str_/case/downcase.rs");
            }
            pub mod upcase {
                vend!("strings/str_/case/upcase.rs");
            }
        }
        pub mod contains {
            vend!("strings/str_/contains.rs");
        }
        pub mod distance {
            vend!("strings/str_/distance.rs");
        }
        pub mod ends_with {
            vend!("strings/str_/ends_with.rs");
        }
        pub mod escape_regex {
            vend!("strings/str_/escape_regex.rs");
        }
        pub mod expand {
            vend!("strings/str_/expand.rs");
        }
        pub mod index_of {
            vend!("strings/str_/index_of.rs");
        }
        pub mod join {
            vend!("strings/str_/join.rs");
        }
        pub mod length {
            vend!("strings/str_/length.rs");
        }
        pub mod replace {
            vend!("strings/str_/replace.rs");
        }
        pub mod reverse {
            vend!("strings/str_/reverse.rs");
        }
        pub mod starts_with {
            vend!("strings/str_/starts_with.rs");
        }
        pub mod stats {
            vend!("strings/str_/stats.rs");
        }
        pub mod substring {
            vend!("strings/str_/substring.rs");
        }
        pub mod trim {
            pub mod trim_ {
                vend!("strings/str_/trim/trim_.rs");
            }
        }
    }
    pub mod char_ {
        vend!("strings/char_.rs");
    }
    // `ansi` is const upstream: `std/log` builds its level table in a
    // `const`, which only parses with a const-capable `ansi`.
    pub mod ansi {
        pub mod ansi_ {
            vend!("strings/ansi/ansi_.rs");
        }
        pub mod strip {
            vend!("strings/ansi/strip.rs");
        }
    }
    pub mod parse {
        vend!("strings/parse.rs");
    }
    pub mod detect_columns {
        vend!("strings/detect_columns.rs");
    }
    pub mod guess_width {
        vend!("strings/guess_width.rs");
    }
}

pub(crate) mod math {
    pub mod utils {
        vend!("math/utils.rs");
    }
    pub mod reducers {
        vend!("math/reducers.rs");
    }
    pub mod math_ {
        vend!("math/math_.rs");
    }
    pub mod abs {
        vend!("math/abs.rs");
    }
    pub mod avg {
        vend!("math/avg.rs");
    }
    pub mod cbrt {
        vend!("math/cbrt.rs");
    }
    pub mod ceil {
        vend!("math/ceil.rs");
    }
    pub mod floor {
        vend!("math/floor.rs");
    }
    pub mod log {
        vend!("math/log.rs");
    }
    pub mod max {
        vend!("math/max.rs");
    }
    pub mod median {
        vend!("math/median.rs");
    }
    pub mod min {
        vend!("math/min.rs");
    }
    pub mod mode {
        vend!("math/mode.rs");
    }
    pub mod product {
        vend!("math/product.rs");
    }
    pub mod round {
        vend!("math/round.rs");
    }
    pub mod sqrt {
        vend!("math/sqrt.rs");
    }
    pub mod stddev {
        vend!("math/stddev.rs");
    }
    pub mod sum {
        vend!("math/sum.rs");
    }
    pub mod variance {
        vend!("math/variance.rs");
    }
}

pub(crate) mod conversions {
    pub mod fill {
        vend!("conversions/fill.rs");
    }
    pub mod split_cell_path {
        vend!("conversions/split_cell_path.rs");
    }
    pub mod into {
        pub mod command {
            vend!("conversions/into/command.rs");
        }
        pub mod binary {
            vend!("conversions/into/binary.rs");
        }
        pub mod bool {
            vend!("conversions/into/bool.rs");
        }
        pub mod cell_path {
            vend!("conversions/into/cell_path.rs");
        }
        pub mod datetime {
            vend!("conversions/into/datetime.rs");
        }
        pub mod duration {
            vend!("conversions/into/duration.rs");
        }
        pub mod filesize {
            vend!("conversions/into/filesize.rs");
        }
        pub mod float {
            vend!("conversions/into/float.rs");
        }
        pub mod glob {
            vend!("conversions/into/glob.rs");
        }
        pub mod int {
            vend!("conversions/into/int.rs");
        }
        pub mod record {
            vend!("conversions/into/record.rs");
        }
        pub mod semver {
            vend!("conversions/into/semver.rs");
        }
        pub mod semver_range {
            vend!("conversions/into/semver_range.rs");
        }
        pub mod string {
            vend!("conversions/into/string.rs");
        }
        pub mod value {
            vend!("conversions/into/value.rs");
        }
    }
}

pub(crate) mod generators {
    pub mod generate {
        vend!("generators/generate.rs");
    }
    pub mod seq {
        vend!("generators/seq.rs");
    }
    pub mod seq_char {
        vend!("generators/seq_char.rs");
    }
    pub mod seq_date {
        vend!("generators/seq_date.rs");
    }
}

pub(crate) mod date {
    pub mod utils {
        vend!("date/utils.rs");
    }
    pub mod parser {
        vend!("date/parser.rs");
    }
    pub mod date_ {
        vend!("date/date_.rs");
    }
    pub mod from_human {
        vend!("date/from_human.rs");
    }
    pub mod humanize {
        vend!("date/humanize.rs");
    }
    pub mod list_timezone {
        vend!("date/list_timezone.rs");
    }
    pub mod now {
        vend!("date/now.rs");
    }
    pub mod to_timezone {
        vend!("date/to_timezone.rs");
    }
}

// Pure path-shape commands only, `exists`/`type`/`expand`/`self_`
// stat a real filesystem the wasm target doesn't have.
pub(crate) mod path {
    // The parent-mod helpers children reach via `use super::…`, from
    // nu-command's `path/mod.rs`, verbatim.
    #[cfg(not(windows))]
    const ALLOWED_COLUMNS: [&str; 3] = ["parent", "stem", "extension"];

    trait PathSubcommandArguments {}

    fn operate<F, A>(
        cmd: &F,
        args: &A,
        v: nu_protocol::Value,
        name: nu_protocol::Span,
    ) -> nu_protocol::Value
    where
        F: Fn(&std::path::Path, nu_protocol::Span, &A) -> nu_protocol::Value
            + Send
            + Sync
            + 'static,
        A: PathSubcommandArguments + Send + Sync + 'static,
    {
        use nu_protocol::Value;
        let span = v.span();
        match v {
            Value::String { val, .. } => cmd(std::path::Path::new(&val), span, args),
            _ => handle_invalid_values(v, name),
        }
    }

    fn handle_invalid_values(
        rest: nu_protocol::Value,
        name: nu_protocol::Span,
    ) -> nu_protocol::Value {
        nu_protocol::Value::error(err_from_value(&rest, name), name)
    }

    fn err_from_value(
        rest: &nu_protocol::Value,
        name: nu_protocol::Span,
    ) -> nu_protocol::ShellError {
        use nu_protocol::{ShellError, Value};
        match rest {
            Value::Error { error, .. } => *error.clone(),
            _ => ShellError::OnlySupportsThisInputType {
                exp_input_type: "string, record or list".into(),
                wrong_type: rest.get_type().to_string(),
                dst_span: name,
                src_span: rest.span(),
            },
        }
    }
    pub mod path_ {
        vend!("path/path_.rs");
    }
    pub mod basename {
        vend!("path/basename.rs");
    }
    pub mod dirname {
        vend!("path/dirname.rs");
    }
    pub mod join {
        vend!("path/join.rs");
    }
    pub mod parse {
        vend!("path/parse.rs");
    }
    pub mod relative_to {
        vend!("path/relative_to.rs");
    }
    pub mod split {
        vend!("path/split.rs");
    }
}

pub(crate) mod misc {
    pub mod unlet {
        vend!("misc/unlet.rs");
    }
}

pub(crate) mod semver {
    pub(crate) use crate::semver_parse as parse;
    /// Typetag-stripped copies, see `semver_value`/`semver_range` in
    /// lib.rs. Aliased so `crate::semver::value` paths resolve.
    pub(crate) use crate::semver_range as range;
    pub(crate) use crate::semver_value as value;
    pub mod semver_ {
        vend!("semver/semver_.rs");
    }
    pub mod bump {
        vend!("semver/bump.rs");
    }
}
