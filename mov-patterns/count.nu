#!/usr/bin/env nu
# Byte-pattern census over a pile of files.
#
# A nushell recreation of "Command-line Tools Can Be 235x Faster Than
# Your Hadoop Cluster" (Adam Drake): no Hadoop, no downloads — each file
# is scanned once for a set of byte patterns, matches are grouped and
# counted, and `par-each` plays the role of GNU parallel.
#
# Default corpus: MOV/MP4 files, which are ISO-BMFF boxes — streams of
# `size:u32 + tag:4cc` atoms. Counting how often each 4cc tag appears is
# the natural "byte pattern census" for them: `mdat` (media data),
# `moov` (metadata), `trak`/`stbl`/`stts` (structure) etc.
#
# Usage:
#   nu count.nu ~/Movies
#   nu count.nu ~/Movies --threads 8
#   nu count.nu ~/code/dsa/data --glob "*" --patterns [ftyp moov mdat]
#   nu count.nu ~/Movies --engine nu        # pure-nushell scan (slow,
#                                           # one pass per pattern)

const DEFAULT_PATTERNS = [
    ftyp moov mdat free wide uuid
    trak tkhd mdia mdhd hdlr minf
    vmhd smhd dinf dref stbl stsd
    stts stsc stsz stco co64 ctts
    stss elst edts mvhd
]

def main [
    dir: path = "~/Movies"          # the pile of files to scan
    --glob (-g): string = "*.mov"   # filename filter inside `dir`
    --patterns (-p): list<string>   # byte patterns to count (default: MOV atom census)
    --engine (-e): string = "rg"    # `rg`: one-pass regex scan. `nu`: pure nushell
    --threads (-t): int = 8         # par-each parallelism
    --limit (-n): int               # only scan the N largest files
] {
    let patterns = $patterns | default $DEFAULT_PATTERNS
    if $engine not-in [rg nu] {
        error make {msg: $"unknown engine `($engine)` — expected `rg` or `nu`"}
    }

    mut files = (
        glob ($dir | path join $glob)
        | where ($in | path type) == "file"
        | each {|f| {file: $f, size: (ls $f | get 0.size)} }
    )
    if $limit != null {
        $files = ($files | sort-by -r size | first $limit)
    }
    if ($files | is-empty) {
        error make {msg: $"no `($glob)` files under ($dir)"}
    }

    let total_bytes = $files | get size | math sum
    print $"Scanning ($files | length) files, ($total_bytes | into filesize), engine=($engine), threads=($threads)"

    let t0 = date now

    # --- map: one scan per file, one row per (file, pattern, count) ---
    let hits = $files | par-each --threads $threads {|f|
        match $engine {
            "rg" => { scan-rg $f.file $patterns }
            _    => { scan-nu $f.file $patterns }
        }
        | insert size $f.size
    }
    | flatten

    let elapsed = (date now) - $t0

    # --- reduce: group-by + sort, the `sort | uniq -c | sort -rn` step ---
    let total_matches = (($hits | get count | math sum) | if $in < 1 { 1 } else { $in })
    let census = $hits
        | group-by pattern
        | transpose pattern rows
        | insert count {|r| $r.rows | get count | math sum }
        | insert files {|r| $r.rows | where count > 0 | length }
        | insert share {|r| $r.count / $total_matches }
        | reject rows
        | sort-by -r count

    let per_file = $hits
        | group-by file
        | transpose file rows
        | insert matches {|r| $r.rows | get count | math sum }
        | reject rows
        | join --left ($files | rename file bytes) file file
        | sort-by -r matches
        | rename file matches bytes

    # --- report ---
    let secs = ((($elapsed | into int) / 1_000_000_000) | into float) | if $in < 0.001 { 0.001 } else { $in }
    let rate = ($total_bytes / 1MB | into float) / $secs
    print ""
    print $"=== pattern census — ($elapsed), ($rate | math round) MB/s ==="
    print ($census | update share {|r| $"($r.share * 100 | math round --precision 1)%" })

    print ""
    print "=== top files by total matches ==="
    print ($per_file | first 10 | update bytes { into filesize })

    {census: $census, files: $per_file}
}

# One `rg` pass per file: `-a` treats the file as text so binary bytes
# are scanned, `-o` prints every match, `lines | group-by` counts them.
def scan-rg [file: path, patterns: list<string>] {
    let re = $patterns | each { str escape-regex } | str join "|"
    let found = try {
        ^rg --text --only-matching --no-filename $re $file
        | lines
        | group-by
        | transpose pattern hits
        | insert count {|r| $r.hits | length }
        | reject hits
    } catch { [] } # rg exits 1 when nothing matches — that's data, not an error

    $patterns | each {|p|
        let n = try { $found | where pattern == $p | get 0.count } catch { 0 }
        {file: $file, pattern: $p, count: $n}
    }
}

# Pure nushell: `open --raw` streams the file, `bytes index-of --all`
# finds every offset — one O(n) pass *per pattern* per file.
def scan-nu [file: path, patterns: list<string>] {
    let bytes = open --raw $file | into binary
    $patterns | each {|p|
        {file: $file, pattern: $p,
         count: ($bytes | bytes index-of --all ($p | into binary) | length)}
    }
}
