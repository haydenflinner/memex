//! `bio::`, biological sequence IO and analysis as native Nina values.
//!
//! The module subsumes the small, coherent core a researcher reaches for
//! first in Biopython/scikit-bio/pyfaidx: FASTA/FASTQ parsing, sequence
//! complement and translation, composition, hydropathy and exact pairwise
//! alignment. It is deliberately not a SAM/BAM/CRAM or indexed-genome
//! library; those are format-and-index projects of their own.

use lina::native;
use lina::vm::{api::Api, conversion::Raisable, Ctx};
use lina::LinaStruct;

fn raise<T>(msg: impl Into<String>) -> Raisable<T> {
    Raisable::Raised(msg.into())
}

/// One biological sequence record. `quality` is the FASTQ quality string,
/// null for FASTA. `sequence` is normalized to uppercase with whitespace
/// removed; `description` is the header after the id token.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct SeqRecord {
    pub id: String,
    pub description: String,
    pub sequence: String,
    pub quality: Option<String>,
}

/// One exact pairwise alignment. Coordinates are 0-based half-open over
/// the unaligned input sequences. `target` and `query` are the aligned
/// rows, including `-` gap characters. `identity` is matches / alignment
/// columns, dimensionless.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Alignment {
    pub score: f64,
    pub target: String,
    pub query: String,
    pub target_start: i64,
    pub target_end: i64,
    pub query_start: i64,
    pub query_end: i64,
    pub matches: i64,
    pub columns: i64,
    pub identity: f64,
}

fn header(line: &str) -> (String, String) {
    let h = line.trim();
    let mut parts = h.splitn(2, char::is_whitespace);
    let id = parts.next().unwrap_or("").to_string();
    let description = parts.next().unwrap_or("").trim().to_string();
    (id, description)
}

fn clean_seq(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

fn parse_fasta_impl(text: &str) -> Result<Vec<SeqRecord>, String> {
    let mut out = Vec::new();
    let mut cur: Option<SeqRecord> = None;
    for (line_no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(head) = line.strip_prefix('>') {
            if let Some(r) = cur.take() {
                if r.sequence.is_empty() {
                    return Err(format!("fasta record {:?} has no sequence", r.id));
                }
                out.push(r);
            }
            let (id, description) = header(head);
            if id.is_empty() {
                return Err(format!("fasta line {} has an empty id", line_no + 1));
            }
            cur = Some(SeqRecord {
                id,
                description,
                sequence: String::new(),
                quality: None,
            });
        } else if line.starts_with(';') {
            continue;
        } else if let Some(r) = &mut cur {
            r.sequence.push_str(&clean_seq(line));
        } else {
            return Err(format!(
                "fasta sequence data before the first header at line {}",
                line_no + 1
            ));
        }
    }
    if let Some(r) = cur {
        if r.sequence.is_empty() {
            return Err(format!("fasta record {:?} has no sequence", r.id));
        }
        out.push(r);
    }
    if out.is_empty() {
        return Err("no FASTA records".to_string());
    }
    Ok(out)
}

fn parse_fastq_impl(text: &str) -> Result<Vec<SeqRecord>, String> {
    let lines: Vec<&str> = text.lines().collect();
    if lines.is_empty() || lines.len() % 4 != 0 {
        return Err(format!(
            "fastq input has {} lines, not a multiple of 4",
            lines.len()
        ));
    }
    let mut out = Vec::new();
    for rec in lines.chunks_exact(4) {
        let Some(head) = rec[0].trim().strip_prefix('@') else {
            return Err(format!(
                "fastq record {} header does not start with @",
                out.len() + 1
            ));
        };
        if !rec[2].trim_start().starts_with('+') {
            return Err(format!("fastq record {:?} is missing its + line", head));
        }
        let (id, description) = header(head);
        let sequence = clean_seq(rec[1]);
        let quality = rec[3].trim().to_string();
        if sequence.len() != quality.len() {
            return Err(format!(
                "fastq record {id:?}: sequence is {} bytes, quality is {} bytes",
                sequence.len(),
                quality.len()
            ));
        }
        out.push(SeqRecord {
            id,
            description,
            sequence,
            quality: Some(quality),
        });
    }
    Ok(out)
}

/// `bio::parse_fasta(text)`: parse one or more FASTA records. Raises on
/// sequence data before a header, an empty id, or a record with no sequence.
#[native]
#[effects()]
#[must_use]
fn parse_fasta<'gc>(_ctx: Ctx<'gc>, text: &str) -> Raisable<Vec<SeqRecord>> {
    match parse_fasta_impl(text) {
        Ok(v) => Raisable::Ok(v),
        Err(e) => raise(e),
    }
}

/// `bio::parse_fastq(text)`: parse strict four-line FASTQ records and check
/// that sequence and quality lengths agree.
#[native]
#[effects()]
#[must_use]
fn parse_fastq<'gc>(_ctx: Ctx<'gc>, text: &str) -> Raisable<Vec<SeqRecord>> {
    match parse_fastq_impl(text) {
        Ok(v) => Raisable::Ok(v),
        Err(e) => raise(e),
    }
}

fn comp_base(b: char, rna: bool) -> Option<char> {
    Some(match b {
        'A' if rna => 'U',
        'A' => 'T',
        'C' => 'G',
        'G' => 'C',
        'T' => 'A',
        'U' => 'A',
        'R' => 'Y',
        'Y' => 'R',
        'S' => 'S',
        'W' => 'W',
        'K' => 'M',
        'M' => 'K',
        'B' => 'V',
        'D' => 'H',
        'H' => 'D',
        'V' => 'B',
        'N' => 'N',
        '-' => '-',
        _ => return None,
    })
}

/// `bio::reverse_complement(seq)`: reverse complement of a DNA or RNA
/// sequence, including IUPAC ambiguity symbols. RNA input (U and no T)
/// yields RNA output; otherwise the output is DNA. Raises on a non-IUPAC byte.
#[native]
#[effects()]
#[must_use]
fn reverse_complement<'gc>(_ctx: Ctx<'gc>, seq: &str) -> Raisable<String> {
    let mut out = String::with_capacity(seq.len());
    let cleaned = clean_seq(seq);
    let rna = cleaned.contains('U') && !cleaned.contains('T');
    for c in cleaned.chars().rev() {
        let Some(rc) = comp_base(c, rna) else {
            return raise(format!(
                "reverse_complement: {c:?} is not an IUPAC nucleotide"
            ));
        };
        out.push(rc);
    }
    Raisable::Ok(out)
}

/// `bio::base_counts(seq)`: `[A, C, G, T+U, other]` counts in a nucleotide
/// sequence, case-insensitive and whitespace-free.
#[native]
#[effects()]
#[must_use]
fn base_counts<'gc>(_ctx: Ctx<'gc>, seq: &str) -> Vec<i64> {
    let mut out = vec![0; 5];
    for c in clean_seq(seq).chars() {
        match c {
            'A' => out[0] += 1,
            'C' => out[1] += 1,
            'G' => out[2] += 1,
            'T' | 'U' => out[3] += 1,
            _ => out[4] += 1,
        }
    }
    out
}

/// `bio::gc_fraction(seq)`: `(G + C) / sequence length`, dimensionless.
/// Ambiguous symbols count in the denominator, the strict convention a
/// pipeline can defend. Raises on an empty sequence.
#[native]
#[effects()]
#[must_use]
fn gc_fraction<'gc>(_ctx: Ctx<'gc>, seq: &str) -> Raisable<f64> {
    let counts = base_counts(_ctx, seq);
    let n: i64 = counts.iter().sum();
    if n == 0 {
        return raise("gc_fraction: empty sequence");
    }
    Raisable::Ok((counts[1] + counts[2]) as f64 / n as f64)
}

/// `bio::len(seq)`: sequence length after whitespace removal, as an integer
/// count. Mimas kits pin the biological unit (`bp` or `aa`) at the call site.
#[native]
#[effects()]
#[must_use]
fn len<'gc>(_ctx: Ctx<'gc>, seq: &str) -> i64 {
    clean_seq(seq).chars().count() as i64
}

fn codon_aa(codon: &str) -> &'static str {
    match codon {
        "TTT" | "TTC" => "F",
        "TTA" | "TTG" | "CTT" | "CTC" | "CTA" | "CTG" => "L",
        "ATT" | "ATC" | "ATA" => "I",
        "ATG" => "M",
        "GTT" | "GTC" | "GTA" | "GTG" => "V",
        "TCT" | "TCC" | "TCA" | "TCG" | "AGT" | "AGC" => "S",
        "CCT" | "CCC" | "CCA" | "CCG" => "P",
        "ACT" | "ACC" | "ACA" | "ACG" => "T",
        "GCT" | "GCC" | "GCA" | "GCG" => "A",
        "TAT" | "TAC" => "Y",
        "TAA" | "TAG" | "TGA" => "*",
        "CAT" | "CAC" => "H",
        "CAA" | "CAG" => "Q",
        "AAT" | "AAC" => "N",
        "AAA" | "AAG" => "K",
        "GAT" | "GAC" => "D",
        "GAA" | "GAG" => "E",
        "TGT" | "TGC" => "C",
        "TGG" => "W",
        "CGT" | "CGC" | "CGA" | "CGG" | "AGA" | "AGG" => "R",
        "GGT" | "GGC" | "GGA" | "GGG" => "G",
        _ => "X",
    }
}

/// `bio::translate(seq, frame?)`: standard-code translation of DNA or RNA.
/// `frame` is 0, 1 or 2 (default 0); trailing partial codons are ignored,
/// stops are `*`, and ambiguous codons are `X`.
#[native]
#[effects()]
#[must_use]
fn translate<'gc>(_ctx: Ctx<'gc>, seq: &str, frame: Option<i64>) -> Raisable<String> {
    let frame = frame.unwrap_or(0);
    if !(0..=2).contains(&frame) {
        return raise(format!("translate: frame must be 0, 1 or 2, got {frame}"));
    }
    let s = clean_seq(seq).replace('U', "T");
    let mut out = String::new();
    for chunk in s
        .as_bytes()
        .get(frame as usize..)
        .unwrap_or(&[])
        .chunks_exact(3)
    {
        let codon = std::str::from_utf8(chunk).unwrap_or("NNN");
        out.push_str(codon_aa(codon));
    }
    Raisable::Ok(out)
}

fn aa_mass(c: char) -> Option<f64> {
    Some(match c {
        'A' => 89.0935,
        'R' => 174.2017,
        'N' => 132.1184,
        'D' => 133.1032,
        'C' => 121.1590,
        'E' => 147.1299,
        'Q' => 146.1451,
        'G' => 75.0669,
        'H' => 155.1552,
        'I' => 131.1736,
        'L' => 131.1736,
        'K' => 146.1882,
        'M' => 149.2124,
        'F' => 165.1900,
        'P' => 115.1310,
        'S' => 105.0930,
        'T' => 119.1197,
        'W' => 204.2262,
        'Y' => 181.1894,
        'V' => 117.1469,
        _ => return None,
    })
}

/// `bio::protein_mass(seq)`: neutral polypeptide mass in daltons from
/// average free-amino-acid masses, less the water released by each
/// peptide bond. `*` stop symbols are ignored; any other nonstandard
/// residue raises.
#[native]
#[effects()]
#[must_use]
fn protein_mass<'gc>(_ctx: Ctx<'gc>, seq: &str) -> Raisable<f64> {
    let cleaned = clean_seq(seq);
    if cleaned.is_empty() || cleaned.chars().all(|c| c == '*') {
        return raise("protein_mass: no amino-acid residues");
    }
    let mut sum = 0.0;
    let mut residues = 0i64;
    for c in cleaned.chars() {
        if c == '*' {
            continue;
        }
        let Some(m) = aa_mass(c) else {
            return raise(format!("protein_mass: {c:?} is not a standard amino acid"));
        };
        sum += m;
        residues += 1;
    }
    // `aa_mass` tabulates the free amino acids. Condensing n of them
    // into a chain releases n−1 waters, so subtract those waters rather
    // than adding one to the free-mass sum.
    Raisable::Ok(sum - (residues - 1) as f64 * 18.01528)
}

fn kd(c: char) -> Option<f64> {
    Some(match c {
        'A' => 1.8,
        'R' => -4.5,
        'N' => -3.5,
        'D' => -3.5,
        'C' => 2.5,
        'E' => -3.5,
        'Q' => -3.5,
        'G' => -0.4,
        'H' => -3.2,
        'I' => 4.5,
        'L' => 3.8,
        'K' => -3.9,
        'M' => 1.9,
        'F' => 2.8,
        'P' => -1.6,
        'S' => -0.8,
        'T' => -0.7,
        'W' => -0.9,
        'Y' => -1.3,
        'V' => 4.2,
        _ => return None,
    })
}

/// `bio::hydropathy(seq)`: Kyte–Doolittle hydropathy per residue. Stop
/// symbols are omitted; unknown residues raise.
#[native]
#[effects()]
#[must_use]
fn hydropathy<'gc>(_ctx: Ctx<'gc>, seq: &str) -> Raisable<Vec<f64>> {
    let mut out = Vec::new();
    for c in clean_seq(seq).chars() {
        if c == '*' {
            continue;
        }
        let Some(v) = kd(c) else {
            return raise(format!("hydropathy: {c:?} is not a standard amino acid"));
        };
        out.push(v);
    }
    Raisable::Ok(out)
}

// NCBI BLAST matrix BLOSUM62, in half-bit units.
const BLOSUM62_ORDER: &[u8] = b"ARNDCQEGHILKMFPSTWYVBZX*";
const BLOSUM62: [[i32; 24]; 24] = [
    [
        4, -1, -2, -2, 0, -1, -1, 0, -2, -1, -1, -1, -1, -2, -1, 1, 0, -3, -2, 0, -2, -1, 0, -4,
    ],
    [
        -1, 5, 0, -2, -3, 1, 0, -2, 0, -3, -2, 2, -1, -3, -2, -1, -1, -3, -2, -3, -1, 0, -1, -4,
    ],
    [
        -2, 0, 6, 1, -3, 0, 0, 0, 1, -3, -3, 0, -2, -3, -2, 1, 0, -4, -2, -3, 3, 0, -1, -4,
    ],
    [
        -2, -2, 1, 6, -3, 0, 2, -1, -1, -3, -4, -1, -3, -3, -1, 0, -1, -4, -3, -3, 4, 1, -1, -4,
    ],
    [
        0, -3, -3, -3, 9, -3, -4, -3, -3, -1, -1, -3, -1, -2, -3, -1, -1, -2, -2, -1, -3, -3, -2,
        -4,
    ],
    [
        -1, 1, 0, 0, -3, 5, 2, -2, 0, -3, -2, 1, 0, -3, -1, 0, -1, -2, -1, -2, 0, 3, -1, -4,
    ],
    [
        -1, 0, 0, 2, -4, 2, 5, -2, 0, -3, -3, 1, -2, -3, -1, 0, -1, -3, -2, -2, 1, 4, -1, -4,
    ],
    [
        0, -2, 0, -1, -3, -2, -2, 6, -2, -4, -4, -2, -3, -3, -2, 0, -2, -2, -3, -3, -1, -2, -1, -4,
    ],
    [
        -2, 0, 1, -1, -3, 0, 0, -2, 8, -3, -3, -1, -2, -1, -2, -1, -2, -2, 2, -3, 0, 0, -1, -4,
    ],
    [
        -1, -3, -3, -3, -1, -3, -3, -4, -3, 4, 2, -3, 1, 0, -3, -2, -1, -3, -1, 3, -3, -3, -1, -4,
    ],
    [
        -1, -2, -3, -4, -1, -2, -3, -4, -3, 2, 4, -2, 2, 0, -3, -2, -1, -2, -1, 1, -4, -3, -1, -4,
    ],
    [
        -1, 2, 0, -1, -3, 1, 1, -2, -1, -3, -2, 5, -1, -3, -1, 0, -1, -3, -2, -2, 0, 1, -1, -4,
    ],
    [
        -1, -1, -2, -3, -1, 0, -2, -3, -2, 1, 2, -1, 5, 0, -2, -1, -1, -1, -1, 1, -3, -1, -1, -4,
    ],
    [
        -2, -3, -3, -3, -2, -3, -3, -3, -1, 0, 0, -3, 0, 6, -4, -2, -2, 1, 3, -1, -3, -3, -1, -4,
    ],
    [
        -1, -2, -2, -1, -3, -1, -1, -2, -2, -3, -3, -1, -2, -4, 7, -1, -1, -4, -3, -2, -2, -1, -2,
        -4,
    ],
    [
        1, -1, 1, 0, -1, 0, 0, 0, -1, -2, -2, 0, -1, -2, -1, 4, 1, -3, -2, -2, 0, 0, 0, -4,
    ],
    [
        0, -1, 0, -1, -1, -1, -1, -2, -2, -1, -1, -1, -1, -2, -1, 1, 5, -2, -2, 0, -1, -1, 0, -4,
    ],
    [
        -3, -3, -4, -4, -2, -2, -3, -2, -2, -3, -2, -3, -1, 1, -4, -3, -2, 11, 2, -3, -4, -3, -2,
        -4,
    ],
    [
        -2, -2, -2, -3, -2, -1, -2, -3, 2, -1, -1, -2, -1, 3, -3, -2, -2, 2, 7, -1, -3, -2, -1, -4,
    ],
    [
        0, -3, -3, -3, -1, -2, -2, -3, -3, 3, 1, -2, 1, -1, -2, -2, 0, -3, -1, 4, -3, -2, -1, -4,
    ],
    [
        -2, -1, 3, 4, -3, 0, 1, -1, 0, -3, -4, 0, -3, -3, -2, 0, -1, -4, -3, -3, 4, 1, -1, -4,
    ],
    [
        -1, 0, 0, 1, -3, 3, 4, -2, 0, -3, -3, 1, -1, -3, -1, 0, -1, -3, -2, -2, 1, 4, -1, -4,
    ],
    [
        0, -1, -1, -1, -2, -1, -1, -1, -1, -1, -1, -1, -1, -1, -2, 0, 0, -2, -1, -1, -1, -1, -1, -4,
    ],
    [
        -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4, -4,
        1,
    ],
];

fn blosum62(a: u8, b: u8) -> f64 {
    let ix = |x: u8| {
        BLOSUM62_ORDER.iter().position(|c| *c == x).unwrap_or(22) // unknown or unusual residues score as X
    };
    BLOSUM62[ix(a)][ix(b)] as f64
}

fn align_impl_scored(
    target: &str,
    query: &str,
    local: bool,
    gap: f64,
    score: impl Fn(u8, u8) -> f64,
) -> Result<Alignment, String> {
    let a = clean_seq(target).into_bytes();
    let b = clean_seq(query).into_bytes();
    let (n, m) = (a.len(), b.len());
    if n == 0 || m == 0 {
        return Err("align: both sequences must be nonempty".into());
    }
    let cells = (n + 1).saturating_mul(m + 1);
    if cells > 8_000_000 {
        return Err(format!("align: {n}×{m} needs {cells} dynamic-programming cells; exact alignment is capped at 8,000,000"));
    }
    let w = m + 1;
    let mut dp = vec![0.0f64; cells];
    let mut tb = vec![0u8; cells]; // 0 stop/diag, 1 up/target gap in query, 2 left/query gap in target
    for i in 1..=n {
        dp[i * w] = if local { 0.0 } else { i as f64 * gap };
        tb[i * w] = if local { 0 } else { 1 };
    }
    for j in 1..=m {
        dp[j] = if local { 0.0 } else { j as f64 * gap };
        tb[j] = if local { 0 } else { 2 };
    }
    for i in 1..=n {
        for j in 1..=m {
            let sub = dp[(i - 1) * w + j - 1] + score(a[i - 1], b[j - 1]);
            let up = dp[(i - 1) * w + j] + gap;
            let left = dp[i * w + j - 1] + gap;
            let mut best = if local {
                0.0f64.max(sub).max(up).max(left)
            } else {
                sub.max(up).max(left)
            };
            let mut dir = if best == sub {
                0
            } else if best == up {
                1
            } else {
                2
            };
            if local && best == 0.0 {
                best = 0.0;
                dir = 0;
            }
            dp[i * w + j] = best;
            tb[i * w + j] = dir;
        }
    }
    let (mut i, mut j, score) = if local {
        let mut best = (0usize, 0usize, 0.0);
        for i in 0..=n {
            for j in 0..=m {
                let v = dp[i * w + j];
                if v > best.2 {
                    best = (i, j, v);
                }
            }
        }
        best
    } else {
        (n, m, dp[n * w + m])
    };
    let end = (i, j);
    let mut at = String::new();
    let mut aq = String::new();
    while i > 0 || j > 0 {
        let dir = tb[i * w + j];
        if local && (dp[i * w + j] == 0.0 || (i == 0 && j == 0)) {
            break;
        }
        if i > 0 && j > 0 && dir == 0 {
            at.push(a[i - 1] as char);
            aq.push(b[j - 1] as char);
            i -= 1;
            j -= 1;
        } else if i > 0 && (dir == 1 || j == 0) {
            at.push(a[i - 1] as char);
            aq.push('-');
            i -= 1;
        } else if j > 0 {
            at.push('-');
            aq.push(b[j - 1] as char);
            j -= 1;
        } else {
            break;
        }
    }
    let start = (i, j);
    let at: String = at.chars().rev().collect();
    let aq: String = aq.chars().rev().collect();
    let columns = at.len() as i64;
    let matches = at
        .bytes()
        .zip(aq.bytes())
        .filter(|(x, y)| x == y && *x != b'-')
        .count() as i64;
    Ok(Alignment {
        score,
        target: at,
        query: aq,
        target_start: start.0 as i64,
        target_end: end.0 as i64,
        query_start: start.1 as i64,
        query_end: end.1 as i64,
        matches,
        columns,
        identity: if columns == 0 {
            0.0
        } else {
            matches as f64 / columns as f64
        },
    })
}

fn align_impl(
    target: &str,
    query: &str,
    local: bool,
    match_score: f64,
    mismatch: f64,
    gap: f64,
) -> Result<Alignment, String> {
    align_impl_scored(target, query, local, gap, |a, b| {
        if a == b {
            match_score
        } else {
            mismatch
        }
    })
}

/// `bio::align_global(target, query, match?, mismatch?, gap?)`: exact
/// Needleman–Wunsch global alignment with linear gaps. Defaults are
/// match +1, mismatch −1, gap −2. Exact quadratic dynamic programming is
/// honest but capped at eight million cells.
#[native]
#[effects()]
#[must_use]
fn align_global<'gc>(
    _ctx: Ctx<'gc>,
    target: &str,
    query: &str,
    match_score: Option<f64>,
    mismatch: Option<f64>,
    gap: Option<f64>,
) -> Raisable<Alignment> {
    match align_impl(
        target,
        query,
        false,
        match_score.unwrap_or(1.0),
        mismatch.unwrap_or(-1.0),
        gap.unwrap_or(-2.0),
    ) {
        Ok(v) => Raisable::Ok(v),
        Err(e) => raise(e),
    }
}

/// `bio::align_local(target, query, match?, mismatch?, gap?)`: exact
/// Smith–Waterman local alignment with linear gaps, same scoring defaults
/// and cell cap as `align_global`.
#[native]
#[effects()]
#[must_use]
fn align_local<'gc>(
    _ctx: Ctx<'gc>,
    target: &str,
    query: &str,
    match_score: Option<f64>,
    mismatch: Option<f64>,
    gap: Option<f64>,
) -> Raisable<Alignment> {
    match align_impl(
        target,
        query,
        true,
        match_score.unwrap_or(1.0),
        mismatch.unwrap_or(-1.0),
        gap.unwrap_or(-2.0),
    ) {
        Ok(v) => Raisable::Ok(v),
        Err(e) => raise(e),
    }
}

/// `bio::align_protein_global(target, query, gap?)`: exact global protein
/// alignment with the NCBI BLOSUM62 matrix in half-bit units and a linear
/// gap penalty (default −5). Ambiguous B/Z/X and stop symbols use the
/// matrix's own rows; other unknown bytes score as X. Affine gaps are a
/// deliberate next step, not hidden inside this simpler contract.
#[native]
#[effects()]
#[must_use]
fn align_protein_global<'gc>(
    _ctx: Ctx<'gc>,
    target: &str,
    query: &str,
    gap: Option<f64>,
) -> Raisable<Alignment> {
    match align_impl_scored(target, query, false, gap.unwrap_or(-5.0), blosum62) {
        Ok(v) => Raisable::Ok(v),
        Err(e) => raise(e),
    }
}

/// `bio::align_protein_local(target, query, gap?)`: exact Smith–Waterman
/// protein alignment with the same BLOSUM62/linear-gap contract as
/// `align_protein_global`.
#[native]
#[effects()]
#[must_use]
fn align_protein_local<'gc>(
    _ctx: Ctx<'gc>,
    target: &str,
    query: &str,
    gap: Option<f64>,
) -> Raisable<Alignment> {
    match align_impl_scored(target, query, true, gap.unwrap_or(-5.0), blosum62) {
        Ok(v) => Raisable::Ok(v),
        Err(e) => raise(e),
    }
}

/// Install `bio`. Part of every runtime's library.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("bio");
    m.add_adt::<SeqRecord>();
    m.add_adt::<Alignment>();
    m.add(parse_fasta);
    m.add(parse_fastq);
    m.add(reverse_complement);
    m.add(base_counts);
    m.add(gc_fraction);
    m.add(len);
    m.add(translate);
    m.add(protein_mass);
    m.add(hydropathy);
    m.add(align_global);
    m.add(align_local);
    m.add(align_protein_global);
    m.add(align_protein_local);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fasta_round_trip_shape() {
        let rs = parse_fasta_impl(">x first record\nac gt\nNN\n>y\nTT\n").unwrap();
        assert_eq!(rs.len(), 2);
        assert_eq!(rs[0].id, "x");
        assert_eq!(rs[0].description, "first record");
        assert_eq!(rs[0].sequence, "ACGTNN");
    }

    #[test]
    fn fastq_quality_length_is_checked() {
        assert!(parse_fastq_impl("@r\nAC\n+\n!!").is_ok());
        assert!(parse_fastq_impl("@r\nAC\n+\n!").is_err());
    }

    #[test]
    fn complement_translation_and_mass() {
        assert_eq!(comp_base('R', false), Some('Y'));
        assert_eq!(comp_base('A', true), Some('U'));
        assert_eq!(
            parse_fasta_impl(">x\nATGAAATGA").unwrap()[0].sequence,
            "ATGAAATGA"
        );
        assert_eq!(codon_aa("ATG"), "M");
        assert!(aa_mass('M').unwrap() > 149.0);
        let ag = aa_mass('A').unwrap() + aa_mass('G').unwrap() - 18.01528;
        assert!((ag - 146.14512).abs() < 1e-8);
    }

    #[test]
    fn alignment_examples() {
        let a = align_impl("GAACTTT", "GATTT", false, 1.0, -1.0, -2.0).unwrap();
        assert_eq!(a.score, 1.0);
        assert_eq!(a.columns, 7);
        assert!(a.target.contains('-') || a.query.contains('-'));
        let l = align_impl("TTGACCTCC", "GACC", true, 1.0, -1.0, -2.0).unwrap();
        assert_eq!(l.target, "GACC");
        assert_eq!(l.score, 4.0);
        assert_eq!(blosum62(b'W', b'W'), 11.0);
        assert_eq!(blosum62(b'A', b'R'), -1.0);
        let p = align_impl_scored("WGA", "WAA", false, -5.0, blosum62).unwrap();
        assert_eq!(p.score, 11.0 + 4.0 + blosum62(b'G', b'A'));
    }
}
