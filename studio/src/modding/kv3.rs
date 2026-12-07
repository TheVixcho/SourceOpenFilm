//! Binary KeyValues3, version 5 (every KV3 block of current Deadlock files:
//! model `DATA`/`MDAT`/`PHYS`/`CTRL`, material `DATA`, `RED2`...).
//!
//! The reader keeps everything the writer needs to reproduce a document
//! exactly: each node's binary type (including the constant and typed-array
//! encodings the compiler chose), its flag and specifier bytes (`resource:`,
//! `soundevent:`...), and the original string table order. So
//! `write(read(x))` gives back the same decompressed buffers; only the LZ4
//! output may differ from Valve's encoder.
//!
//! Layout from ValveResourceFormat's `BinaryKV3` (MIT) and the vendored
//! Deadlock Bridge reader (`scripts/extract/vendor/deadlock_bridge/core/kv3.py`,
//! GPL-3.0-or-later).

use std::collections::HashMap;

pub const MAGIC_V5: u32 = 0x4B56_3305;
const TRAILER: u32 = 0xFFEE_DD00;
const HEADER_LEN: usize = 120;

pub const COMPRESSION_NONE: i32 = 0;
pub const COMPRESSION_LZ4: i32 = 1;
pub const COMPRESSION_ZSTD: i32 = 2;

/// Binary node types.
pub mod kind {
    pub const NULL: u8 = 1;
    pub const BOOL: u8 = 2;
    pub const INT64: u8 = 3;
    pub const UINT64: u8 = 4;
    pub const DOUBLE: u8 = 5;
    pub const STRING: u8 = 6;
    pub const BLOB: u8 = 7;
    pub const ARRAY: u8 = 8;
    pub const OBJECT: u8 = 9;
    pub const TYPED_ARRAY: u8 = 10;
    pub const INT32: u8 = 11;
    pub const UINT32: u8 = 12;
    pub const TRUE: u8 = 13;
    pub const FALSE: u8 = 14;
    pub const INT64_ZERO: u8 = 15;
    pub const INT64_ONE: u8 = 16;
    pub const DOUBLE_ZERO: u8 = 17;
    pub const DOUBLE_ONE: u8 = 18;
    pub const FLOAT: u8 = 19;
    pub const INT16: u8 = 20;
    pub const UINT16: u8 = 21;
    pub const INT8: u8 = 22;
    pub const UINT8: u8 = 23;
    /// Typed array with a one-byte length.
    pub const TYPED_ARRAY_SHORT: u8 = 24;
    /// Typed array with a one-byte length whose elements live in the first buffer.
    pub const TYPED_ARRAY_AUX: u8 = 25;
    pub const INT32_ZERO: u8 = 26;
    pub const INT32_ONE: u8 = 27;
}

/// Flag byte values (shown as `resource:"..."` and so on in text KV3).
pub mod flag {
    pub const RESOURCE: u8 = 1;
    pub const RESOURCE_NAME: u8 = 2;
    pub const PANORAMA: u8 = 3;
    pub const SOUND_EVENT: u8 = 4;
    pub const SUBCLASS: u8 = 5;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Tag {
    pub kind: u8,
    pub flag: Option<u8>,
    pub spec: Option<u8>,
}

impl Tag {
    pub const fn plain(kind: u8) -> Self {
        Self { kind, flag: None, spec: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Val {
    /// Null and the constant kinds: the value is implied by the tag.
    Implied,
    Bool(bool),
    I8(i8),
    U8(u8),
    I16(i16),
    U16(u16),
    I32(i32),
    U32(u32),
    F32(f32),
    I64(i64),
    U64(u64),
    F64(f64),
    Str(String),
    /// String index -1.
    NoStr,
    Blob(Vec<u8>),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),
    /// Typed array: every item carries `elem` as its tag.
    Typed { elem: Tag, items: Vec<Node> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub tag: Tag,
    pub val: Val,
}

impl Node {
    pub fn string(s: impl Into<String>) -> Self {
        Self { tag: Tag::plain(kind::STRING), val: Val::Str(s.into()) }
    }
    pub fn resource(path: impl Into<String>) -> Self {
        Self {
            tag: Tag { kind: kind::STRING, flag: Some(flag::RESOURCE), spec: None },
            val: Val::Str(path.into()),
        }
    }
    pub fn bool(v: bool) -> Self {
        Self { tag: Tag::plain(if v { kind::TRUE } else { kind::FALSE }), val: Val::Implied }
    }
    pub fn i32(v: i32) -> Self {
        Self { tag: Tag::plain(kind::INT32), val: Val::I32(v) }
    }
    pub fn u32(v: u32) -> Self {
        Self { tag: Tag::plain(kind::UINT32), val: Val::U32(v) }
    }
    pub fn i64(v: i64) -> Self {
        Self { tag: Tag::plain(kind::INT64), val: Val::I64(v) }
    }
    pub fn f32(v: f32) -> Self {
        Self { tag: Tag::plain(kind::FLOAT), val: Val::F32(v) }
    }
    pub fn f64(v: f64) -> Self {
        Self { tag: Tag::plain(kind::DOUBLE), val: Val::F64(v) }
    }
    pub fn blob(v: Vec<u8>) -> Self {
        Self { tag: Tag::plain(kind::BLOB), val: Val::Blob(v) }
    }
    pub fn object(members: Vec<(String, Node)>) -> Self {
        Self { tag: Tag::plain(kind::OBJECT), val: Val::Object(members) }
    }
    pub fn array(items: Vec<Node>) -> Self {
        Self { tag: Tag::plain(kind::ARRAY), val: Val::Array(items) }
    }
    /// Array of floats in the compact typed form the compiler uses for vectors.
    pub fn f32_array(items: &[f32]) -> Self {
        let elem = Tag::plain(kind::FLOAT);
        let items = items.iter().map(|&v| Node::f32(v)).collect();
        let k = if items_len_fits_short(&items) { kind::TYPED_ARRAY_SHORT } else { kind::TYPED_ARRAY };
        Self { tag: Tag::plain(k), val: Val::Typed { elem, items } }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        match &self.val {
            Val::Object(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Node> {
        match &mut self.val {
            Val::Object(m) => m.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// Replaces a member's value, or appends the member.
    pub fn set(&mut self, key: &str, value: Node) {
        if let Val::Object(m) = &mut self.val {
            match m.iter_mut().find(|(k, _)| k == key) {
                Some((_, v)) => *v = value,
                None => m.push((key.to_string(), value)),
            }
        }
    }

    /// Items of an array or typed array.
    pub fn items(&self) -> Option<&[Node]> {
        match &self.val {
            Val::Array(v) | Val::Typed { items: v, .. } => Some(v),
            _ => None,
        }
    }

    pub fn items_mut(&mut self) -> Option<&mut Vec<Node>> {
        match &mut self.val {
            Val::Array(v) | Val::Typed { items: v, .. } => Some(v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match &self.val {
            Val::Str(s) => Some(s),
            Val::NoStr => Some(""),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        Some(match (&self.val, self.tag.kind) {
            (Val::F32(v), _) => *v as f64,
            (Val::F64(v), _) => *v,
            (Val::Implied, kind::DOUBLE_ZERO) => 0.0,
            (Val::Implied, kind::DOUBLE_ONE) => 1.0,
            _ => return self.as_i64().map(|v| v as f64),
        })
    }

    pub fn as_i64(&self) -> Option<i64> {
        Some(match (&self.val, self.tag.kind) {
            (Val::Bool(b), _) => *b as i64,
            (Val::I8(v), _) => *v as i64,
            (Val::U8(v), _) => *v as i64,
            (Val::I16(v), _) => *v as i64,
            (Val::U16(v), _) => *v as i64,
            (Val::I32(v), _) => *v as i64,
            (Val::U32(v), _) => *v as i64,
            (Val::I64(v), _) => *v,
            (Val::U64(v), _) => *v as i64,
            (Val::Implied, kind::INT64_ZERO | kind::INT32_ZERO | kind::FALSE) => 0,
            (Val::Implied, kind::INT64_ONE | kind::INT32_ONE | kind::TRUE) => 1,
            _ => return None,
        })
    }

    pub fn as_bool(&self) -> Option<bool> {
        self.as_i64().map(|v| v != 0)
    }

    pub fn as_blob(&self) -> Option<&[u8]> {
        match &self.val {
            Val::Blob(b) => Some(b),
            _ => None,
        }
    }
}

fn items_len_fits_short(items: &Vec<Node>) -> bool {
    items.len() < 256
}

/// A KV3 document with the header values needed to write it back.
#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub format: [u8; 16],
    pub compression: i32,
    /// Uncompressed size of each LZ4 blob frame (header field, usually 16384).
    pub frame_size: u16,
    /// Original string table; the writer reuses it and appends new strings.
    pub strings: Vec<String>,
    pub root: Node,
}

// ------------------------------------------------------------------ reading

struct Lane<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Lane<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let s = self.data.get(self.pos..self.pos + n).ok_or("KV3 data is truncated")?;
        self.pos += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn cstring(&mut self) -> Result<String, String> {
        let rest = &self.data[self.pos..];
        let end = rest.iter().position(|&b| b == 0).ok_or("KV3 string is unterminated")?;
        let s = String::from_utf8_lossy(&rest[..end]).into_owned();
        self.pos += end + 1;
        Ok(s)
    }
}

/// The four width lanes of one buffer.
struct Lanes<'a> {
    b1: Lane<'a>,
    b2: Lane<'a>,
    b4: Lane<'a>,
    b8: Lane<'a>,
}

fn align(v: usize, a: usize) -> usize {
    v.div_ceil(a) * a
}

/// Splits `buf` from `offset` into lanes; returns the lanes and the end offset.
fn split_lanes(buf: &[u8], mut offset: usize, c: [usize; 4]) -> Result<(Lanes<'_>, usize), String> {
    let take = |width: usize, count: usize, offset: &mut usize| -> Result<&[u8], String> {
        if count == 0 {
            return Ok(&[]);
        }
        let start = align(*offset, width);
        let end = start + count * width;
        let s = buf.get(start..end).ok_or("KV3 lane out of range")?;
        *offset = end;
        Ok(s)
    };
    let b1 = take(1, c[0], &mut offset)?;
    let b2 = take(2, c[1], &mut offset)?;
    let b4 = take(4, c[2], &mut offset)?;
    let b8 = take(8, c[3], &mut offset)?;
    Ok((Lanes { b1: Lane::new(b1), b2: Lane::new(b2), b4: Lane::new(b4), b8: Lane::new(b8) }, offset))
}

fn lz4_decode(src: &[u8], size: usize) -> Result<Vec<u8>, String> {
    let mut out = vec![0u8; size];
    let n = lz4_flex::block::decompress_into(src, &mut out).map_err(|e| format!("KV3 LZ4: {e}"))?;
    if n != size {
        return Err(format!("KV3 LZ4 buffer decoded to {n} bytes, expected {size}"));
    }
    Ok(out)
}

/// Raw header fields as little-endian u32 words (index = byte offset / 4).
pub fn header_words(data: &[u8]) -> Result<[u32; 30], String> {
    if data.len() < HEADER_LEN {
        return Err("KV3 header truncated".into());
    }
    let mut w = [0u32; 30];
    for (i, v) in w.iter_mut().enumerate() {
        *v = u32::from_le_bytes(data[i * 4..i * 4 + 4].try_into().unwrap());
    }
    Ok(w)
}

pub fn is_kv3(data: &[u8]) -> bool {
    data.len() >= 4 && u32::from_le_bytes(data[0..4].try_into().unwrap()) & 0xFFFF_FF00 == 0x4B56_3300
}

/// Decompressed parts of a document, before parsing: also what the tests
/// compare to check that the writer reproduces the compiler's layout.
#[derive(Debug, PartialEq)]
pub struct RawParts {
    pub header: [u32; 30],
    pub buffer1: Vec<u8>,
    pub buffer2: Vec<u8>,
    pub blobs: Vec<u8>,
}

pub fn raw_parts(data: &[u8]) -> Result<RawParts, String> {
    let w = header_words(data)?;
    if w[0] != MAGIC_V5 {
        return Err(format!("unsupported KV3 magic 0x{:08X} (only version 5)", w[0]));
    }
    let compression = w[5] as i32;
    let dictionary = w[6] & 0xFFFF;
    if dictionary != 0 {
        return Err("KV3 compression dictionaries are not supported".into());
    }
    let (count_blobs, size_blobs) = (w[14] as usize, w[15] as usize);
    let (size1, comp1, size2, comp2) = (w[18] as usize, w[19] as usize, w[20] as usize, w[21] as usize);
    let mut pos = HEADER_LEN;
    let part = |size: usize, comp: usize, pos: &mut usize| -> Result<Vec<u8>, String> {
        let stored = if compression == COMPRESSION_NONE { size } else { comp };
        let src = data.get(*pos..*pos + stored).ok_or("KV3 buffer out of range")?;
        *pos += stored;
        match compression {
            COMPRESSION_NONE => Ok(src.to_vec()),
            COMPRESSION_LZ4 => lz4_decode(src, size),
            COMPRESSION_ZSTD => Err("KV3 Zstd blocks are not supported (copy them unchanged)".into()),
            c => Err(format!("unknown KV3 compression {c}")),
        }
    };
    let buffer1 = part(size1, comp1, &mut pos)?;
    let buffer2 = part(size2, comp2, &mut pos)?;
    let mut blobs = Vec::new();
    if count_blobs > 0 {
        match compression {
            COMPRESSION_NONE => {
                blobs = data.get(pos..pos + size_blobs).ok_or("KV3 blobs out of range")?.to_vec();
            }
            _ => {
                // Blob lengths and LZ4 frame sizes sit at the end of buffer 2.
                let objects = w[27] as usize;
                let counts = [w[22], w[23], w[24], w[25]].map(|v| v as usize);
                let (_, end) = split_lanes(&buffer2, objects * 4, counts)?;
                let mut tail = Lane::new(&buffer2[end + w[10] as usize..]);
                let lengths: Vec<usize> =
                    (0..count_blobs).map(|_| tail.u32().map(|v| v as usize)).collect::<Result<_, _>>()?;
                if tail.u32()? != TRAILER {
                    return Err("KV3 blob table trailer mismatch".into());
                }
                blobs = vec![0u8; size_blobs];
                let mut off = 0;
                for len in lengths {
                    let blob_end = off + len;
                    while off < blob_end {
                        let frame = tail.u16()? as usize;
                        let src = data.get(pos..pos + frame).ok_or("KV3 blob frame out of range")?;
                        pos += frame;
                        let (before, after) = blobs.split_at_mut(off);
                        let dict = &before[before.len().saturating_sub(65536)..];
                        let n = lz4_flex::block::decompress_into_with_dict(src, &mut after[..blob_end - off], dict)
                            .map_err(|e| format!("KV3 LZ4 blob: {e}"))?;
                        if n == 0 {
                            return Err("KV3 LZ4 blob frame is empty".into());
                        }
                        off += n;
                    }
                }
            }
        }
    }
    Ok(RawParts { header: w, buffer1, buffer2, blobs })
}

struct Reader<'a> {
    strings: Vec<String>,
    aux: Lanes<'a>,
    buf: Lanes<'a>,
    object_lengths: Lane<'a>,
    types: Lane<'a>,
    blob_lengths: Lane<'a>,
    blobs: Lane<'a>,
}

impl<'a> Reader<'a> {
    fn tag(&mut self) -> Result<Tag, String> {
        let b = self.types.u8()?;
        let flag = if b & 0x80 != 0 { Some(self.types.u8()?) } else { None };
        let spec = if b & 0x40 != 0 { Some(self.types.u8()?) } else { None };
        Ok(Tag { kind: b & 0x3F, flag, spec })
    }

    fn node(&mut self, tag: Tag, aux: bool) -> Result<Node, String> {
        let val = self.value(tag, aux)?;
        Ok(Node { tag, val })
    }

    fn value(&mut self, tag: Tag, aux: bool) -> Result<Val, String> {
        use kind::*;
        let lane = if aux { &mut self.aux } else { &mut self.buf };
        Ok(match tag.kind {
            NULL | TRUE | FALSE | INT64_ZERO | INT64_ONE | DOUBLE_ZERO | DOUBLE_ONE | INT32_ZERO | INT32_ONE => {
                Val::Implied
            }
            BOOL => Val::Bool(lane.b1.u8()? != 0),
            INT8 => Val::I8(lane.b1.u8()? as i8),
            UINT8 => Val::U8(lane.b1.u8()?),
            INT16 => Val::I16(lane.b2.u16()? as i16),
            UINT16 => Val::U16(lane.b2.u16()?),
            INT32 => Val::I32(lane.b4.u32()? as i32),
            UINT32 => Val::U32(lane.b4.u32()?),
            FLOAT => Val::F32(f32::from_bits(lane.b4.u32()?)),
            INT64 => Val::I64(lane.b8.u64()? as i64),
            UINT64 => Val::U64(lane.b8.u64()?),
            DOUBLE => Val::F64(f64::from_bits(lane.b8.u64()?)),
            STRING => {
                let i = self.buf.b4.u32()? as i32;
                if i < 0 {
                    Val::NoStr
                } else {
                    Val::Str(self.strings.get(i as usize).cloned().ok_or("KV3 string index out of range")?)
                }
            }
            BLOB => {
                let n = self.blob_lengths.u32()? as usize;
                Val::Blob(self.blobs.take(n)?.to_vec())
            }
            OBJECT => {
                let n = self.object_lengths.u32()? as usize;
                let mut members = Vec::with_capacity(n);
                for _ in 0..n {
                    let t = self.tag()?;
                    let id = self.buf.b4.u32()? as i32;
                    let name = if id < 0 { String::new() } else { self.strings.get(id as usize).cloned().unwrap_or_default() };
                    members.push((name, self.node(t, false)?));
                }
                Val::Object(members)
            }
            ARRAY => {
                let n = self.buf.b4.u32()? as usize;
                let mut items = Vec::with_capacity(n.min(1 << 20));
                for _ in 0..n {
                    let t = self.tag()?;
                    items.push(self.node(t, false)?);
                }
                Val::Array(items)
            }
            TYPED_ARRAY | TYPED_ARRAY_SHORT | TYPED_ARRAY_AUX => {
                let n = if tag.kind == TYPED_ARRAY { self.buf.b4.u32()? as usize } else { self.buf.b1.u8()? as usize };
                let elem = self.tag()?;
                let in_aux = tag.kind == TYPED_ARRAY_AUX;
                let mut items = Vec::with_capacity(n.min(1 << 20));
                for _ in 0..n {
                    items.push(self.node(elem, in_aux)?);
                }
                Val::Typed { elem, items }
            }
            k => return Err(format!("unknown KV3 node type {k}")),
        })
    }
}

pub fn read(data: &[u8]) -> Result<Doc, String> {
    let parts = raw_parts(data)?;
    let w = parts.header;
    let c1 = [w[7], w[16], w[8], w[9]].map(|v| v as usize);
    let (mut lanes1, _) = split_lanes(&parts.buffer1, 0, c1)?;
    let count_strings = lanes1.b4.u32()? as usize;
    let strings: Vec<String> = (0..count_strings).map(|_| lanes1.b1.cstring()).collect::<Result<_, _>>()?;

    let objects = w[27] as usize;
    let c2 = [w[22], w[23], w[24], w[25]].map(|v| v as usize);
    let obj_bytes = parts.buffer2.get(..objects * 4).ok_or("KV3 object lengths out of range")?;
    let (lanes2, end) = split_lanes(&parts.buffer2, objects * 4, c2)?;
    let types_len = w[10] as usize;
    let types = parts.buffer2.get(end..end + types_len).ok_or("KV3 types out of range")?;
    let count_blobs = w[14] as usize;
    let tail = &parts.buffer2[end + types_len..];
    let blob_lengths = tail.get(..count_blobs * 4).ok_or("KV3 blob lengths out of range")?;
    let trailer = tail.get(count_blobs * 4..count_blobs * 4 + 4).ok_or("KV3 trailer missing")?;
    if u32::from_le_bytes(trailer.try_into().unwrap()) != TRAILER {
        return Err("KV3 trailer mismatch".into());
    }

    let mut r = Reader {
        strings,
        aux: lanes1,
        buf: lanes2,
        object_lengths: Lane::new(obj_bytes),
        types: Lane::new(types),
        blob_lengths: Lane::new(blob_lengths),
        blobs: Lane::new(&parts.blobs),
    };
    let tag = r.tag()?;
    let root = r.node(tag, false)?;
    let mut format = [0u8; 16];
    format.copy_from_slice(&data[4..20]);
    Ok(Doc { format, compression: w[5] as i32, frame_size: (w[6] >> 16) as u16, strings: r.strings, root })
}

// ------------------------------------------------------------------ writing

#[derive(Default)]
struct WLanes {
    b1: Vec<u8>,
    b2: Vec<u8>,
    b4: Vec<u8>,
    b8: Vec<u8>,
}

impl WLanes {
    fn counts(&self) -> [usize; 4] {
        [self.b1.len(), self.b2.len() / 2, self.b4.len() / 4, self.b8.len() / 8]
    }
    /// Appends the lanes to `out` with their alignment (relative to `out`'s start).
    fn emit(&self, out: &mut Vec<u8>) {
        for (lane, a) in [(&self.b1, 1), (&self.b2, 2), (&self.b4, 4), (&self.b8, 8)] {
            if !lane.is_empty() {
                out.resize(align(out.len(), a), 0);
                out.extend_from_slice(lane);
            }
        }
    }
}

#[derive(Default)]
struct Writer {
    strings: Vec<String>,
    index: HashMap<String, u32>,
    aux: WLanes,
    buf: WLanes,
    object_lengths: Vec<u8>,
    objects: u32,
    /// Every array, typed or not (header word 11, high half).
    arrays: u32,
    /// Arrays the loader allocates (header word 28): generic and typed arrays,
    /// plus auxiliary-buffer arrays longer than 32 items (shorter ones are
    /// stored inline). Derived from the compiler's output, see corpus_tests.
    heap_arrays: u32,
    /// Items of those arrays, an empty generic array counting as one (word 29).
    heap_items: u32,
    /// Nodes with their own type byte: root, object members, generic array items (word 26).
    tagged: u32,
    types: Vec<u8>,
    blob_lengths: Vec<u8>,
    blobs: Vec<Vec<u8>>,
}

impl Writer {
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.index.get(s) {
            return i;
        }
        let i = self.strings.len() as u32;
        self.strings.push(s.to_string());
        self.index.insert(s.to_string(), i);
        i
    }

    fn tag(&mut self, t: Tag) {
        let mut b = t.kind & 0x3F;
        if t.flag.is_some() {
            b |= 0x80;
        }
        if t.spec.is_some() {
            b |= 0x40;
        }
        self.types.push(b);
        if let Some(f) = t.flag {
            self.types.push(f);
        }
        if let Some(s) = t.spec {
            self.types.push(s);
        }
    }

    fn node(&mut self, n: &Node, aux: bool) -> Result<(), String> {
        use kind::*;
        let lane = if aux { &mut self.aux } else { &mut self.buf };
        match (&n.val, n.tag.kind) {
            (Val::Implied, _) => {}
            (Val::Bool(v), BOOL) => lane.b1.push(*v as u8),
            (Val::I8(v), INT8) => lane.b1.push(*v as u8),
            (Val::U8(v), UINT8) => lane.b1.push(*v),
            (Val::I16(v), INT16) => lane.b2.extend_from_slice(&v.to_le_bytes()),
            (Val::U16(v), UINT16) => lane.b2.extend_from_slice(&v.to_le_bytes()),
            (Val::I32(v), INT32) => lane.b4.extend_from_slice(&v.to_le_bytes()),
            (Val::U32(v), UINT32) => lane.b4.extend_from_slice(&v.to_le_bytes()),
            (Val::F32(v), FLOAT) => lane.b4.extend_from_slice(&v.to_bits().to_le_bytes()),
            (Val::I64(v), INT64) => lane.b8.extend_from_slice(&v.to_le_bytes()),
            (Val::U64(v), UINT64) => lane.b8.extend_from_slice(&v.to_le_bytes()),
            (Val::F64(v), DOUBLE) => lane.b8.extend_from_slice(&v.to_bits().to_le_bytes()),
            (Val::Str(s), STRING) => {
                let i = self.intern(s);
                self.buf.b4.extend_from_slice(&i.to_le_bytes());
            }
            (Val::NoStr, STRING) => self.buf.b4.extend_from_slice(&(-1i32).to_le_bytes()),
            (Val::Blob(b), BLOB) => {
                self.blob_lengths.extend_from_slice(&(b.len() as u32).to_le_bytes());
                self.blobs.push(b.clone());
            }
            (Val::Object(members), OBJECT) => {
                self.objects += 1;
                self.object_lengths.extend_from_slice(&(members.len() as u32).to_le_bytes());
                self.tagged += members.len() as u32;
                for (name, child) in members {
                    self.tag(child.tag);
                    let id = self.intern(name);
                    self.buf.b4.extend_from_slice(&id.to_le_bytes());
                    self.node(child, false)?;
                }
            }
            (Val::Array(items), ARRAY) => {
                self.arrays += 1;
                self.heap_arrays += 1;
                self.heap_items += (items.len() as u32).max(1);
                self.tagged += items.len() as u32;
                self.buf.b4.extend_from_slice(&(items.len() as u32).to_le_bytes());
                for child in items {
                    self.tag(child.tag);
                    self.node(child, false)?;
                }
            }
            (Val::Typed { elem, items }, TYPED_ARRAY | TYPED_ARRAY_SHORT | TYPED_ARRAY_AUX) => {
                self.arrays += 1;
                if n.tag.kind != TYPED_ARRAY_AUX || items.len() > 32 {
                    self.heap_arrays += 1;
                    self.heap_items += items.len() as u32;
                }
                if n.tag.kind == TYPED_ARRAY {
                    self.buf.b4.extend_from_slice(&(items.len() as u32).to_le_bytes());
                } else {
                    let len = u8::try_from(items.len()).map_err(|_| "KV3 short typed array longer than 255")?;
                    self.buf.b1.push(len);
                }
                self.tag(*elem);
                let in_aux = n.tag.kind == TYPED_ARRAY_AUX;
                for child in items {
                    if child.tag != *elem {
                        return Err("KV3 typed array item with a different type".into());
                    }
                    self.node(child, in_aux)?;
                }
            }
            (v, k) => return Err(format!("KV3 value {v:?} does not match node type {k}")),
        }
        Ok(())
    }
}

fn lz4_encode(src: &[u8]) -> Vec<u8> {
    lz4_flex::block::compress(src)
}

/// Serializes a document as KV3 version 5 with the document's compression
/// (Zstd is written as LZ4).
pub fn write(doc: &Doc) -> Result<Vec<u8>, String> {
    let mut w = Writer::default();
    for s in &doc.strings {
        w.intern(s);
    }
    w.tag(doc.root.tag);
    w.tagged += 1;
    w.node(&doc.root, false)?;

    // Buffer 1: strings (+ aux bytes), aux u16, string count (+ aux u32), aux u64.
    let mut string_bytes = Vec::new();
    for s in &w.strings {
        string_bytes.extend_from_slice(s.as_bytes());
        string_bytes.push(0);
    }
    let mut b1 = WLanes::default();
    b1.b1 = string_bytes;
    b1.b1.extend_from_slice(&w.aux.b1);
    b1.b2 = w.aux.b2.clone();
    b1.b4 = (w.strings.len() as u32).to_le_bytes().to_vec();
    b1.b4.extend_from_slice(&w.aux.b4);
    b1.b8 = w.aux.b8.clone();
    let mut buffer1 = Vec::new();
    b1.emit(&mut buffer1);
    let c1 = b1.counts();

    let compression = if doc.compression == COMPRESSION_NONE { COMPRESSION_NONE } else { COMPRESSION_LZ4 };
    let frame_size = if doc.frame_size == 0 { 16384 } else { doc.frame_size } as usize;
    let mut blob_data = Vec::new();
    let mut frame_sizes = Vec::new();
    let size_blobs: usize = w.blobs.iter().map(|b| b.len()).sum();
    for blob in &w.blobs {
        if compression == COMPRESSION_NONE {
            blob_data.extend_from_slice(blob);
        } else {
            for chunk in blob.chunks(frame_size) {
                let c = lz4_encode(chunk);
                frame_sizes.extend_from_slice(&u16::try_from(c.len()).map_err(|_| "LZ4 frame too large")?.to_le_bytes());
                blob_data.extend_from_slice(&c);
            }
        }
    }

    // Buffer 2: object lengths, value lanes (aligned from the buffer's start),
    // types, blob lengths, trailer, then the LZ4 blob frame sizes.
    let mut buffer2 = w.object_lengths.clone();
    w.buf.emit(&mut buffer2);
    let c2 = w.buf.counts();
    buffer2.extend_from_slice(&w.types);
    buffer2.extend_from_slice(&w.blob_lengths);
    buffer2.extend_from_slice(&TRAILER.to_le_bytes());
    buffer2.extend_from_slice(&frame_sizes);

    let (stored1, stored2) = if compression == COMPRESSION_NONE {
        (buffer1.clone(), buffer2.clone())
    } else {
        (lz4_encode(&buffer1), lz4_encode(&buffer2))
    };

    let mut h = [0u32; 30];
    h[0] = MAGIC_V5;
    h[5] = compression as u32;
    h[6] = (frame_size as u32) << 16;
    h[7] = c1[0] as u32;
    h[8] = c1[2] as u32;
    h[9] = c1[3] as u32;
    h[10] = w.types.len() as u32;
    h[11] = (w.objects & 0xFFFF) | ((w.arrays & 0xFFFF) << 16);
    h[12] = (buffer1.len() + buffer2.len()) as u32;
    // Compressed blob frames are not counted.
    h[13] = (stored1.len() + stored2.len()) as u32;
    h[14] = w.blobs.len() as u32;
    h[15] = size_blobs as u32;
    h[16] = c1[1] as u32;
    h[17] = frame_sizes.len() as u32;
    h[18] = buffer1.len() as u32;
    h[19] = stored1.len() as u32;
    h[20] = buffer2.len() as u32;
    h[21] = stored2.len() as u32;
    h[22] = c2[0] as u32;
    h[23] = c2[1] as u32;
    h[24] = c2[2] as u32;
    h[25] = c2[3] as u32;
    h[26] = w.tagged;
    h[27] = w.objects;
    h[28] = w.heap_arrays;
    h[29] = w.heap_items;

    let mut out = Vec::with_capacity(HEADER_LEN + h[13] as usize + 4);
    for v in h {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out[4..20].copy_from_slice(&doc.format);
    out.extend_from_slice(&stored1);
    out.extend_from_slice(&stored2);
    out.extend_from_slice(&blob_data);
    if !w.blobs.is_empty() {
        out.extend_from_slice(&TRAILER.to_le_bytes());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Doc {
        let root = Node::object(vec![
            ("m_name".into(), Node::string("drifter")),
            ("m_material".into(), Node::resource("models/x.vmat")),
            ("m_n".into(), Node::i32(-7)),
            ("m_f".into(), Node::f32(0.5)),
            ("m_on".into(), Node::bool(true)),
            ("m_v".into(), Node::f32_array(&[1.0, 2.0, 3.0])),
            ("m_blob".into(), Node::blob((0..40000u32).map(|i| (i % 251) as u8).collect())),
            ("m_list".into(), Node::array(vec![Node::object(vec![("a".into(), Node::i64(5))]), Node::string("")])),
        ]);
        Doc { format: [7; 16], compression: COMPRESSION_LZ4, frame_size: 16384, strings: vec![], root }
    }

    #[test]
    fn round_trip_lz4_and_none() {
        for c in [COMPRESSION_LZ4, COMPRESSION_NONE] {
            let mut d = sample();
            d.compression = c;
            let bytes = write(&d).unwrap();
            let back = read(&bytes).unwrap();
            assert_eq!(back.root, d.root);
            assert_eq!(back.format, d.format);
            // Writing again reproduces the same bytes.
            assert_eq!(write(&back).unwrap(), bytes);
        }
    }
}
