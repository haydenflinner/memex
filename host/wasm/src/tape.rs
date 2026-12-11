//! Input-tape persistence through Vortex's synchronous array serde.
//!
//! A tape is one recorded frame per row, each frame the input JSON the host
//! feeds `gameFrameAt` (`held` key list, `mouseX`/`mouseY`/`mouseDown`, `dt`,
//! edge `events`, `pads`). Storing the JSON verbatim in a utf8 column wastes
//! ~90% of the blob on field-name ceremony, so v2 shreds the homogeneous
//! parts into typed columns BtrBlocks can actually compress:
//!
//! | column      | dtype          | content                                        |
//! |-------------|----------------|------------------------------------------------|
//! | `held`      | utf8           | compact JSON of the `held` value; `""` = absent |
//! | `mouseX`    | f64, nullable  | null when absent / non-numeric                  |
//! | `mouseY`    | f64, nullable  | null when absent / non-numeric                  |
//! | `mouseDown` | bool, nullable | null when absent / non-bool                     |
//! | `dt`        | f64, nullable  | seconds; `"<n><unit>"` strings normalize too    |
//! | `events`    | utf8           | compact JSON of the `events` value (sparse tail)|
//! | `pads`      | utf8           | compact JSON of the `pads` value                |
//! | `rest`      | utf8           | JSON object of every key the schema doesn't own |
//!
//! `mouseX`/`mouseY`/`dt` land in f64 columns where ALP/delta engage,
//! `mouseDown` in a bit-packed bool, and the constant `held`/`events`/`pads`
//! utf8 columns collapse into dictionary/run-end encodings. Values whose type
//! doesn't fit (a `mouseX` that's a string, an explicit `null`) are re-routed
//! into `rest`, so arbitrary frame shapes round-trip. A frame that isn't a
//! JSON object at all, or whose `rest` would collide with the escape key,
//! is stored whole under `{"$tape_raw": <verbatim string>}` and emitted
//! verbatim on decode.
//!
//! The blob is `[u32 LE header][vortex serialized array]`: the array tree
//! carries buffers + flatbuffer metadata but not dtype/len, so we frame the
//! count ourselves. v2 tags the header's top nibble with `0x1` and keeps the
//! count in the low 28 bits; v1 blobs carry a plain u32 count of a single
//! utf8 column. A v1 count ≥ 2²⁸ (268M frames ≈ 51 days at 60fps) is
//! implausible, so the tag can't be mistaken.
//!
//! Encode is *adaptive*: v1's whole-row run-end/dictionary wins when a tape
//! is dominated by a handful of identical frames (the seeded pong tape, idle
//! recordings). Eight columns of serialized nodes cost more than one dict,
//! while v2's typed columns win on busy tapes where every row is a unique
//! JSON string. `encode` emits whichever serializes smaller; decode reads
//! either. User pages persist tape cards, so v1 decoding is permanent.
//!
//! No async anywhere in this path. `ArrayRef::serialize` and
//! `SerializedArray::decode` are synchronous, so it runs in the wasm module
//! without a worker.

use serde_json::{Map, Value};
use vortex_array::arrays::bool::BoolArrayExt;
use vortex_array::arrays::primitive::PrimitiveArrayExt;
use vortex_array::arrays::struct_::StructArrayExt;
use vortex_array::arrays::{BoolArray, PrimitiveArray, StructArray, VarBinViewArray};
use vortex_array::dtype::{DType, FieldNames, Nullability, PType, StructFields};
use vortex_array::serde::{SerializeOptions, SerializedArray};
use vortex_array::session::ArraySessionExt;
use vortex_array::validity::Validity;
use vortex_array::{
    ArrayContext, ArrayRef, Canonical, ExecutionCtx, IntoArray, VortexSessionExecute,
};
use vortex_btrblocks::schemes::{float, integer, string};
use vortex_btrblocks::BtrBlocksCompressorBuilder;
use vortex_buffer::{BitBuffer, Buffer, ByteBuffer, ByteBufferMut};
use vortex_error::{vortex_err, VortexResult};
use vortex_session::registry::ReadContext;
use vortex_session::VortexSession;

/// The frame-JSON keys the v2 schema owns. Anything else a frame carries is
/// serialized into the `rest` column and merged back on decode.
const KNOWN_KEYS: [&str; 7] = [
    "held",
    "mouseX",
    "mouseY",
    "mouseDown",
    "dt",
    "events",
    "pads",
];

/// Escape-hatch key inside `rest`: when a row's `rest` is exactly
/// `{"$tape_raw": "<string>"}`, that string is the whole frame verbatim
/// (frames that aren't JSON objects, or whose own `rest` would be
/// indistinguishable from this escape).
const RAW_KEY: &str = "$tape_raw";

/// v2 blobs tag the frame-count header's top nibble. V1 counts are plain
/// u32s, and a ≥2²⁸-frame tape is physically implausible (~51 days at
/// 60fps), so `0x1`-tagged headers unambiguously mark the struct format.
const V2_TAG: u32 = 0x1000_0000;
const COUNT_MASK: u32 = 0x0FFF_FFFF;
const MAX_FRAMES: usize = COUNT_MASK as usize;

/// A session with only the encodings [`tape_compressor`] may emit. Decode
/// resolves serialized IDs through the same registry. `array_session()`
/// would register all nineteen built-in encodings plus the compression
/// plugins; starting from `ArraySession::empty()` and registering the ten
/// a tape can actually contain lets LTO strip the rest (Variant, Union,
/// Map, Decimal, Extension, the list layouts, PiecewiseSequence…).
fn tape_session() -> VortexSession {
    use vortex_array::aggregate_fn::session::AggregateFnSession;
    use vortex_array::arrays::{
        Bool, Chunked, Constant, Dict, Masked, Null, Primitive, Struct, VarBin, VarBinView,
    };
    use vortex_array::dtype::session::DTypeSession;
    use vortex_array::memory::MemorySession;
    use vortex_array::optimizer::kernels::KernelSession;
    use vortex_array::scalar_fn::session::ScalarFnSession;
    use vortex_array::session::ArraySession;
    use vortex_array::stats::session::StatsSession;

    let arrays = ArraySession::empty();
    // Canonical leaves a tape can carry plus the structural wrappers the
    // compressor/serializer produce: dict codes, sparse constants,
    // FSST's varbin children, chunked/masked framing.
    arrays.register(Null);
    arrays.register(Bool);
    arrays.register(Primitive);
    arrays.register(VarBinView);
    arrays.register(VarBin);
    arrays.register(Struct);
    arrays.register(Chunked);
    arrays.register(Constant);
    arrays.register(Dict);
    arrays.register(Masked);

    let session = VortexSession::empty()
        .with_some(arrays)
        .with::<KernelSession>()
        .with::<DTypeSession>()
        // Tapes serialize/decode only (no expression evaluation) so the
        // scalar-fn registry starts empty instead of linking all 22
        // builtins' dtype-monomorphized kernels (cast alone ~2.4 MB).
        .with_some(ScalarFnSession::empty())
        .with::<StatsSession>()
        .with::<AggregateFnSession>()
        .with::<MemorySession>();
    vortex_alp::initialize(&session);
    vortex_fastlanes::initialize(&session);
    vortex_fsst::initialize(&session);
    vortex_onpair::initialize(&session);
    vortex_runend::initialize(&session);
    vortex_sequence::initialize(&session);
    vortex_sparse::initialize(&session);
    vortex_zigzag::initialize(&session);
    session
}

/// The compressor, built from an explicit scheme list rather than
/// `BtrBlocksCompressor::default()`: `default()` walks `ALL_SCHEMES`, which
/// keeps the decimal, temporal, and binary schemes (and every encoding
/// they emit) reachable through LTO. A tape only ever carries utf8
/// strings, f64s, bools (canonical bit-packed; no scheme matches them), and
/// the integer indices dict/run-end encodings produce, so binary/decimal/
/// temporal schemes can never fire. Keeping the full int/float/string sets
/// preserves the adaptive encode the blob format assumes.
fn tape_compressor() -> vortex_btrblocks::BtrBlocksCompressor {
    BtrBlocksCompressorBuilder::empty()
        // Order matches ALL_SCHEMES: FoR before BitPacking, ZigZag before
        // BitPacking, tie-breaking and patch avoidance are order-sensitive.
        .with_new_scheme(&integer::FoRScheme)
        .with_new_scheme(&integer::ZigZagScheme)
        .with_new_scheme(&integer::BitPackingScheme)
        .with_new_scheme(&integer::SparseScheme)
        .with_new_scheme(&integer::IntDictScheme)
        .with_new_scheme(&integer::RunEndScheme)
        .with_new_scheme(&integer::SequenceScheme)
        .with_new_scheme(&integer::IntRLEScheme)
        .with_new_scheme(&float::ALPScheme)
        .with_new_scheme(&float::ALPRDScheme)
        .with_new_scheme(&float::FloatDictScheme)
        .with_new_scheme(&float::NullDominatedSparseScheme)
        .with_new_scheme(&float::FloatRLEScheme)
        .with_new_scheme(&string::StringDictScheme)
        .with_new_scheme(&string::FSSTScheme)
        .with_new_scheme(&string::OnPairScheme)
        .with_new_scheme(&string::NullDominatedSparseScheme)
        .build()
}

/// Write context: every serialized ID the session's plugins can emit, sorted
/// so the flatbuffer's encoding indices are deterministic.
fn write_ctx(session: &VortexSession) -> ArrayContext {
    let mut ids: Vec<_> = session
        .arrays()
        .registry()
        .read(|registry| registry.keys().copied().collect());
    ids.sort();
    ArrayContext::new(ids)
}

/// Column order of the v2 struct. Part of the format.
const FIELDS: [&str; 8] = [
    "held",
    "mouseX",
    "mouseY",
    "mouseDown",
    "dt",
    "events",
    "pads",
    "rest",
];

/// The fixed struct dtype a v2 blob decodes to.
fn tape_dtype() -> DType {
    DType::Struct(
        StructFields::new(
            FieldNames::from(FIELDS),
            vec![
                DType::Utf8(Nullability::NonNullable),
                DType::Primitive(PType::F64, Nullability::Nullable),
                DType::Primitive(PType::F64, Nullability::Nullable),
                DType::Bool(Nullability::Nullable),
                DType::Primitive(PType::F64, Nullability::Nullable),
                DType::Utf8(Nullability::NonNullable),
                DType::Utf8(Nullability::NonNullable),
                DType::Utf8(Nullability::NonNullable),
            ],
        ),
        Nullability::NonNullable,
    )
}

/// Compress + serialize an array into blob bytes (shared by both formats).
fn serialize_array(array: &ArrayRef) -> VortexResult<Vec<u8>> {
    let session = tape_session();
    let ctx = write_ctx(&session);
    let compressed = tape_compressor().compress(array, &mut session.create_execution_ctx())?;
    let mut blob = ByteBufferMut::empty();
    for buffer in compressed.serialize(&ctx, &session, &SerializeOptions::default())? {
        blob.extend_from_slice(buffer.as_ref());
    }
    Ok(blob.as_ref().to_vec())
}

/// Decode the serialized payload of a blob into an array of `dtype`.
fn deserialize(
    dtype: &DType,
    count: usize,
    blob: &[u8],
) -> VortexResult<(VortexSession, ArrayRef)> {
    let session = tape_session();
    let ctx = write_ctx(&session);
    let read_ctx = ReadContext::new(ctx.to_ids());
    let ser = SerializedArray::try_from(ByteBuffer::from(blob.to_vec()))?;
    let array = ser.decode(dtype, count, &read_ctx, &session)?;
    Ok((session, array))
}

/// One row of per-column values accumulated while shredding frames.
#[derive(Default)]
struct Columns {
    held: Vec<String>,
    mouse_x: Vec<Option<f64>>,
    mouse_y: Vec<Option<f64>>,
    mouse_down: Vec<Option<bool>>,
    dt: Vec<Option<f64>>,
    events: Vec<String>,
    pads: Vec<String>,
    rest: Vec<String>,
}

impl Columns {
    /// Store a frame whole, the `rest` escape that decode recognizes as
    /// "emit this string verbatim".
    fn push_raw(&mut self, frame: &str) {
        self.held.push(String::new());
        self.mouse_x.push(None);
        self.mouse_y.push(None);
        self.mouse_down.push(None);
        self.dt.push(None);
        self.events.push(String::new());
        self.pads.push(String::new());
        let mut rest = Map::new();
        rest.insert(RAW_KEY.to_string(), Value::String(frame.to_string()));
        self.rest.push(Value::Object(rest).to_string());
    }

    /// Shred one object frame into the columns.
    fn push_object(&mut self, frame: &str, map: Map<String, Value>) {
        let text = |key: &str| {
            map.get(key)
                .map(|v: &Value| v.to_string())
                .unwrap_or_default()
        };
        let held = text("held");
        let events = text("events");
        let pads = text("pads");

        let mut rest = Map::new();
        let mut scalar_f64 = |key: &str| {
            match map.get(key).map(Value::as_f64) {
                Some(Some(v)) => Some(v),
                // Present but not an f64 (null, string, …), park it in
                // `rest` so the value survives the trip.
                Some(None) => {
                    rest.insert(key.to_string(), map[key].clone());
                    None
                }
                None => None,
            }
        };
        let mouse_x = scalar_f64("mouseX");
        let mouse_y = scalar_f64("mouseY");
        // `dt` is a duration: a number is seconds, a `"<n><unit>"`
        // string (`"16.7ms"`, what `input_to_json` emits) normalizes
        // into the same f64 column; anything else parks in `rest`.
        let dt = match map.get("dt") {
            Some(v) => match literate_eval::game::dur_secs(v) {
                Some(d) => Some(d.0),
                None => {
                    rest.insert("dt".to_string(), v.clone());
                    None
                }
            },
            None => None,
        };
        let mouse_down = match map.get("mouseDown").map(Value::as_bool) {
            Some(Some(v)) => Some(v),
            Some(None) => {
                rest.insert("mouseDown".to_string(), map["mouseDown"].clone());
                None
            }
            None => None,
        };
        for (k, v) in &map {
            if !KNOWN_KEYS.contains(&k.as_str()) {
                rest.insert(k.clone(), v.clone());
            }
        }

        // A lone `$tape_raw` string in `rest` decodes as a verbatim frame,
        // a frame that would produce exactly that `rest` must go through the
        // escape itself so it doesn't round-trip as someone else's raw text.
        if rest.len() == 1 && matches!(rest.get(RAW_KEY), Some(Value::String(_))) {
            return self.push_raw(frame);
        }

        self.held.push(held);
        self.mouse_x.push(mouse_x);
        self.mouse_y.push(mouse_y);
        self.mouse_down.push(mouse_down);
        self.dt.push(dt);
        self.events.push(events);
        self.pads.push(pads);
        self.rest.push(Value::Object(rest).to_string());
    }
}

fn utf8_column(values: &[String]) -> ArrayRef {
    VarBinViewArray::from_iter_str(values.iter().map(String::as_str)).into_array()
}

fn validity_of(mask: &[bool]) -> Validity {
    if mask.iter().all(|&m| m) {
        Validity::AllValid
    } else if mask.iter().all(|&m| !m) {
        Validity::AllInvalid
    } else {
        Validity::from(mask.iter().copied().collect::<BitBuffer>())
    }
}

fn f64_column(values: &[Option<f64>]) -> ArrayRef {
    let mask: Vec<bool> = values.iter().map(Option::is_some).collect();
    let data: Vec<f64> = values.iter().map(|v| v.unwrap_or(0.0)).collect();
    PrimitiveArray::new(Buffer::from(data), validity_of(&mask)).into_array()
}

fn bool_column(values: &[Option<bool>]) -> ArrayRef {
    let mask: Vec<bool> = values.iter().map(Option::is_some).collect();
    let bits: BitBuffer = values.iter().map(|v| v.unwrap_or(false)).collect();
    BoolArray::new(bits, validity_of(&mask)).into_array()
}

/// Per-frame input JSON strings → tape blob bytes.
///
/// Encodes both formats and emits whichever serialized smaller: v2 (shredded
/// struct) for value-varying tapes, v1 (one utf8 column of JSON rows) for
/// row-repetitive tapes where whole-row run-end beats eight columns' worth
/// of serialized metadata.
pub fn encode(frames: &[String]) -> VortexResult<Vec<u8>> {
    if frames.len() > MAX_FRAMES {
        return Err(vortex_err!("tape of {} frames exceeds 2^28", frames.len()));
    }
    let v1 = encode_v1(frames)?;
    let v2 = encode_v2(frames)?;
    Ok(if v2.len() < v1.len() { v2 } else { v1 })
}

/// v1 blob: `[u32 LE count][utf8 column]`. The legacy format, kept both for
/// decoding old tapes and as the adaptive-encode fallback.
fn encode_v1(frames: &[String]) -> VortexResult<Vec<u8>> {
    let array = VarBinViewArray::from_iter_str(frames.iter().map(String::as_str)).into_array();
    let blob = serialize_array(&array)?;
    let mut out = Vec::with_capacity(4 + blob.len());
    out.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    out.extend_from_slice(&blob);
    Ok(out)
}

/// v2 blob: `[u32 LE tagged count][struct of shredded columns]`.
fn encode_v2(frames: &[String]) -> VortexResult<Vec<u8>> {
    let mut cols = Columns::default();
    for frame in frames {
        match serde_json::from_str::<Value>(frame) {
            Ok(Value::Object(map)) => cols.push_object(frame, map),
            // Not a JSON object, keep the frame verbatim under the escape.
            _ => cols.push_raw(frame),
        }
    }
    let array = StructArray::from_fields(&[
        ("held", utf8_column(&cols.held)),
        ("mouseX", f64_column(&cols.mouse_x)),
        ("mouseY", f64_column(&cols.mouse_y)),
        ("mouseDown", bool_column(&cols.mouse_down)),
        ("dt", f64_column(&cols.dt)),
        ("events", utf8_column(&cols.events)),
        ("pads", utf8_column(&cols.pads)),
        ("rest", utf8_column(&cols.rest)),
    ])?
    .into_array();
    let blob = serialize_array(&array)?;
    let header = frames.len() as u32 | V2_TAG;
    let mut out = Vec::with_capacity(4 + blob.len());
    out.extend_from_slice(&header.to_le_bytes());
    out.extend_from_slice(&blob);
    Ok(out)
}

/// Tape blob bytes → per-frame input JSON strings.
pub fn decode(bytes: &[u8]) -> VortexResult<Vec<String>> {
    let (header, blob) = bytes
        .split_at_checked(4)
        .ok_or_else(|| vortex_err!("tape blob too short"))?;
    let header = u32::from_le_bytes(header.try_into().expect("4 bytes"));
    if header & 0xF000_0000 == V2_TAG {
        decode_v2((header & COUNT_MASK) as usize, blob)
    } else {
        decode_v1(header as usize, blob)
    }
}

/// v1 blobs: one utf8 column of per-frame input JSON.
fn decode_v1(count: usize, blob: &[u8]) -> VortexResult<Vec<String>> {
    let (session, array) = deserialize(&DType::Utf8(Nullability::NonNullable), count, blob)?;
    let Canonical::VarBinView(vb) =
        array.execute::<Canonical>(&mut session.create_execution_ctx())?
    else {
        return Err(vortex_err!("tape decoded to non-utf8 canonical array"));
    };
    (0..vb.len())
        .map(|i| {
            String::from_utf8(vb.bytes_at(i).to_vec())
                .map_err(|e| vortex_err!("tape frame {i} is not utf8: {e}"))
        })
        .collect()
}

/// One utf8 column out of the decoded struct: `""` means the key was absent.
fn utf8_values(
    field: &ArrayRef,
    count: usize,
    ctx: &mut ExecutionCtx,
) -> VortexResult<Vec<String>> {
    let Canonical::VarBinView(vb) = field.clone().execute::<Canonical>(ctx)? else {
        return Err(vortex_err!("tape utf8 column decoded to another canonical"));
    };
    if vb.len() != count {
        return Err(vortex_err!("tape utf8 column len {} != {count}", vb.len()));
    }
    let mask = field.validity()?.execute_mask(count, ctx)?;
    (0..count)
        .map(|i| {
            if !mask.value(i) {
                return Ok(String::new());
            }
            String::from_utf8(vb.bytes_at(i).to_vec())
                .map_err(|e| vortex_err!("tape utf8 value {i} is not utf8: {e}"))
        })
        .collect()
}

fn f64_values(
    field: &ArrayRef,
    count: usize,
    ctx: &mut ExecutionCtx,
) -> VortexResult<Vec<Option<f64>>> {
    let Canonical::Primitive(p) = field.clone().execute::<Canonical>(ctx)? else {
        return Err(vortex_err!("tape f64 column decoded to another canonical"));
    };
    if p.ptype() != PType::F64 || p.len() != count {
        return Err(vortex_err!("tape f64 column has wrong shape"));
    }
    let values = p.as_slice::<f64>();
    let mask = field.validity()?.execute_mask(count, ctx)?;
    Ok((0..count)
        .map(|i| mask.value(i).then_some(values[i]))
        .collect())
}

fn bool_values(
    field: &ArrayRef,
    count: usize,
    ctx: &mut ExecutionCtx,
) -> VortexResult<Vec<Option<bool>>> {
    let Canonical::Bool(b) = field.clone().execute::<Canonical>(ctx)? else {
        return Err(vortex_err!("tape bool column decoded to another canonical"));
    };
    if b.len() != count {
        return Err(vortex_err!("tape bool column len {} != {count}", b.len()));
    }
    let bits = b.to_bit_buffer();
    let mask = field.validity()?.execute_mask(count, ctx)?;
    Ok((0..count)
        .map(|i| mask.value(i).then(|| bits.value(i)))
        .collect())
}

/// The verbatim-frame escape: a row whose `rest` is exactly
/// `{"$tape_raw": "<string>"}` decodes to that string.
fn raw_frame(rest: &str) -> VortexResult<Option<String>> {
    let rest: Value =
        serde_json::from_str(rest).map_err(|e| vortex_err!("tape rest column is not JSON: {e}"))?;
    let Value::Object(obj) = &rest else {
        return Ok(None);
    };
    if obj.len() == 1 {
        if let Some(Value::String(raw)) = obj.get(RAW_KEY) {
            return Ok(Some(raw.clone()));
        }
    }
    Ok(None)
}

/// v2 blobs: the shredded struct. Typed columns re-assembled into per-frame
/// input JSON.
fn decode_v2(count: usize, blob: &[u8]) -> VortexResult<Vec<String>> {
    let (session, array) = deserialize(&tape_dtype(), count, blob)?;
    let mut ctx = session.create_execution_ctx();
    let Canonical::Struct(s) = array.execute::<Canonical>(&mut ctx)? else {
        return Err(vortex_err!("tape decoded to non-struct canonical array"));
    };
    let held = utf8_values(s.unmasked_field_by_name("held")?, count, &mut ctx)?;
    let mouse_x = f64_values(s.unmasked_field_by_name("mouseX")?, count, &mut ctx)?;
    let mouse_y = f64_values(s.unmasked_field_by_name("mouseY")?, count, &mut ctx)?;
    let mouse_down = bool_values(s.unmasked_field_by_name("mouseDown")?, count, &mut ctx)?;
    let dt = f64_values(s.unmasked_field_by_name("dt")?, count, &mut ctx)?;
    let events = utf8_values(s.unmasked_field_by_name("events")?, count, &mut ctx)?;
    let pads = utf8_values(s.unmasked_field_by_name("pads")?, count, &mut ctx)?;
    let rest = utf8_values(s.unmasked_field_by_name("rest")?, count, &mut ctx)?;

    let insert_json = |obj: &mut Map<String, Value>, key: &str, text: &str| -> VortexResult<()> {
        if text.is_empty() {
            return Ok(());
        }
        let v: Value = serde_json::from_str(text)
            .map_err(|e| vortex_err!("tape {key} column is not JSON: {e}"))?;
        obj.insert(key.to_string(), v);
        Ok(())
    };

    let mut frames = Vec::with_capacity(count);
    for i in 0..count {
        // The escape wins wholesale: the whole row is the verbatim string.
        if let Some(raw) = raw_frame(&rest[i])? {
            frames.push(raw);
            continue;
        }
        let mut obj = Map::new();
        insert_json(&mut obj, "held", &held[i])?;
        if let Some(v) = mouse_x[i] {
            obj.insert("mouseX".to_string(), v.into());
        }
        if let Some(v) = mouse_y[i] {
            obj.insert("mouseY".to_string(), v.into());
        }
        if let Some(v) = mouse_down[i] {
            obj.insert("mouseDown".to_string(), v.into());
        }
        if let Some(v) = dt[i] {
            obj.insert("dt".to_string(), v.into());
        }
        insert_json(&mut obj, "events", &events[i])?;
        insert_json(&mut obj, "pads", &pads[i])?;
        // `rest` carries leftover keys (and any canonical key whose value
        // didn't fit its column type, that column is null there, so the
        // merge can't clobber a shredded value).
        if let Value::Object(extra) = serde_json::from_str::<Value>(&rest[i])
            .map_err(|e| vortex_err!("tape rest column is not JSON: {e}"))?
        {
            obj.extend(extra);
        }
        frames.push(Value::Object(obj).to_string());
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JS-semantics equality: a tape is replayed through `JSON.parse`, where
    /// every number is an f64, so `480` and `480.0` are the same value even
    /// though `serde_json::Number` keeps them distinct.
    fn json_eq(a: &str, b: &str) -> bool {
        fn norm(v: &Value) -> Value {
            match v {
                Value::Number(n) => n.as_f64().map_or_else(|| v.clone(), Value::from),
                Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
                Value::Object(m) => {
                    Value::Object(m.iter().map(|(k, v)| (k.clone(), norm(v))).collect())
                }
                v => v.clone(),
            }
        }
        let (Ok(a), Ok(b)) = (
            serde_json::from_str::<Value>(a),
            serde_json::from_str::<Value>(b),
        ) else {
            return a == b;
        };
        norm(&a) == norm(&b)
    }

    /// The blob header's format tag: 0 = v1 (utf8 column), 1 = v2 (struct).
    fn blob_tag(blob: &[u8]) -> u32 {
        u32::from_le_bytes(blob[..4].try_into().unwrap()) >> 28
    }

    /// Every encode path decodes to semantically-equal frame JSON (v1 keeps
    /// strings verbatim; v2 re-assembles them, so compare as JSON values).
    fn assert_round_trip(frames: &[String]) -> VortexResult<()> {
        for blob in [encode(frames)?, encode_v1(frames)?, encode_v2(frames)?] {
            let back = decode(&blob)?;
            assert_eq!(back.len(), frames.len());
            for (i, (got, want)) in back.iter().zip(frames).enumerate() {
                assert!(json_eq(got, want), "frame {i}: {got} != {want}");
            }
        }
        Ok(())
    }

    /// The shape the web recorder emits (App.svelte `ljsGameUpdate` /
    /// `seedTape`): idle frames with an occasional input burst.
    fn realistic_idle_tape(n: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                let held = match (i / 20) % 4 {
                    1 => "[\"w\"]",
                    2 => "[\"arrowup\",\"w\"]",
                    3 => "[\"s\"]",
                    _ => "[]",
                };
                if i % 37 == 0 {
                    format!(
                        r#"{{"held":{held},"mouseX":512.25,"mouseY":128.5,"mouseDown":true,"dt":0.016666666666666666,"events":[{{"kind":"mouse_move","x":512.25,"y":128.5}},{{"kind":"key_down","key":"w"}}],"pads":[]}}"#
                    )
                } else {
                    format!(
                        r#"{{"held":{held},"mouseX":-10000,"mouseY":-10000,"mouseDown":false,"dt":0.016666666666666666,"events":[],"pads":[]}}"#
                    )
                }
            })
            .collect()
    }

    /// A worst-case tape: mouse moving every frame, an event on every row,
    /// every frame's JSON is unique.
    fn busy_tape(n: usize) -> Vec<String> {
        (0..n)
            .map(|i| {
                format!(
                    r#"{{"held":[],"mouseX":{},"mouseY":{},"mouseDown":{},"dt":0.016666666666666666,"events":[{{"kind":"mouse_move","x":{},"y":{}}}],"pads":[]}}"#,
                    i as f64 * 1.5 + 0.25,
                    (i * 7 % 720) as f64 + 0.5,
                    i % 2 == 0,
                    i as f64 * 1.5 + 0.25,
                    (i * 7 % 720) as f64 + 0.5,
                )
            })
            .collect()
    }

    #[test]
    fn round_trip() -> VortexResult<()> {
        let idle = r#"{"held":[],"mouseX":480.0,"mouseY":360.0,"mouseDown":false,"dt":0.016666,"events":[]}"#;
        let busy = r#"{"held":["arrowup"],"mouseX":512.25,"mouseY":128.5,"mouseDown":true,"dt":0.016666,"events":[{"kind":"mouse_move","x":512.25,"y":128.5},{"kind":"key_down","key":"arrowup"}]}"#;
        let frames: Vec<String> = (0..600)
            .map(|i| if i % 37 == 0 { busy } else { idle }.to_string())
            .collect();
        let blob = encode(&frames)?;
        assert!(blob.len() < frames.iter().map(String::len).sum::<usize>() / 4);
        assert_round_trip(&frames)
    }

    #[test]
    fn round_trip_empty() -> VortexResult<()> {
        let frames: Vec<String> = vec![];
        assert_eq!(decode(&encode(&frames)?)?, frames);
        Ok(())
    }

    /// v1 blobs (plain u32 count + utf8 column) still decode, user pages
    /// persist tape cards, so old payloads must keep playing.
    #[test]
    fn decodes_v1_blobs() -> VortexResult<()> {
        let idle = r#"{"held":[],"mouseX":-1e4,"mouseY":-1e4,"mouseDown":false,"dt":0.016666666666666666,"events":[],"pads":[]}"#;
        let busy = r#"{"held":["arrowup"],"mouseX":512.25,"mouseY":128.5,"mouseDown":true,"dt":0.016666,"events":[{"kind":"key_down","key":"arrowup"}],"pads":[]}"#;
        let frames: Vec<String> = (0..600)
            .map(|i| if i % 37 == 0 { busy } else { idle }.to_string())
            .collect();
        // v1 stored strings verbatim, decode is byte-exact there.
        assert_eq!(decode(&encode_v1(&frames)?)?, frames);
        Ok(())
    }

    /// Frames with missing keys, extra keys, mistyped values, and non-object
    /// rows all round-trip.
    #[test]
    fn graceful_shapes() -> VortexResult<()> {
        let frames: Vec<String> = vec![
            r#"{"held":[],"mouseX":1.5,"mouseY":2.5,"mouseDown":true,"dt":0.01,"events":[],"pads":[]}"#.to_string(),
            // missing most keys
            r#"{"dt":0.0166}"#.to_string(),
            // extra keys survive via `rest`
            r#"{"held":[],"mouseX":0.0,"mouseY":0.0,"mouseDown":false,"dt":0.0166,"events":[],"pads":[],"custom":{"a":1},"note":"hi"}"#.to_string(),
            // mistyped canonical fields route through `rest`
            r#"{"held":[],"mouseX":"oops","mouseY":null,"mouseDown":"maybe","dt":0.0166,"events":[],"pads":[]}"#.to_string(),
            // held/events/pads carrying odd values stay verbatim
            r#"{"held":{"weird":true},"events":"bang","pads":42,"dt":0.0166}"#.to_string(),
            // not objects at all, raw escape, emitted verbatim
            "not json".to_string(),
            "42".to_string(),
            "[1,2,3]".to_string(),
            // an object whose rest would look like the escape key
            r#"{"$tape_raw":"imposter"}"#.to_string(),
        ];
        assert_round_trip(&frames)
    }

    /// A `dt` written with its unit (`"16.7ms"`, the form
    /// `input_to_json` emits) parses into the f64 column and decodes as
    /// plain seconds — v2 normalizes durations rather than preserving
    /// the spelling. (v1 stores strings verbatim, still valid input.)
    #[test]
    fn dt_unit_strings_normalize() -> VortexResult<()> {
        let frames = vec![
            r#"{"held":[],"dt":"16.7ms","events":[]}"#.to_string(),
            r#"{"held":["d"],"dt":0.0166,"events":[]}"#.to_string(),
            r#"{"held":[],"dt":"soon","events":[]}"#.to_string(),
        ];
        let back = decode(&encode_v2(&frames)?)?;
        assert!(json_eq(&back[0], r#"{"held":[],"dt":0.0167,"events":[]}"#));
        assert!(json_eq(&back[1], r#"{"held":["d"],"dt":0.0166,"events":[]}"#));
        // An unparseable dt rides `rest` and comes back verbatim.
        assert!(json_eq(&back[2], &frames[2]));
        Ok(())
    }

    /// Row-repetitive tapes: v1's whole-row run-end wins, the adaptive
    /// encoder must pick it and never regress below it.
    #[test]
    fn idle_heavy_picks_v1() -> VortexResult<()> {
        let frames = realistic_idle_tape(600);
        let v1 = encode_v1(&frames)?;
        let v2 = encode_v2(&frames)?;
        let out = encode(&frames)?;
        eprintln!(
            "idle tape: v1 {} bytes, v2 {} bytes, emitted {} bytes",
            v1.len(),
            v2.len(),
            out.len()
        );
        assert_eq!(blob_tag(&out), 0, "idle-heavy tape should pick v1");
        assert!(out.len() <= v1.len().min(v2.len()));
        assert_round_trip(&frames)
    }

    /// Busy tapes (unique mouse + an event every frame) are where the JSON
    /// ceremony costs real bytes, the typed columns win.
    #[test]
    fn busy_picks_v2_and_shrinks() -> VortexResult<()> {
        let frames = busy_tape(600);
        let v1 = encode_v1(&frames)?;
        let v2 = encode_v2(&frames)?;
        let out = encode(&frames)?;
        eprintln!(
            "busy tape: v1 {} bytes, v2 {} bytes, emitted {} bytes",
            v1.len(),
            v2.len(),
            out.len()
        );
        assert_eq!(blob_tag(&out), 1, "busy tape should pick v2");
        assert!(
            v2.len() * 4 < v1.len() * 3,
            "v2 ({}B) should be at least 25% smaller than v1 ({}B)",
            v2.len(),
            v1.len()
        );
        assert_round_trip(&frames)
    }
}
