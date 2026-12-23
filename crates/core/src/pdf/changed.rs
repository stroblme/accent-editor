//! Which pages of a document read again from its file show otherwise than before, so a view
//! renders only those again.

use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};

use accent_pdf::{Object, Ref};

use super::PdfDoc;

impl PdfDoc {
    /// The pages this document, read again from its file, may show otherwise than `before`
    /// showed them, or `None` for every page.
    ///
    /// The objects that changed between the two files ([`accent_pdf::Pdf::changed`]) say which,
    /// where the pages are the same ones in the same order: a page changed when it reaches one of
    /// them ([`PdfDoc::reached`]). A change no page reaches, of the catalog (optional content,
    /// the form), a page tree node or an object freed, counts for every page, as do strokes the
    /// tab had not saved, which are in neither file: a stale picture is worse than a slow one.
    ///
    // ponytail: both files are read whole to find where they part, and a file written anew has
    // every object read from both and compared, which costs what reading the file does; a page
    // rendered again costs more. A hash per object kept from the open is the upgrade if rereads
    // of large scans ever count.
    pub fn changed_pages(&self, before: &PdfDoc) -> Option<Vec<usize>> {
        if !before.section.is_empty() || self.cos.pages != before.cos.pages {
            return None;
        }
        let (now, was) = (self.base_bytes().ok()?, before.base_bytes().ok()?);
        let parted = now.iter().zip(&was).take_while(|(a, b)| a == b).count() as u64;
        let (pdf, old) = (&self.cos.pdf, &before.cos.pdf);
        // What a writer writes beside what pages show: an xref stream, an object stream round
        // other objects, and the document's `/Info` and XMP metadata.
        let info = pdf.trailer().get(b"Info").and_then(Object::reference);
        let metadata = (pdf.root().ok()?.get(b"Metadata")).and_then(Object::reference);
        let container = |o: Result<Object, _>| {
            matches!(o, Ok(Object::Stream(s)) if matches!(s.dict.get(b"Type"),
                Some(Object::Name(n)) if n == b"XRef" || n == b"ObjStm"))
        };
        let aside = |r: &Ref| {
            Some(*r) == info
                || Some(*r) == metadata
                || match pdf.get(*r) {
                    Ok(Object::Null) => container(old.get(*r)),
                    now => container(now),
                }
        };
        let changed: HashSet<u32> = (pdf.changed(old, parted).ok()?.iter())
            .filter(|r| !aside(r))
            .map(|r| r.num)
            .collect();
        let (mut children, mut reached_any, mut out) = (HashMap::new(), HashSet::new(), Vec::new());
        for (i, &page) in self.cos.pages.iter().enumerate() {
            let reached = self.reached(page, &mut children)?;
            if reached.iter().any(|num| changed.contains(num)) {
                out.push(i);
            }
            reached_any.extend(reached);
        }
        changed.is_subset(&reached_any).then_some(out)
    }

    /// Every object the page `page` reaches: its own, what it refers to and what it inherits
    /// (`/Resources`, its boxes and turn), on through contents, resources, annotations and their
    /// appearances, but never into another page or a page tree node, nor back up a `/Parent` or
    /// an annotation's `/P`. `children` keeps each object's references, and whether it is a page
    /// or a node, across pages.
    fn reached(
        &self,
        page: Ref,
        children: &mut HashMap<u32, (bool, Vec<Ref>)>,
    ) -> Option<HashSet<u32>> {
        let mut stack = vec![page];
        for key in [&b"Resources"[..], b"MediaBox", b"CropBox", b"Rotate"] {
            if let Some(value) = self.cos.inherited(page, key).ok()? {
                refs(&value, &mut stack);
            }
        }
        let mut seen = HashSet::new();
        while let Some(r) = stack.pop() {
            if seen.contains(&r.num) {
                continue;
            }
            let (tree, kids) = match children.entry(r.num) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(slot) => slot.insert(self.node(r)?),
            };
            if *tree && r != page {
                continue;
            }
            seen.insert(r.num);
            stack.extend(kids.iter().copied());
        }
        Some(seen)
    }

    /// Whether `r` is a page or a page tree node, and the references it holds.
    fn node(&self, r: Ref) -> Option<(bool, Vec<Ref>)> {
        let object = self.cos.get(r).ok()?;
        let dict = match &object {
            Object::Dict(d) => Some(d),
            Object::Stream(s) => Some(&s.dict),
            _ => None,
        };
        let tree = (dict.and_then(|d| d.get(b"Type")))
            .is_some_and(|t| matches!(t, Object::Name(n) if n == b"Page" || n == b"Pages"));
        let mut kids = Vec::new();
        refs(&object, &mut kids);
        Some((tree, kids))
    }
}

/// The references `object` holds, in arrays and dictionaries within it too, but not a
/// dictionary's `/Parent` or `/P`, which lead back up to the page or its tree.
fn refs(object: &Object, out: &mut Vec<Ref>) {
    let dict = match object {
        Object::Ref(r) => return out.push(*r),
        Object::Array(items) => return items.iter().for_each(|o| refs(o, out)),
        Object::Dict(d) => d,
        Object::Stream(s) => &s.dict,
        _ => return,
    };
    (dict.0.iter())
        .filter(|(key, _)| key.as_slice() != b"Parent" && key.as_slice() != b"P")
        .for_each(|(_, o)| refs(o, out));
}
