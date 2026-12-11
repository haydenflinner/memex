//! Bulk buffers beside the JSON wire.
//!
//! A host reads eval's results as JSON text. That is right for small
//! values: a spec is a few numbers and a colour. It is wrong for bulk
//! data, the pixels of an `Img::Raster` first, later a mesh's vertex
//! buffer, a path's points or audio samples. Text costs base64 here, a
//! string copy through every layer after, and a decode loop at the host.
//!
//! This module is the second way out, the bulk feed. While a **sink** is open, a
//! serializer hands a buffer to [`put`] and writes the index it gets back
//! (`"bin": 3`) where it would have written the bytes as text. The host
//! takes the buffers with [`take`] after the call and reads each one as a
//! typed array. A buffer is an `Arc<[u8]>`, so handing one over copies a
//! pointer.
//!
//! The sink is closed unless a caller opens it. With no sink, [`put`]
//! answers `None` and the serializer writes text as it always did. A host
//! that never opens one sees the same bytes on the wire as before this
//! module was written.
//!
//! The sink is thread-local: a wasm instance has one thread, and a native
//! host serializes a frame on the thread that asked for it.
// r[impl page.bulk]
// r[impl page.bulk.opt-in]
use std::cell::RefCell;
use std::sync::Arc;

/// What one element of a buffer is. The host picks its typed-array view
/// from it (`Uint8Array`, `Int32Array`, `Float32Array`, `Float64Array`).
/// Elements are little-endian, the order of wasm memory and of every
/// machine a host runs on.
// r[impl page.bulk.elem]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elem {
    U8,
    I32,
    F32,
    F64,
}

impl Elem {
    /// Bytes in one element.
    pub fn size(self) -> usize {
        match self {
            Elem::U8 => 1,
            Elem::I32 | Elem::F32 => 4,
            Elem::F64 => 8,
        }
    }

    /// The wire name, for a host that is not JavaScript.
    pub fn name(self) -> &'static str {
        match self {
            Elem::U8 => "u8",
            Elem::I32 => "i32",
            Elem::F32 => "f32",
            Elem::F64 => "f64",
        }
    }
}

/// One buffer a serializer handed over: its element type and its bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Buf {
    pub elem: Elem,
    pub bytes: Arc<[u8]>,
}

impl Buf {
    /// How many elements the buffer holds.
    pub fn len(&self) -> usize {
        self.bytes.len() / self.elem.size()
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

thread_local! {
    static SINK: RefCell<Option<Vec<Buf>>> = const { RefCell::new(None) };
}

/// Open the sink. Buffers a serializer puts from now on are kept for
/// [`take`]. Opening an open sink drops what it held: a call that failed
/// before its `take` must not leave buffers for the next call.
pub fn open() {
    SINK.with(|s| *s.borrow_mut() = Some(Vec::new()));
}

/// Close the sink and hand over its buffers, in index order. Empty when
/// no sink was open.
pub fn take() -> Vec<Buf> {
    SINK.with(|s| s.borrow_mut().take()).unwrap_or_default()
}

/// Whether a sink is open on this thread.
pub fn is_open() -> bool {
    SINK.with(|s| s.borrow().is_some())
}

/// Hand `bytes` to the open sink and answer its index, or `None` when no
/// sink is open and the caller must write text. The same allocation put
/// twice (one bitmap in a scene and in its binding's picture) gets one
/// index, so it crosses once.
// r[impl page.bulk.once]
pub fn put(elem: Elem, bytes: Arc<[u8]>) -> Option<usize> {
    SINK.with(|s| {
        let mut s = s.borrow_mut();
        let bufs = s.as_mut()?;
        if let Some(i) = bufs.iter().position(|b| b.elem == elem && Arc::ptr_eq(&b.bytes, &bytes)) {
            return Some(i);
        }
        bufs.push(Buf { elem, bytes });
        Some(bufs.len() - 1)
    })
}

/// [`put`] for a slice of `f32`: a vertex buffer, audio samples. Copies
/// the slice once, into the buffer the host takes.
pub fn put_f32(v: &[f32]) -> Option<usize> {
    if !is_open() {
        return None;
    }
    let mut bytes = Vec::with_capacity(v.len() * 4);
    for x in v {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    put(Elem::F32, bytes.into())
}

/// [`put`] for a slice of `f64`: a path's points, a column of numbers.
pub fn put_f64(v: &[f64]) -> Option<usize> {
    if !is_open() {
        return None;
    }
    let mut bytes = Vec::with_capacity(v.len() * 8);
    for x in v {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    put(Elem::F64, bytes.into())
}

/// [`put`] for a slice of `i32`: a mesh's index buffer.
pub fn put_i32(v: &[i32]) -> Option<usize> {
    if !is_open() {
        return None;
    }
    let mut bytes = Vec::with_capacity(v.len() * 4);
    for x in v {
        bytes.extend_from_slice(&x.to_le_bytes());
    }
    put(Elem::I32, bytes.into())
}

/// Run `f` with the sink open and answer its value with the buffers it
/// put. A native host and the tests call a serializer through this.
pub fn collect<T>(f: impl FnOnce() -> T) -> (T, Vec<Buf>) {
    open();
    let v = f();
    (v, take())
}

#[cfg(test)]
mod tests {
    use super::*;
    use lina::vm::Inspect;

    /// With no sink a serializer is told to write text.
    // r[verify page.bulk.opt-in]
    #[test]
    fn closed_sink_takes_nothing() {
        assert!(!is_open());
        assert_eq!(put(Elem::U8, vec![1u8, 2, 3].into()), None);
        assert_eq!(put_f32(&[1.0]), None);
        assert!(take().is_empty());
    }

    /// Buffers come back in the order of their indices, and the sink is
    /// closed after `take`.
    // r[verify page.bulk]
    #[test]
    fn open_sink_keeps_buffers_in_order() {
        let ((a, b), bufs) = collect(|| (put(Elem::U8, vec![9u8; 4].into()), put_f32(&[1.5, -2.0])));
        assert_eq!((a, b), (Some(0), Some(1)));
        assert_eq!(bufs.len(), 2);
        assert_eq!(&bufs[0].bytes[..], &[9, 9, 9, 9]);
        assert_eq!((bufs[1].elem, bufs[1].len()), (Elem::F32, 2));
        assert_eq!(&bufs[1].bytes[..4], &1.5f32.to_le_bytes());
        assert!(!is_open());
    }

    /// One allocation put twice is one buffer.
    // r[verify page.bulk.once]
    #[test]
    fn same_allocation_gets_one_index() {
        let shared: Arc<[u8]> = vec![7u8; 8].into();
        let (ix, bufs) = collect(|| {
            let a = put(Elem::U8, shared.clone());
            let b = put(Elem::U8, vec![7u8; 8].into());
            let c = put(Elem::U8, shared.clone());
            (a, b, c)
        });
        assert_eq!(ix, (Some(0), Some(1), Some(0)));
        assert_eq!(bufs.len(), 2);
    }

    /// A sink a failed call left open does not leak into the next one.
    #[test]
    fn open_twice_starts_empty() {
        open();
        put(Elem::U8, vec![1u8].into());
        open();
        assert!(take().is_empty());
    }

    fn ints(n: i64) -> Vec<Inspect> {
        (0..n).map(Inspect::Int).collect()
    }

    /// A long list of numbers in a value is a bulk feed when asked: the
    /// JSON holds its index and the buffer holds the numbers as `f64`.
    /// A list under 1,024 items, a list with a non-finite float, and
    /// every list when not asked keep the text form.
    // r[verify page.bulk.list]
    #[test]
    fn long_number_list_is_a_bulk_feed_when_asked() {
        let mixed: Vec<Inspect> =
            (0..1024).map(|i| if i % 2 == 0 { Inspect::Int(i) } else { Inspect::Float(i as f64 + 0.5) }).collect();
        let xs = Inspect::Array(mixed);
        let text = crate::inspect_json(&xs);
        assert_eq!(text.as_array().map(Vec::len), Some(1024));
        let (j, bufs) = collect(|| crate::inspect_json(&xs));
        assert_eq!(j, serde_json::json!({ "$bulk": 0 }));
        assert_eq!((bufs[0].elem, bufs[0].len()), (Elem::F64, 1024));
        for (i, want) in text.as_array().unwrap().iter().enumerate() {
            let got = f64::from_le_bytes(bufs[0].bytes[i * 8..i * 8 + 8].try_into().unwrap());
            assert_eq!(Some(got), want.as_f64(), "item {i}");
        }
        // the VM's packed form feeds ints directly, without boxing one
        // `Inspect` per element first
        let packed = Inspect::Ints(Arc::new((0..1024).collect::<Vec<_>>()));
        let (j, packed_bufs) = collect(|| crate::inspect_json(&packed));
        assert_eq!(j, serde_json::json!({ "$bulk": 0 }));
        assert_eq!((packed_bufs[0].elem, packed_bufs[0].len()), (Elem::F64, 1024));
        for i in 0..1024 {
            let got = f64::from_le_bytes(packed_bufs[0].bytes[i * 8..i * 8 + 8].try_into().unwrap());
            assert_eq!(got, i as f64, "packed item {i}");
        }
        // inside a struct, as a raster's `pixels` is
        let held = Inspect::Instance {
            type_name: "Img::Raster".into(),
            fields: vec![("cols".into(), Inspect::Int(32)), ("pixels".into(), Inspect::Array(ints(1024)))],
            variant: None,
        };
        let (j, bufs) = collect(|| crate::inspect_json(&held));
        assert_eq!(j, serde_json::json!({ "cols": 32, "pixels": { "$bulk": 0 } }));
        assert_eq!(bufs.len(), 1);
        // small content stays text, asked or not
        let (j, bufs) = collect(|| crate::inspect_json(&Inspect::Array(ints(1023))));
        assert_eq!(j.as_array().map(Vec::len), Some(1023));
        assert!(bufs.is_empty());
        // a non-finite float has a `$float` tag that a number cannot carry
        let mut v = ints(1024);
        v[5] = Inspect::Float(f64::NAN);
        let (j, bufs) = collect(|| crate::inspect_json(&Inspect::Array(v)));
        assert_eq!(j[5], serde_json::json!({ "$float": "nan" }));
        assert!(bufs.is_empty());
    }

    /// A long list's text is its head, how many more, and a digest. The
    /// first 400 characters, what a host shows, are the whole text's.
    /// A list of 64 items or fewer, or one whose text is short, prints
    /// whole.
    // r[verify page.bulk.value-text]
    #[test]
    fn long_list_text_keeps_its_head() {
        let whole = |n: i64| format!("[{}]", (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(", "));
        assert_eq!(crate::fmt_inspect(&Inspect::Array(ints(64))), whole(64));
        // 100 items, 388 characters: over 64 items but short, so whole
        assert_eq!(crate::fmt_inspect(&Inspect::Array(ints(100))), whole(100));
        let t = crate::fmt_inspect(&Inspect::Array(ints(65_536)));
        assert!(t.len() < 700, "{} bytes", t.len());
        assert_eq!(&t[..400], &whole(65_536)[..400]);
        assert!(t.contains(" more, digest ") && t.ends_with(']'), "{t}");
        // a change past the head is a different text
        let mut other = ints(65_536);
        other[60_000] = Inspect::Int(-1);
        assert_ne!(crate::fmt_inspect(&Inspect::Array(other)), t);
        // and the same list is the same text
        assert_eq!(crate::fmt_inspect(&Inspect::Array(ints(65_536))), t);
        // the packed representation's text is byte-identical, digest included
        let packed: Vec<i64> = (0..65_536).collect();
        assert_eq!(crate::fmt_inspect(&Inspect::Ints(Arc::new(packed))), t);
    }

    /// Every element type's wire bytes are little-endian.
    // r[verify page.bulk.elem]
    #[test]
    fn element_bytes_are_little_endian() {
        let (_, bufs) = collect(|| {
            put_i32(&[1, -1]);
            put_f64(&[0.5]);
        });
        assert_eq!(&bufs[0].bytes[..], &[1, 0, 0, 0, 255, 255, 255, 255]);
        assert_eq!((bufs[0].elem.name(), bufs[0].len()), ("i32", 2));
        assert_eq!(&bufs[1].bytes[..], &0.5f64.to_le_bytes());
        assert_eq!((bufs[1].elem.size(), bufs[1].len()), (8, 1));
    }
}
