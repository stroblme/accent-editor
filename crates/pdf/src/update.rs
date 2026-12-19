//! One editing session's incremental update (ISO 32000-1 §7.5.6): the objects it adds and
//! changes, written after the file unchanged as one section, in the file's own xref style.

use std::collections::BTreeMap;

use crate::crypt::Crypt;
use crate::write;
use crate::{Dict, Object, Pdf, Ref, Result};

/// The trailer keys a section writes itself, or that belong to an xref stream's dictionary.
pub(crate) const OWN: &[&[u8]] = &[
    b"Prev",
    b"XRefStm",
    b"Size",
    b"Type",
    b"W",
    b"Index",
    b"Filter",
    b"DecodeParms",
    b"Length",
    b"DL",
];

#[derive(Clone)]
pub struct Update {
    /// The file before this session: its size, and whether a line end closes it.
    base_len: u64,
    base_ends_line: bool,
    /// The base's newest xref, which the section names as its `/Prev`, and its style.
    prev: u64,
    stream: bool,
    /// The base's newest trailer less the keys of [`OWN`].
    trailer: Dict,
    /// The number the next new object gets.
    next: u32,
    /// The session's objects, each serialised once, when added or set, with the turn it was last
    /// set in, which is where a section writes it.
    objects: BTreeMap<u32, (Ref, Object, Vec<u8>, u64)>,
    /// How many times an object has been set.
    sets: u64,
    /// An encrypted base's handler: what the session writes is encrypted as the file is.
    crypt: Option<Crypt>,
}

impl Update {
    /// An empty session over `base`.
    pub fn new(base: &Pdf) -> Update {
        let base_len = base.src.size();
        let last = base
            .src
            .read_vec(base_len.saturating_sub(1), 1)
            .unwrap_or_default();
        let mut trailer = base.trailer().clone();
        for key in OWN {
            trailer.remove(key);
        }
        // `/Size` from the trailer, unless an entry says the file has more.
        let size = base
            .trailer()
            .get(b"Size")
            .and_then(Object::as_int)
            .unwrap_or(0);
        let highest = base.xref.entries.keys().max().map_or(0, |n| n + 1);
        Update {
            base_len,
            base_ends_line: matches!(last.as_slice(), [b'\n' | b'\r']),
            prev: base.startxref(),
            stream: base.xref_is_stream(),
            trailer,
            next: u32::try_from(size).unwrap_or(0).max(highest).max(1),
            objects: BTreeMap::new(),
            sets: 0,
            crypt: base.crypt.clone(),
        }
    }

    /// `object` as a new object of the session.
    pub fn add(&mut self, object: Object) -> Ref {
        let r = Ref {
            num: self.next,
            generation: 0,
        };
        self.next += 1;
        self.set(r, object);
        r
    }

    /// `r` replaced by `object` for the rest of the session.
    pub fn set(&mut self, r: Ref, object: Object) {
        let mut bytes = Vec::new();
        match &self.crypt {
            Some(crypt) => {
                let mut sealed = object.clone();
                crypt.encrypt(r, &mut sealed);
                write::indirect(&mut bytes, r, &sealed);
            }
            None => write::indirect(&mut bytes, r, &object),
        }
        self.sets += 1;
        self.objects.insert(r.num, (r, object, bytes, self.sets));
    }

    /// Whether the session has written nothing yet.
    pub fn is_empty(&self) -> bool {
        self.objects.is_empty()
    }

    /// `r` as the session has it: its own version, else the file's.
    pub fn get(&self, base: &Pdf, r: Ref) -> Result<Object> {
        match self.objects.get(&r.num) {
            Some((own, object, ..)) if *own == r => Ok(object.clone()),
            _ => base.get(r),
        }
    }

    /// The section that, written after the base, makes it the session's document: the objects in
    /// the order they were last set, an xref of them, the trailer, `startxref`. An object set
    /// again moves to the end, so a section written later starts as an earlier one did up to the
    /// first object set since, which is all a remote vault's upload sends again of it.
    pub fn section(&self) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.base_ends_line {
            out.push(b'\n');
        }
        let mut objects: Vec<_> = self.objects.values().collect();
        objects.sort_by_key(|(.., set)| *set);
        let mut rows = Vec::new();
        for (r, _, bytes, _) in objects {
            rows.push((*r, self.base_len + out.len() as u64));
            out.extend(bytes);
        }
        rows.sort_by_key(|(r, _)| r.num);
        let xref = self.base_len + out.len() as u64;
        let mut trailer = self.trailer.clone();
        trailer.set(b"Prev", Object::Int(self.prev as i64));
        match self.stream {
            false => {
                trailer.set(b"Size", Object::Int(i64::from(self.next)));
                write::table(&mut out, &rows, false);
                out.extend(b"trailer\n");
                write::object(&mut out, &Object::Dict(trailer));
                out.push(b'\n');
            }
            true => {
                // The xref stream is an object of its own, the next number, listed in itself.
                let own = Ref {
                    num: self.next,
                    generation: 0,
                };
                rows.push((own, xref));
                trailer.set(b"Size", Object::Int(i64::from(self.next) + 1));
                let rows: Vec<_> = (rows.iter())
                    .map(|(r, offset)| (r.num, [1, *offset, u64::from(r.generation)]))
                    .collect();
                let stream = write::xref_stream(&rows, trailer);
                write::indirect(&mut out, own, &Object::Stream(stream));
            }
        }
        out.extend(format!("startxref\n{xref}\n%%EOF\n").bytes());
        out
    }
}
