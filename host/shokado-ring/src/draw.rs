//! What a writer publishes, and the checks a publish runs before the draw
//! may see it.
//!
//! A slot holds one byte arena. A publish names a byte span of the arena
//! for each buffer of the layout. The first layout buffer holds the
//! records. An indexed draw also needs the [`INDEX_BUFFER`] span.

use crate::ring::RingLayout;
use std::fmt;

/// Bytes in one index.
pub const INDEX_BYTES: u64 = 4;

/// The name of the index buffer in a layout's buffer set.
pub const INDEX_BUFFER: &str = "index";

/// What the records are drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Topology {
    Triangles,
    Lines,
    Points,
    /// One record per instance of the draw's own geometry.
    Instances,
}

impl Topology {
    /// Records (or indices) per primitive.
    pub fn per_primitive(self) -> u64 {
        match self {
            Topology::Triangles => 3,
            Topology::Lines => 2,
            Topology::Points | Topology::Instances => 1,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Topology::Triangles => "triangles",
            Topology::Lines => "lines",
            Topology::Points => "points",
            Topology::Instances => "instances",
        }
    }
}

/// A named byte range in a slot arena.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawSpan {
    pub name: String,
    pub offset: u64,
    pub bytes: u64,
}

impl DrawSpan {
    pub fn new(name: &str, offset: u64, bytes: u64) -> DrawSpan {
        DrawSpan {
            name: name.to_string(),
            offset,
            bytes,
        }
    }
}

/// One publish: the topology, the record count, a span for each named
/// buffer, the indices (empty unless indexed) and the draw range (`first`,
/// `count`) in records, or in indices when indexed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawDesc {
    pub topology: Topology,
    pub indexed: bool,
    pub vertex_count: u64,
    pub spans: Vec<DrawSpan>,
    pub indices: Vec<u32>,
    pub first: u64,
    pub count: u64,
}

/// Why a publish was refused. The drawn slot keeps drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PublishError {
    /// Points and instances take no index buffer.
    BadTopology { topology: Topology },
    /// A layout buffer has no span, a span names no layout buffer, or a
    /// buffer has two spans.
    BufferSet { name: String },
    /// A span ends past the arena (`end` is `None` when the sum overflows).
    SpanOverflow {
        at: usize,
        name: String,
        end: Option<u64>,
        alloc: u64,
    },
    /// Two spans share a byte.
    SpanOverlap {
        first: usize,
        second: usize,
        names: String,
    },
    /// A span holds fewer bytes than its records or indices need.
    ShortBuffer { name: String, need: u64, have: u64 },
    /// Indices given to a draw that is not indexed.
    UnexpectedIndices { len: usize },
    /// The record or index count is not a whole number of primitives.
    Ragged { len: u64, per: u64 },
    /// An index at or past the record count (the first one found).
    IndexOutOfRange { at: usize, index: u32, count: u64 },
    /// The draw range ends past the records or indices (`end` is `None`
    /// when the sum overflows).
    DrawRange { end: Option<u64>, limit: u64 },
}

impl PublishError {
    /// The fault code that the Lina kit gives for the same publish.
    pub fn code(&self) -> &'static str {
        match self {
            PublishError::BadTopology { .. } => "bad_topology",
            PublishError::BufferSet { .. } => "buffer_set",
            PublishError::SpanOverflow { .. } => "span_overflow",
            PublishError::SpanOverlap { .. } => "span_overlap",
            PublishError::ShortBuffer { .. } => "short_buffer",
            PublishError::UnexpectedIndices { .. } => "unexpected_indices",
            PublishError::Ragged { .. } => "ragged",
            PublishError::IndexOutOfRange { .. } => "index_out_of_range",
            PublishError::DrawRange { .. } => "draw_range",
        }
    }
}

impl fmt::Display for PublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PublishError::BadTopology { topology } => {
                write!(f, "a {} draw takes no index buffer", topology.name())
            }
            PublishError::BufferSet { name } => {
                write!(
                    f,
                    "buffer `{}` does not match the layout's buffer set",
                    name
                )
            }
            PublishError::SpanOverflow {
                at,
                name,
                end,
                alloc,
            } => match end {
                Some(end) => write!(
                    f,
                    "span {} (`{}`) ends at {}, past the {}-byte arena",
                    at, name, end, alloc
                ),
                None => write!(f, "span {} (`{}`) ends past the largest offset", at, name),
            },
            PublishError::SpanOverlap {
                first,
                second,
                names,
            } => {
                write!(f, "spans {} and {} ({}) share bytes", first, second, names)
            }
            PublishError::ShortBuffer { name, need, have } => {
                write!(
                    f,
                    "buffer `{}` needs {} bytes and holds {}",
                    name, need, have
                )
            }
            PublishError::UnexpectedIndices { len } => {
                write!(f, "{} indices given to a draw that is not indexed", len)
            }
            PublishError::Ragged { len, per } => {
                write!(f, "{} is not a whole number of primitives of {}", len, per)
            }
            PublishError::IndexOutOfRange { at, index, count } => {
                write!(
                    f,
                    "index {} at {} is not below the record count {}",
                    index, at, count
                )
            }
            PublishError::DrawRange { end, limit } => match end {
                Some(end) => write!(f, "the draw range ends at {}, past {}", end, limit),
                None => write!(f, "the draw range ends past the largest count"),
            },
        }
    }
}

impl std::error::Error for PublishError {}

fn span_named<'a>(d: &'a DrawDesc, name: &str) -> Option<&'a DrawSpan> {
    d.spans.iter().find(|s| s.name == name)
}

// r[impl bento.ring.validate]
/// Checks a publish against `layout` and an arena of `alloc` bytes. The
/// first failed check gives the error, in the same order as the Lina kit.
/// Gives the bytes the spans cover.
pub fn validate_draw(layout: &RingLayout, alloc: u64, d: &DrawDesc) -> Result<u64, PublishError> {
    if d.indexed && matches!(d.topology, Topology::Points | Topology::Instances) {
        return Err(PublishError::BadTopology {
            topology: d.topology,
        });
    }
    // The buffer set: every layout buffer once, nothing else.
    let mut seen: Vec<&str> = Vec::new();
    for s in &d.spans {
        if seen.contains(&s.name.as_str()) || !layout.buffers.contains(&s.name) {
            return Err(PublishError::BufferSet {
                name: s.name.clone(),
            });
        }
        seen.push(&s.name);
    }
    for b in &layout.buffers {
        if !seen.contains(&b.as_str()) {
            return Err(PublishError::BufferSet { name: b.clone() });
        }
    }
    if d.indexed && !layout.buffers.iter().any(|b| b == INDEX_BUFFER) {
        return Err(PublishError::BufferSet {
            name: INDEX_BUFFER.to_string(),
        });
    }
    // Each span sits inside the arena.
    let mut used = 0;
    for (at, s) in d.spans.iter().enumerate() {
        let end = s.offset.checked_add(s.bytes);
        match end {
            Some(end) if end <= alloc => used = used.max(end),
            _ => {
                return Err(PublishError::SpanOverflow {
                    at,
                    name: s.name.clone(),
                    end,
                    alloc,
                })
            }
        }
    }
    // No two spans share a byte (every end fits the arena by now).
    for (i, p) in d.spans.iter().enumerate() {
        for (j, q) in d.spans.iter().enumerate().skip(i + 1) {
            if p.bytes > 0
                && q.bytes > 0
                && p.offset < q.offset + q.bytes
                && q.offset < p.offset + p.bytes
            {
                return Err(PublishError::SpanOverlap {
                    first: i,
                    second: j,
                    names: format!("{}/{}", p.name, q.name),
                });
            }
        }
    }
    // The record buffer holds every record, and the index buffer every index.
    let records = layout.buffers.first().map(String::as_str).unwrap_or("");
    let have = span_named(d, records).map_or(0, |s| s.bytes);
    let need = d.vertex_count.saturating_mul(layout.stride);
    if need > have {
        return Err(PublishError::ShortBuffer {
            name: records.to_string(),
            need,
            have,
        });
    }
    if d.indexed {
        let have = span_named(d, INDEX_BUFFER).map_or(0, |s| s.bytes);
        let need = (d.indices.len() as u64).saturating_mul(INDEX_BYTES);
        if need > have {
            return Err(PublishError::ShortBuffer {
                name: INDEX_BUFFER.to_string(),
                need,
                have,
            });
        }
    }
    // The topology: whole primitives, and every index below the record count.
    let per = d.topology.per_primitive();
    if !d.indexed {
        if !d.indices.is_empty() {
            return Err(PublishError::UnexpectedIndices {
                len: d.indices.len(),
            });
        }
        if !d.vertex_count.is_multiple_of(per) {
            return Err(PublishError::Ragged {
                len: d.vertex_count,
                per,
            });
        }
    } else {
        let len = d.indices.len() as u64;
        if !len.is_multiple_of(per) {
            return Err(PublishError::Ragged { len, per });
        }
        if let Some(at) = d
            .indices
            .iter()
            .position(|&i| u64::from(i) >= d.vertex_count)
        {
            return Err(PublishError::IndexOutOfRange {
                at,
                index: d.indices[at],
                count: d.vertex_count,
            });
        }
    }
    // The draw range sits inside the records or the indices.
    let limit = if d.indexed {
        d.indices.len() as u64
    } else {
        d.vertex_count
    };
    let end = d.first.checked_add(d.count);
    match end {
        Some(end) if end <= limit => Ok(used),
        _ => Err(PublishError::DrawRange { end, limit }),
    }
}
