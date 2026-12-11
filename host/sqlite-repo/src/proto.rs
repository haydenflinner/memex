//! Pure-Rust zero-dependency protobuf wire decoder.
//!
//! Decodes raw protobuf wire payloads (such as Antigravity `gen_metadata` and
//! `steps.metadata` binary blobs) into typed fields and inspectable JSON
//! without requiring `.proto` schemas or generated code.

use data_encoding::BASE64;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// Default maximum nesting depth when recursively expanding length-delimited submessages.
pub const DEFAULT_MAX_DEPTH: usize = 16;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProtoError {
    #[error("unexpected end of protobuf buffer")]
    UnexpectedEof,
    #[error("varint exceeds 10 bytes (64 bits)")]
    VarintOverflow,
    #[error("invalid field number 0")]
    ZeroFieldNumber,
    #[error("unsupported or deprecated protobuf wire type {0}")]
    UnsupportedWireType(u8),
    #[error("length-delimited field exceeds remaining bytes")]
    LengthOutOfBounds,
    #[error("protobuf nesting depth exceeded")]
    MaxDepthExceeded,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireType {
    Varint,
    Fixed64,
    LengthDelimited,
    Fixed32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProtoValue {
    Varint(u64),
    Fixed64(u64),
    Bytes(Vec<u8>),
    Fixed32(u32),
}

impl ProtoValue {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            ProtoValue::Varint(v) | ProtoValue::Fixed64(v) => Some(*v),
            ProtoValue::Fixed32(v) => Some(u64::from(*v)),
            ProtoValue::Bytes(_) => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        self.as_u64().map(|v| v as i64)
    }

    /// Decode a protobuf zigzag-encoded `sint64` varint.
    pub fn as_sint64(&self) -> Option<i64> {
        match self {
            ProtoValue::Varint(v) => Some(((v >> 1) as i64) ^ -((v & 1) as i64)),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            ProtoValue::Fixed64(bits) => Some(f64::from_bits(*bits)),
            _ => None,
        }
    }

    pub fn as_f32(&self) -> Option<f32> {
        match self {
            ProtoValue::Fixed32(bits) => Some(f32::from_bits(*bits)),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            ProtoValue::Bytes(b) => Some(b.as_slice()),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        std::str::from_utf8(self.as_bytes()?).ok()
    }

    /// Attempt to parse a length-delimited field as a nested protobuf message.
    pub fn decode_submessage(&self) -> Result<Vec<ProtoField>, ProtoError> {
        let bytes = self.as_bytes().ok_or(ProtoError::UnsupportedWireType(255))?;
        decode_wire(bytes)
    }

    /// Decode a length-delimited field as packed repeated varints.
    pub fn decode_packed_varints(&self) -> Result<Vec<u64>, ProtoError> {
        let bytes = self.as_bytes().ok_or(ProtoError::UnsupportedWireType(255))?;
        let mut idx = 0;
        let mut out = Vec::new();
        while idx < bytes.len() {
            out.push(read_varint(bytes, &mut idx)?);
        }
        Ok(out)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtoField {
    pub field_number: u32,
    pub wire_type: WireType,
    pub value: ProtoValue,
}

fn read_varint(buf: &[u8], idx: &mut usize) -> Result<u64, ProtoError> {
    let mut val = 0u64;
    let mut shift = 0u32;
    for _ in 0..10 {
        if *idx >= buf.len() {
            return Err(ProtoError::UnexpectedEof);
        }
        let b = buf[*idx];
        *idx += 1;
        val |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Ok(val);
        }
        shift += 7;
    }
    Err(ProtoError::VarintOverflow)
}

/// Decode one protobuf message from raw wire bytes into ordered fields.
pub fn decode_wire(bytes: &[u8]) -> Result<Vec<ProtoField>, ProtoError> {
    let mut idx = 0;
    let mut fields = Vec::new();
    while idx < bytes.len() {
        let tag = read_varint(bytes, &mut idx)?;
        let field_number = u32::try_from(tag >> 3).map_err(|_| ProtoError::VarintOverflow)?;
        if field_number == 0 {
            return Err(ProtoError::ZeroFieldNumber);
        }
        let wire_tag = (tag & 0x07) as u8;
        let (wire_type, value) = match wire_tag {
            0 => (WireType::Varint, ProtoValue::Varint(read_varint(bytes, &mut idx)?)),
            1 => {
                if idx + 8 > bytes.len() {
                    return Err(ProtoError::UnexpectedEof);
                }
                let raw: [u8; 8] = bytes[idx..idx + 8].try_into().unwrap();
                idx += 8;
                (WireType::Fixed64, ProtoValue::Fixed64(u64::from_le_bytes(raw)))
            }
            2 => {
                let len = usize::try_from(read_varint(bytes, &mut idx)?)
                    .map_err(|_| ProtoError::LengthOutOfBounds)?;
                if len > bytes.len().saturating_sub(idx) {
                    return Err(ProtoError::LengthOutOfBounds);
                }
                let slice = bytes[idx..idx + len].to_vec();
                idx += len;
                (WireType::LengthDelimited, ProtoValue::Bytes(slice))
            }
            5 => {
                if idx + 4 > bytes.len() {
                    return Err(ProtoError::UnexpectedEof);
                }
                let raw: [u8; 4] = bytes[idx..idx + 4].try_into().unwrap();
                idx += 4;
                (WireType::Fixed32, ProtoValue::Fixed32(u32::from_le_bytes(raw)))
            }
            other => return Err(ProtoError::UnsupportedWireType(other)),
        };
        fields.push(ProtoField {
            field_number,
            wire_type,
            value,
        });
    }
    Ok(fields)
}

fn looks_like_printable_utf8(bytes: &[u8]) -> Option<&str> {
    let s = std::str::from_utf8(bytes).ok()?;
    if s.chars()
        .all(|c| !c.is_control() || matches!(c, '\n' | '\r' | '\t'))
    {
        Some(s)
    } else {
        None
    }
}

/// Recursively decode raw protobuf wire bytes into a structured JSON object
/// keyed by field number (`"1"`, `"2"`, ...), collapsing repeated fields into
/// JSON arrays and heuristically expanding printable UTF-8 strings and nested
/// submessages up to `max_depth`.
pub fn decode_wire_json(bytes: &[u8], max_depth: usize) -> Result<Value, ProtoError> {
    if max_depth == 0 {
        return Err(ProtoError::MaxDepthExceeded);
    }
    let fields = decode_wire(bytes)?;
    let mut map = Map::new();
    for field in fields {
        let key = field.field_number.to_string();
        let val = match field.value {
            ProtoValue::Varint(v) => Value::from(v),
            ProtoValue::Fixed64(v) => Value::from(v),
            ProtoValue::Fixed32(v) => Value::from(v),
            ProtoValue::Bytes(ref raw) => {
                if raw.is_empty() {
                    Value::String(String::new())
                } else if let Some(s) = looks_like_printable_utf8(raw) {
                    Value::String(s.to_string())
                } else if max_depth > 1 {
                    match decode_wire_json(raw, max_depth - 1) {
                        Ok(sub) if sub.as_object().is_some_and(|m| !m.is_empty()) => sub,
                        _ => serde_json::json!({"$blob_b64": BASE64.encode(raw)}),
                    }
                } else {
                    serde_json::json!({"$blob_b64": BASE64.encode(raw)})
                }
            }
        };
        match map.get_mut(&key) {
            None => {
                map.insert(key, val);
            }
            Some(Value::Array(arr)) => arr.push(val),
            Some(existing) => {
                let prev = std::mem::replace(existing, Value::Null);
                *existing = Value::Array(vec![prev, val]);
            }
        }
    }
    Ok(Value::Object(map))
}
