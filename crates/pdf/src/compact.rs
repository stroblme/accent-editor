//! A document written again whole, as the objects its trailer still reaches: what Compact PDF
//! writes. What its sessions left out of reach goes (a deleted page, an erased stroke, every
//! version of an object a later section replaced), and every xref but one with it.
//!
//! Each object keeps its number and generation, so what was encrypted is sealed again under the
//! keys it had, and the file keeps its own xref style, as an update does.

use std::collections::{BTreeMap, HashSet};

use crate::update::OWN;
use crate::{Dict, Error, Object, Pdf, Ref, Result, Stream, Update, write};

/// How many objects one object stream packs: writers pack 100 to 255.
const PACKED: usize = 100;

/// Where an object of the written file is, as an xref stream's row says it: free (0) and the next
/// free number, in the file (1) at an offset, or in an object stream (2) at an index; then its
/// generation.
type Row = [u64; 3];

/// The document `base` with `session` over it, its pages `pages`, as one file of the objects its
/// trailer reaches: object streams in an xref stream where its newest section is an xref stream, a
/// table where it is one. A signature anywhere in it is [`Error::Signed`], since it covers bytes
/// this moves.
///
/// A page not among `pages` goes, though a bookmark, a link or a named destination still names
/// it, as they do so that Undo can put a deleted page back whole (`Copier::reference` in
/// accent-core leaves such a page behind alike). What names it then leads nowhere.
///
// ponytail: every live object is held until it is written, and the new file beside them, about
// twice the file's size in memory. Writing each as it is read again is the upgrade if a scan of
// hundreds of MB needs it.
pub fn compact(base: &Pdf, session: Option<&Update>, pages: &[Ref]) -> Result<Vec<u8>> {
    let get = |r: Ref| match session {
        Some(update) => update.get(base, r),
        None => base.get(r),
    };
    let mut trailer = base.trailer().clone();
    for key in OWN {
        trailer.remove(key);
    }
    let (live, dead) = reachable(&trailer, pages, get)?;
    // Past every number still named too, so no object a later session adds takes one of those.
    let named = live.keys().chain(dead.keys()).max();
    let size = named.map_or(1, |n| n + 1);
    let version = base.version().unwrap_or_else(|| "1.7".to_string());
    // The binary comment tells a transfer program the file is not text.
    let mut out = format!("%PDF-{version}\n%").into_bytes();
    out.extend(b"\xe2\xe3\xcf\xd3\n");
    let mut rows = BTreeMap::new();
    if !base.xref_is_stream() {
        for (r, object) in live.values() {
            put(base, &mut out, &mut rows, *r, object);
        }
        let xref = out.len();
        table(&mut out, &linked(&rows, &dead, size));
        trailer.set(b"Size", Object::Int(i64::from(size)));
        out.extend(b"trailer\n");
        write::object(&mut out, &Object::Dict(trailer));
        out.extend(format!("\nstartxref\n{xref}\n%%EOF\n").bytes());
        return Ok(out);
    }
    // What an object stream may not hold (ISO 32000-1 §7.5.7): a stream, an object of another
    // generation, the `/Encrypt` dictionary.
    let (alone, packed): (Vec<_>, Vec<_>) = live.values().partition(|(r, object)| {
        matches!(object, Object::Stream(_)) || r.generation != 0 || Some(*r) == base.encryption
    });
    for (r, object) in alone {
        put(base, &mut out, &mut rows, *r, object);
    }
    let mut next = size;
    for members in packed.chunks(PACKED) {
        let own = Ref {
            num: next,
            generation: 0,
        };
        next += 1;
        for (index, (r, _)) in members.iter().enumerate() {
            rows.insert(r.num, [2, u64::from(own.num), index as u64]);
        }
        put(base, &mut out, &mut rows, own, &object_stream(members));
    }
    // The xref stream is the last object, listed in itself and never encrypted.
    let own = Ref {
        num: next,
        generation: 0,
    };
    let xref = out.len() as u64;
    rows.insert(own.num, [1, xref, 0]);
    trailer.set(b"Size", Object::Int(i64::from(own.num) + 1));
    let mut stream = write::xref_stream(&linked(&rows, &dead, own.num + 1), trailer);
    stream.raw = deflate(&stream.raw);
    stream
        .dict
        .set(b"Filter", Object::Name(b"FlateDecode".to_vec()));
    write::indirect(&mut out, own, &Object::Stream(stream));
    out.extend(format!("startxref\n{xref}\n%%EOF\n").bytes());
    Ok(out)
}

/// Every object `trailer` reaches through `get`, by number, and every reference it does not
/// follow, to nothing or to a page not among `pages`, by number with its generation. Those are
/// left as they are, and read as null (ISO 32000-1 §7.3.10) once their number is free.
#[allow(clippy::type_complexity)]
fn reachable(
    trailer: &Dict,
    pages: &[Ref],
    get: impl Fn(Ref) -> Result<Object>,
) -> Result<(BTreeMap<u32, (Ref, Object)>, BTreeMap<u32, u16>)> {
    let pages: HashSet<Ref> = pages.iter().copied().collect();
    let mut todo = Vec::new();
    refs(&Object::Dict(trailer.clone()), &mut todo)?;
    let (mut live, mut dead) = (BTreeMap::new(), BTreeMap::new());
    while let Some(r) = todo.pop() {
        if r.num == 0 || live.contains_key(&r.num) || dead.contains_key(&r.num) {
            continue;
        }
        let object = get(r)?;
        let kind = object.as_dict().and_then(|d| d.get(b"Type")?.as_name());
        if object == Object::Null || (kind == Some(b"Page") && !pages.contains(&r)) {
            dead.insert(r.num, r.generation);
            continue;
        }
        refs(&object, &mut todo)?;
        live.insert(r.num, (r, object));
    }
    Ok((live, dead))
}

/// The references in `object`, onto `out`, but a stream's `/Length`, which the writer gives every
/// stream itself; [`Error::Signed`] at a signature's dictionary or a document timestamp's
/// (ISO 32000-1 §12.8.1), direct in its field or an object of its own.
fn refs(object: &Object, out: &mut Vec<Ref>) -> Result<()> {
    match object {
        Object::Ref(r) => out.push(*r),
        Object::Array(items) => {
            for item in items {
                refs(item, out)?;
            }
        }
        Object::Dict(d) => {
            let kind = d.get(b"Type").and_then(Object::as_name);
            if d.get(b"ByteRange").is_some() || matches!(kind, Some(b"Sig" | b"DocTimeStamp")) {
                return Err(Error::Signed);
            }
            for (_, value) in &d.0 {
                refs(value, out)?;
            }
        }
        Object::Stream(s) => {
            for (key, value) in &s.dict.0 {
                if key != b"Length" {
                    refs(value, out)?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// `object` written as `r` and its row kept, sealed under the file's key unless it is the
/// `/Encrypt` dictionary, which is never encrypted.
fn put(base: &Pdf, out: &mut Vec<u8>, rows: &mut BTreeMap<u32, Row>, r: Ref, object: &Object) {
    rows.insert(r.num, [1, out.len() as u64, u64::from(r.generation)]);
    match base.crypt.as_ref().filter(|_| Some(r) != base.encryption) {
        Some(crypt) => {
            let mut sealed = object.clone();
            crypt.encrypt(r, &mut sealed);
            write::indirect(out, r, &sealed);
        }
        None => write::indirect(out, r, object),
    }
}

/// `members` packed into one object stream, deflated. Their strings stay in the clear: an
/// encrypted file seals the stream around them.
fn object_stream(members: &[&(Ref, Object)]) -> Object {
    let (mut head, mut body) = (Vec::new(), Vec::new());
    for (r, object) in members {
        head.extend(format!("{} {} ", r.num, body.len()).bytes());
        write::object(&mut body, object);
        body.push(b'\n');
    }
    let first = head.len();
    head.extend(body);
    let int = |n: usize| Object::Int(n as i64);
    Object::Stream(Stream {
        dict: Dict(vec![
            (b"Type".to_vec(), Object::Name(b"ObjStm".to_vec())),
            (b"N".to_vec(), int(members.len())),
            (b"First".to_vec(), int(first)),
            (b"Filter".to_vec(), Object::Name(b"FlateDecode".to_vec())),
        ]),
        raw: deflate(&head),
    })
}

/// Every number below `size` with its row, those no object has linked into the free list
/// (ISO 32000-1 §7.5.4): object 0 at its head, each naming the next and the last naming 0. A
/// number something still names (`dead`) is given the generation after the one it names, so an
/// object a later writer puts there is not what it names.
fn linked(rows: &BTreeMap<u32, Row>, dead: &BTreeMap<u32, u16>, size: u32) -> Vec<(u32, Row)> {
    let free: Vec<u32> = (0..size).filter(|n| !rows.contains_key(n)).collect();
    let mut all: Vec<(u32, Row)> = rows.iter().map(|(n, row)| (*n, *row)).collect();
    for (i, &n) in free.iter().enumerate() {
        let next = free.get(i + 1).copied().unwrap_or(0);
        let generation = match (n, dead.get(&n)) {
            (0, _) => 65535,
            (_, Some(named)) => named.saturating_add(1),
            (_, None) => 0,
        };
        all.push((n, [0, u64::from(next), u64::from(generation)]));
    }
    all.sort_by_key(|(n, _)| *n);
    all
}

/// The xref table of a file never updated: one subsection, from object 0 (ISO 32000-1 §7.5.4).
fn table(out: &mut Vec<u8>, rows: &[(u32, Row)]) {
    out.extend(format!("xref\n0 {}\n", rows.len()).bytes());
    for (_, [kind, at, generation]) in rows {
        let kind = if *kind == 1 { 'n' } else { 'f' };
        out.extend(format!("{at:010} {generation:05} {kind} \n").bytes());
    }
}

pub(crate) fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}
