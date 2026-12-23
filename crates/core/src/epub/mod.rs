//! An ebook (EPUB 2 and 3) as accent reads it: the package its container names, its title and
//! authors, its spine of XHTML documents in reading order, its table of contents and its cover,
//! all read from the zip with accent's own reader ([`zip`]) and `quick-xml`.
//!
//! A book whose chapters are encrypted is refused as DRM; an obfuscated font is no chapter and
//! is ignored, as is a picture that is encrypted (OCF 3.3 §4.2.6.3.2).

mod cache;
mod footnotes;
mod note;
mod style;
mod svg;
mod zip;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use quick_xml::Reader;
use quick_xml::events::{BytesStart, Event};

use crate::markdown::percent_decode;
use crate::path::{parent_dir, resolve};
use crate::{Error, Result};

pub use cache::{Cached, Held, cache};
pub use note::{Converted, Options, Picture};
pub use zip::{MAX_BOOK, MAX_ENTRY};

/// What every spine document of one book may come to together.
pub const MAX_XHTML: u64 = 64 << 20;

/// The two font obfuscations OCF allows, which keep a font from being copied and hide no text.
const OBFUSCATION: [&str; 2] = [
    "http://www.idpf.org/2008/embedding",
    "http://ns.adobe.com/pdf/enc#RC",
];

/// An entry of the table of contents: how deep it is (0 at the top), what it says, and the
/// spine document and fragment it leads to.
#[derive(Debug, Clone, PartialEq)]
pub struct TocEntry {
    pub depth: usize,
    pub label: String,
    pub path: String,
    pub fragment: Option<String>,
}

pub struct Epub {
    zip: zip::Archive,
    pub title: Option<String>,
    pub authors: Vec<String>,
    /// The XHTML documents read in order, by their paths in the zip.
    pub spine: Vec<String>,
    /// The spine's documents that are out of that order (`linear="no"`), encrypted ones left out:
    /// only their footnotes are read.
    asides: Vec<String>,
    pub toc: Vec<TocEntry>,
    /// The cover picture's path in the zip.
    pub cover: Option<String>,
    /// The manifest's pictures by their paths in the zip, encrypted ones left out.
    images: HashSet<String>,
}

impl Epub {
    pub fn open(path: &Path) -> Result<Epub> {
        let zip = zip::Archive::open(path)?;
        let container = tree(&zip, "META-INF/container.xml")?;
        let package = (container.find("rootfile"))
            .and_then(|r| r.attr("full-path"))
            .ok_or_else(|| Error::Invalid("the ebook names no package document".into()))?
            .to_string();
        let opf = tree(&zip, &package)?;
        let dir = parent_dir(&package);
        let metadata = opf.find("metadata");
        let title = (metadata.and_then(|m| m.find("title")))
            .map(|t| collapse(&t.text()))
            .filter(|t| !t.is_empty());
        let authors = (metadata.into_iter())
            .flat_map(|m| m.elements().filter(|e| e.name == "creator"))
            .map(|c| collapse(&c.text()))
            .filter(|c| !c.is_empty())
            .collect();
        // id → (path, media type, properties)
        let mut manifest: HashMap<&str, (String, &str, &str)> = HashMap::new();
        for item in (opf.find("manifest").into_iter()).flat_map(Node::elements) {
            if let (Some(id), Some(href)) = (item.attr("id"), item.attr("href")) {
                let at = href_path(dir, href);
                let media = item.attr("media-type").unwrap_or_default();
                let properties = item.attr("properties").unwrap_or_default();
                manifest.insert(id, (at, media, properties));
            }
        }
        let encrypted = encrypted(&zip)?;
        let spine_element = opf.find("spine");
        let (mut spine, mut asides) = (Vec::new(), Vec::new());
        for itemref in (spine_element.into_iter()).flat_map(Node::elements) {
            let Some((at, media, _)) = itemref.attr("idref").and_then(|id| manifest.get(id)) else {
                continue;
            };
            if !is_xhtml(media) {
                continue;
            }
            match (itemref.attr("linear") == Some("no"), encrypted.contains(at)) {
                (true, true) => {}
                (true, false) => asides.push(at.clone()),
                (false, true) => {
                    return Err(Error::Invalid("the book is protected by DRM".into()));
                }
                (false, false) => spine.push(at.clone()),
            }
        }
        let images: HashSet<String> = (manifest.values())
            .filter(|(at, media, _)| media.starts_with("image/") && !encrypted.contains(at))
            .map(|(at, ..)| at.clone())
            .collect();
        let cover_meta = (metadata.into_iter())
            .flat_map(Node::elements)
            .find(|m| m.name == "meta" && m.attr("name") == Some("cover"))
            .and_then(|m| m.attr("content"));
        let cover = (manifest.values())
            .find(|(_, _, p)| p.split_whitespace().any(|p| p == "cover-image"))
            .or_else(|| cover_meta.and_then(|id| manifest.get(id)))
            .map(|(at, ..)| at.clone())
            .filter(|at| images.contains(at));
        let nav = (manifest.values()).find(|(_, _, p)| p.split_whitespace().any(|p| p == "nav"));
        let ncx = (spine_element.and_then(|s| s.attr("toc")))
            .and_then(|id| manifest.get(id))
            .or_else(|| {
                (manifest.values()).find(|(_, media, _)| *media == "application/x-dtbncx+xml")
            });
        let mut toc = Vec::new();
        if let Some((at, ..)) = nav {
            nav_toc(&tree(&zip, at)?, parent_dir(at), &mut toc);
        }
        if toc.is_empty()
            && let Some((at, ..)) = ncx
        {
            let ncx = tree(&zip, at)?;
            if let Some(map) = ncx.find("navMap") {
                ncx_toc(map, parent_dir(at), 0, &mut toc);
            }
        }
        Ok(Epub {
            zip,
            title,
            authors,
            spine,
            asides,
            toc,
            cover,
            images,
        })
    }

    /// The bytes of the entry at `at`.
    pub fn read(&self, at: &str) -> Result<Vec<u8>> {
        self.zip.read(at)
    }

    /// Whether `at` is a picture of the manifest that is not encrypted.
    pub fn is_image(&self, at: &str) -> bool {
        self.images.contains(at)
    }
}

/// Whether a manifest item of `media` type is a document the spine reads.
fn is_xhtml(media: &str) -> bool {
    matches!(media, "application/xhtml+xml" | "text/html")
}

/// The zip path an `href` written in a document at `dir` names, without its fragment.
pub(crate) fn href_path(dir: &str, href: &str) -> String {
    let file = href.split('#').next().unwrap_or_default();
    resolve(dir, &percent_decode(file))
}

/// Whitespace as XML text shows it in a title: each stretch one space, none at either end.
fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The entries `META-INF/encryption.xml` says are encrypted by anything but a font obfuscation.
fn encrypted(zip: &zip::Archive) -> Result<HashSet<String>> {
    const NAME: &str = "META-INF/encryption.xml";
    if !zip.has(NAME) {
        return Ok(HashSet::new());
    }
    let xml = tree(zip, NAME)?;
    let mut found = HashSet::new();
    let mut data = Vec::new();
    xml.all("EncryptedData", &mut data);
    for data in data {
        let method = (data.find("EncryptionMethod")).and_then(|m| m.attr("Algorithm"));
        if method.is_some_and(|m| OBFUSCATION.contains(&m)) {
            continue;
        }
        if let Some(uri) = data.find("CipherReference").and_then(|c| c.attr("URI")) {
            found.insert(href_path("", uri));
        }
    }
    Ok(found)
}

/// The table of contents an EPUB 3 navigation document gives: its `<nav epub:type="toc">`, else
/// its first `<nav>`, as nested `<ol>`s of `<li>`s, each led by an `<a>` or a `<span>` heading.
fn nav_toc(doc: &Node, dir: &str, toc: &mut Vec<TocEntry>) {
    let mut navs = Vec::new();
    doc.all("nav", &mut navs);
    let nav = (navs.iter())
        .find(|n| {
            n.attr("type")
                .is_some_and(|t| t.split_whitespace().any(|t| t == "toc"))
        })
        .or(navs.first());
    if let Some(list) = nav.and_then(|n| n.find("ol")) {
        nav_list(list, dir, 0, toc);
    }
}

fn nav_list(list: &Node, dir: &str, depth: usize, toc: &mut Vec<TocEntry>) {
    for li in list.elements().filter(|e| e.name == "li") {
        let label = li.elements().find(|e| e.name == "a" || e.name == "span");
        if let Some(a) = label.filter(|a| a.name == "a")
            && let Some(href) = a.attr("href")
        {
            toc.push(TocEntry {
                depth,
                label: collapse(&a.text()),
                path: href_path(dir, href),
                fragment: fragment(href),
            });
        }
        if let Some(nested) = li.elements().find(|e| e.name == "ol") {
            nav_list(nested, dir, depth + 1, toc);
        }
    }
}

/// The table of contents an NCX gives (EPUB 2): `navPoint`s nested in its `navMap`.
fn ncx_toc(parent: &Node, dir: &str, depth: usize, toc: &mut Vec<TocEntry>) {
    for point in parent.elements().filter(|e| e.name == "navPoint") {
        let label = (point.find("navLabel")).map(|l| collapse(&l.text()));
        let src = point.find("content").and_then(|c| c.attr("src"));
        if let (Some(label), Some(src)) = (label, src) {
            toc.push(TocEntry {
                depth,
                label,
                path: href_path(dir, src),
                fragment: fragment(src),
            });
        }
        ncx_toc(point, dir, depth + 1, toc);
    }
}

/// The part of `href` after its `#`, percent-decoded, where it has one.
fn fragment(href: &str) -> Option<String> {
    let (_, fragment) = href.split_once('#')?;
    (!fragment.is_empty()).then(|| percent_decode(fragment))
}

/// An element of a package, a container, an NCX or a navigation document: its local name (no
/// namespace prefix), attributes by local name, and what is inside it in order.
#[derive(Default)]
struct Node {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<Child>,
}

enum Child {
    Element(Node),
    Text(String),
}

/// Deeper than any package or table of contents nests, and shallow enough that walking and
/// dropping the tree recursively never runs out of stack.
const MAX_DEPTH: usize = 256;

impl Node {
    fn attr(&self, name: &str) -> Option<&str> {
        (self.attrs.iter())
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn elements(&self) -> impl Iterator<Item = &Node> {
        self.children.iter().filter_map(|c| match c {
            Child::Element(e) => Some(e),
            Child::Text(_) => None,
        })
    }

    /// The first element named `name` at or below this one, in document order.
    fn find(&self, name: &str) -> Option<&Node> {
        (self.name == name)
            .then_some(self)
            .or_else(|| self.elements().find_map(|e| e.find(name)))
    }

    /// Every element named `name` at or below this one, outermost first.
    fn all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        if self.name == name {
            out.push(self);
        }
        for e in self.elements() {
            e.all(name, out);
        }
    }

    /// The text inside it, nested elements' included.
    fn text(&self) -> String {
        let mut out = String::new();
        for child in &self.children {
            match child {
                Child::Text(t) => out.push_str(t),
                Child::Element(e) => out.push_str(&e.text()),
            }
        }
        out
    }
}

/// The XML entry `at` as a tree under a nameless root, read tolerantly: an end tag that matches
/// nothing is ignored, and any named character reference is read as HTML names it.
fn tree(zip: &zip::Archive, at: &str) -> Result<Node> {
    let bytes = zip.read(at)?;
    let xml = String::from_utf8_lossy(&bytes);
    let mut reader = Reader::from_str(&xml);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    let mut open = vec![Node::default()];
    let broken = |e: &dyn std::fmt::Display| Error::Invalid(format!("cannot read {at}: {e}"));
    loop {
        match reader.read_event().map_err(|e| broken(&e))? {
            Event::Start(start) => {
                if open.len() > MAX_DEPTH {
                    return Err(broken(&format!(
                        "elements nested more than {MAX_DEPTH} deep"
                    )));
                }
                open.push(node(&start));
            }
            Event::Empty(start) => push(&mut open, Child::Element(node(&start))),
            Event::End(_) if open.len() > 1 => {
                let done = open.pop().expect("longer than one");
                push(&mut open, Child::Element(done));
            }
            Event::Text(text) => push(&mut open, Child::Text(text.xml10_content().into_owned())),
            Event::CData(data) => push(&mut open, Child::Text(data.to_string())),
            Event::GeneralRef(name) => {
                let text = accent_drawio::html::decode(&format!("&{};", &*name));
                push(&mut open, Child::Text(text));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    while open.len() > 1 {
        let done = open.pop().expect("longer than one");
        push(&mut open, Child::Element(done));
    }
    Ok(open.pop().expect("the root stays"))
}

fn push(open: &mut [Node], child: Child) {
    open.last_mut()
        .expect("the root stays")
        .children
        .push(child);
}

/// An element's local name and its attributes by local name, their values' character
/// references decoded as HTML's.
fn node(start: &BytesStart) -> Node {
    let local = |name: &str| name.rsplit(':').next().unwrap_or_default().to_string();
    let attrs = (start.attributes().flatten())
        .map(|a| (local(a.key.as_ref()), accent_drawio::html::decode(&a.value)))
        .collect();
    Node {
        name: local(start.name().as_ref()),
        attrs,
        children: Vec::new(),
    }
}

#[cfg(any(test, feature = "fixtures"))]
pub mod fixture;

#[cfg(test)]
mod tests {
    use super::fixture::{PNG, book, epub, package, xhtml};
    use super::*;

    fn open(bytes: &[u8]) -> Result<Epub> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        std::fs::write(&path, bytes).unwrap();
        Epub::open(&path)
    }

    /// Where `needle` first is in `hay`.
    fn find(hay: &[u8], needle: &[u8]) -> usize {
        hay.windows(needle.len()).position(|w| w == needle).unwrap()
    }

    #[test]
    fn a_book_reads_its_package_spine_toc_and_cover() {
        let book = open(&book()).unwrap();
        assert_eq!(book.title.as_deref(), Some("A Tale & Two"));
        assert_eq!(book.authors, ["Ann Author", "Bo Writer"]);
        assert_eq!(
            book.spine,
            [
                "OEBPS/cover.xhtml",
                "OEBPS/text/one.xhtml",
                "OEBPS/text/two.xhtml",
                "OEBPS/text/three b.xhtml"
            ]
        );
        let toc: Vec<_> = (book.toc.iter())
            .map(|t| {
                (
                    t.depth,
                    t.label.as_str(),
                    t.path.as_str(),
                    t.fragment.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            toc,
            [
                (0, "Book One & All", "OEBPS/text/one.xhtml", None),
                (
                    1,
                    "The second CHAPTER I",
                    "OEBPS/text/two.xhtml",
                    Some("c1")
                ),
                (0, "Interlude", "OEBPS/text/three b.xhtml", None),
            ]
        );
        assert_eq!(book.cover.as_deref(), Some("OEBPS/images/cover.png"));
        // Stored and deflated entries both read back whole.
        assert_eq!(book.read("OEBPS/images/a/img.png").unwrap(), PNG);
        assert!(
            String::from_utf8(book.read("OEBPS/text/one.xhtml").unwrap())
                .unwrap()
                .contains("CHAPTER I")
        );
    }

    #[test]
    fn a_damaged_or_oversized_entry_is_refused() {
        let mut bytes = book();
        let at = find(&bytes, &PNG);
        bytes[at + 30] ^= 0xff;
        let damaged = open(&bytes).unwrap();
        let e = damaged.read("OEBPS/images/cover.png").unwrap_err();
        assert!(e.to_string().contains("checksum"), "{e}");
        // A central directory claiming more than 64 MiB is refused before anything inflates.
        let mut bytes = book();
        let name = b"OEBPS/images/a/img.png";
        let entry = (bytes.windows(4).enumerate())
            .filter(|(_, w)| *w == 0x0201_4b50u32.to_le_bytes())
            .map(|(at, _)| at)
            .find(|&at| bytes[at + 46..].starts_with(name))
            .unwrap();
        bytes[entry + 24..entry + 28].copy_from_slice(&(65u32 << 20).to_le_bytes());
        let e = open(&bytes)
            .unwrap()
            .read("OEBPS/images/a/img.png")
            .unwrap_err();
        assert!(e.to_string().contains("64 MiB"), "{e}");
    }

    #[test]
    fn a_file_too_short_for_a_zip_is_refused() {
        for bytes in [&b""[..], b"PK\x05\x06", &[0; 21]] {
            assert!(matches!(open(bytes), Err(Error::Invalid(_))));
        }
    }

    #[test]
    fn a_zip64_file_reads_and_its_wrong_numbers_are_refused() {
        let entries: [(&str, &[u8]); 2] = [("a.txt", b"some text"), ("b.png", &PNG)];
        let read = |bytes: &[u8]| {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("a.zip");
            std::fs::write(&path, bytes).unwrap();
            let zip = zip::Archive::open(&path)?;
            Ok::<_, Error>((zip.read("a.txt")?, zip.read("b.png")?))
        };
        let bytes = fixture::archive(&entries, true);
        assert_eq!(read(&bytes).unwrap(), (b"some text".to_vec(), PNG.to_vec()));
        let record = find(&bytes, &0x0606_4b50u32.to_le_bytes());
        let central = find(&bytes, &0x0201_4b50u32.to_le_bytes());
        // The entry count, the directory's size and place, the record's own place, the first
        // entry's size, compressed size and place, each as large as it gets; and the extra
        // field's own length.
        let extra = central + 46 + "a.txt".len();
        let mut wrong: Vec<usize> = [32, 40, 48, 64].map(|n| record + n).to_vec();
        wrong.extend([4, 12, 20].map(|n| extra + n));
        for at in wrong {
            let mut bytes = bytes.clone();
            bytes[at..at + 8].fill(0xff);
            assert!(read(&bytes).is_err(), "byte {at}");
        }
        for (at, value) in [(extra + 2, 8), (extra, 7), (record, 0), (record + 56, 0)] {
            let mut bytes = bytes.clone();
            bytes[at] = value;
            assert!(matches!(read(&bytes), Err(Error::Invalid(_))), "byte {at}");
        }
    }

    #[test]
    fn an_epub2_ncx_gives_the_toc_and_linear_no_is_skipped() {
        let manifest = r#"<item id="ncx" href="toc.ncx" media-type="application/x-dtbncx+xml"/>
<item id="a" href="a.html" media-type="application/xhtml+xml"/>
<item id="n" href="notes.html" media-type="application/xhtml+xml"/>"#;
        let spine = r#" toc="ncx"><itemref idref="a"/><itemref idref="n" linear="no"/>"#;
        let ncx = r#"<?xml version="1.0"?><ncx xmlns="http://www.daisy.org/z3986/2005/ncx/">
<navMap><navPoint id="p1"><navLabel><text>Part&nbsp;One &amp; more</text></navLabel>
<content src="a.html"/><navPoint id="p2"><navLabel><text>Section</text></navLabel>
<content src="a.html#s%201"/></navPoint></navPoint></navMap></ncx>"#;
        let page = xhtml("<p>a</p>");
        let bytes = epub(
            &package("<dc:title>Old</dc:title>", manifest, spine),
            &[
                ("toc.ncx", ncx.as_bytes()),
                ("a.html", page.as_bytes()),
                ("notes.html", page.as_bytes()),
            ],
        );
        let book = open(&bytes).unwrap();
        assert_eq!(book.spine, ["OEBPS/a.html"]);
        let toc: Vec<_> = (book.toc.iter())
            .map(|t| (t.depth, t.label.as_str(), t.fragment.as_deref()))
            .collect();
        assert_eq!(
            toc,
            [(0, "Part One & more", None), (1, "Section", Some("s 1"))]
        );
    }

    #[test]
    fn an_obfuscated_font_is_read_past_and_an_encrypted_chapter_refused() {
        let manifest = r#"<item id="a" href="a.html" media-type="application/xhtml+xml"/>
<item id="f" href="font.otf" media-type="font/otf"/>"#;
        let spine = r#"><itemref idref="a"/>"#;
        let encryption = |algorithm: &str, uri: &str| {
            format!(
                r#"<encryption xmlns="urn:oasis:names:tc:opendocument:xmlns:container"
xmlns:enc="http://www.w3.org/2001/04/xmlenc#"><enc:EncryptedData>
<enc:EncryptionMethod Algorithm="{algorithm}"/>
<enc:CipherData><enc:CipherReference URI="{uri}"/></enc:CipherData>
</enc:EncryptedData></encryption>"#
            )
        };
        let page = xhtml("<p>a</p>");
        let with = |xml: &str| {
            epub(
                &package("", manifest, spine),
                &[
                    ("META-INF/encryption.xml", xml.as_bytes()),
                    ("a.html", page.as_bytes()),
                    ("font.otf", b"font"),
                ],
            )
        };
        let font = encryption("http://www.idpf.org/2008/embedding", "OEBPS/font.otf");
        assert!(open(&with(&font)).is_ok());
        let drm = encryption(
            "http://www.w3.org/2001/04/xmlenc#aes128-cbc",
            "OEBPS/a.html",
        );
        let e = open(&with(&drm)).err().unwrap();
        assert!(e.to_string().contains("DRM"), "{e}");
    }
}
