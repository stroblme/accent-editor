//! Ebooks written for the tests and the drills: a zip writer of entries stored or deflated, and a
//! small book holding what the reader has to get right.

use super::zip::crc32;

/// A 1×1 PNG, the book's pictures.
pub const PNG: [u8; 69] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x38, 0xa1, 0xa1, 0x01,
    0x00, 0x02, 0xd4, 0x01, 0x19, 0x05, 0x50, 0x8f, 0xa4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e,
    0x44, 0xae, 0x42, 0x60, 0x82,
];

/// A zip of `entries`, each deflated unless it is the `mimetype` or a picture, as books store
/// them.
pub fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    archive(entries, false)
}

/// [`zip`]'s, or in ZIP64 (`wide`) with every size and offset in its 64-bit records.
pub fn archive(entries: &[(&str, &[u8])], wide: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, bytes) in entries {
        let stored = *name == "mimetype" || crate::markdown::is_image(name);
        let data = match stored {
            true => bytes.to_vec(),
            false => miniz_oxide::deflate::compress_to_vec(bytes, 6),
        };
        let method: u16 = if stored { 0 } else { 8 };
        let offset = out.len();
        let mut extra = Vec::new();
        if wide {
            extra.extend_from_slice(&[1, 0, 24, 0]);
            for n in [bytes.len(), data.len(), offset] {
                extra.extend_from_slice(&(n as u64).to_le_bytes());
            }
        }
        let number = |n: usize| (if wide { u32::MAX } else { n as u32 }).to_le_bytes();
        let fields = |out: &mut Vec<u8>, extra: &[u8]| {
            out.extend_from_slice(&20u16.to_le_bytes()); // version needed
            out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0; 4]); // time, date
            out.extend_from_slice(&crc32(bytes).to_le_bytes());
            out.extend_from_slice(&number(data.len()));
            out.extend_from_slice(&number(bytes.len()));
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        };
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        fields(&mut out, &[]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&data);
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        fields(&mut central, &extra);
        central.extend_from_slice(&[0; 6]); // comment, disk, internal attributes
        central.extend_from_slice(&[0; 4]); // external attributes
        central.extend_from_slice(&number(offset));
        central.extend_from_slice(name.as_bytes());
        central.extend_from_slice(&extra);
    }
    let (at, size) = (out.len(), central.len());
    out.extend_from_slice(&central);
    if wide {
        let end = out.len() as u64;
        out.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        out.extend_from_slice(&44u64.to_le_bytes()); // what follows of this record
        out.extend_from_slice(&[45, 0, 45, 0]); // versions made by and needed
        out.extend_from_slice(&[0; 8]); // disks
        for n in [entries.len(), entries.len(), size, at] {
            out.extend_from_slice(&(n as u64).to_le_bytes());
        }
        out.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]); // its disk
        out.extend_from_slice(&end.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes()); // disks in all
    }
    let number = |n: usize| (if wide { u32::MAX } else { n as u32 }).to_le_bytes();
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // disks
    let count = (if wide { u16::MAX } else { entries.len() as u16 }).to_le_bytes();
    out.extend_from_slice(&count);
    out.extend_from_slice(&count);
    out.extend_from_slice(&number(size));
    out.extend_from_slice(&number(at));
    out.extend_from_slice(&0u16.to_le_bytes()); // comment
    out
}

/// An EPUB of the package document `opf` at `OEBPS/content.opf` and `files` under `OEBPS/`.
pub fn epub(opf: &str, files: &[(&str, &[u8])]) -> Vec<u8> {
    let container = r#"<?xml version="1.0"?>
<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container">
  <rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles>
</container>"#;
    let named: Vec<(String, &[u8])> = (files.iter())
        .map(|(name, bytes)| match name.starts_with("META-INF/") {
            true => (name.to_string(), *bytes),
            false => (format!("OEBPS/{name}"), *bytes),
        })
        .collect();
    let mut entries: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/epub+zip"),
        ("META-INF/container.xml", container.as_bytes()),
        ("OEBPS/content.opf", opf.as_bytes()),
    ];
    entries.extend(named.iter().map(|(n, b)| (n.as_str(), *b)));
    zip(&entries)
}

/// An XHTML document whose body is `body`.
pub fn xhtml(body: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops">
<head><title>Page</title></head>
<body>{body}</body>
</html>"#
    )
}

/// A package document: its metadata, manifest items and spine itemrefs written out as given.
pub fn package(metadata: &str, manifest: &str, spine: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id">
<metadata xmlns:dc="http://purl.org/dc/elements/1.1/">{metadata}</metadata>
<manifest>{manifest}</manifest>
<spine{spine}</spine>
</package>"#
    )
}

/// The drills' and tests' book, "A Tale &amp; Two": a cover page that is an SVG wrapper, two
/// chapters both called CHAPTER I, a chapter of bare paragraphs that only the table of contents
/// names and that ends on a drawing holding one of the pictures, two pictures of one name in two
/// folders, a footnote whose text is in a document out of the reading order, a link that only
/// looks like one's mark, and links between them all.
pub fn book() -> Vec<u8> {
    let metadata = r#"<dc:title>A Tale &amp; Two</dc:title><dc:creator>Ann Author</dc:creator>
<dc:creator>Bo Writer</dc:creator><meta name="cover" content="cover-img"/>"#;
    let manifest = r#"
<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/>
<item id="cover" href="cover.xhtml" media-type="application/xhtml+xml"/>
<item id="one" href="text/one.xhtml" media-type="application/xhtml+xml"/>
<item id="two" href="text/two.xhtml" media-type="application/xhtml+xml"/>
<item id="three" href="text/three%20b.xhtml" media-type="application/xhtml+xml"/>
<item id="notes" href="text/notes.xhtml" media-type="application/xhtml+xml"/>
<item id="cover-img" href="images/cover.png" media-type="image/png" properties="cover-image"/>
<item id="a" href="images/a/img.png" media-type="image/png"/>
<item id="b" href="images/b/img.png" media-type="image/png"/>"#;
    let spine = r#" toc="ncx"><itemref idref="cover"/><itemref idref="one"/>
<itemref idref="two"/><itemref idref="three"/><itemref idref="notes" linear="no"/>"#;
    let nav = xhtml(
        r#"<nav epub:type="toc"><ol>
<li><a href="text/one.xhtml">Book One &amp; All</a><ol>
<li><a href="text/two.xhtml#c1">The <em>second</em> CHAPTER I</a></li></ol></li>
<li><a href="text/three%20b.xhtml">Interlude</a></li></ol></nav>"#,
    );
    let cover = xhtml(
        r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
<image xlink:href="images/cover.png"/></svg>"#,
    );
    let one = xhtml(
        r#"<h1>CHAPTER I</h1>
<p>It begins <a href="two.xhtml#c1">there</a>, as <a href="https://example.org/">the web</a>
says<a href="three%20b.xhtml#fn1">1</a>.</p>
<p><img src="../images/a/img.png" alt="first"/></p>"#,
    );
    let two = xhtml(
        r#"<div class="chapter" id="part2"><h2><a id="c1"></a>CHAPTER I</h2>
<p>Again, back to <a href="one.xhtml">the start</a> and on to <a href="three%20b.xhtml">the
interlude</a>.</p><p><img src="../images/b/img.png" alt="second"/></p></div>"#,
    );
    // Longer than a window, so a place in it can be scrolled to and put back.
    let more = "<p>The interlude goes on.</p>".repeat(40);
    let three = xhtml(&format!(
        r#"<p>Plain words only<a id="r1" href="notes.xhtml#n1" epub:type="noteref">1</a>.</p>
<p id="fn1">1. A note.</p>{more}
<div><svg xmlns="http://www.w3.org/2000/svg" width="100%" viewBox="0 0 40 20">
<title>Two squares</title><script>run()</script><rect width="20" height="20" fill="teal"/>
<image xlink:href="../images/a/img.png" x="20" width="20" height="20"/></svg></div>"#
    ));
    let notes = xhtml(
        r#"<section epub:type="endnotes"><h2>Notes</h2><ol><li id="n1"><p>The end note.
<a href="three%20b.xhtml#r1" epub:type="backlink">↩</a></p></li></ol></section>"#,
    );
    epub(
        &package(metadata, manifest, spine),
        &[
            ("nav.xhtml", nav.as_bytes()),
            ("cover.xhtml", cover.as_bytes()),
            ("text/one.xhtml", one.as_bytes()),
            ("text/two.xhtml", two.as_bytes()),
            ("text/three b.xhtml", three.as_bytes()),
            ("text/notes.xhtml", notes.as_bytes()),
            ("images/cover.png", &PNG),
            ("images/a/img.png", &PNG),
            ("images/b/img.png", &PNG),
        ],
    )
}

/// "A Plain Shelf", a book as page-layout programs export one, without a heading element in it: a
/// contents page of paragraphs, a chapter's title a paragraph in a document of its own, and the
/// chapter's text in the next, a verse and a letter among it, all their looks in classes.
pub fn styled() -> Vec<u8> {
    let sheet = "/* Set once for the whole book. */ p { margin: 0; text-indent: 1.2em }\n\
        p.entry { text-align: center }\n.label { font-size: 1.8em; font-weight: 700; \
        text-transform: uppercase }\n.motto { margin-left: 2em; font-style: italic }\n\
        .whence { font-size: 75%; font-variant: small-caps; text-align: right }\n\
        .upright { font-style: normal }\n.scene { margin: 1.5em 0 0 }\n\
        .loud { text-transform: uppercase }\n.key { font-weight: 600 }\n\
        div.verse, .letter, .rhyme { margin: 1em 5% 1em 2em }\ndiv.verse p { text-indent: 0 }\n\
        .verse > p.in { margin-left: 1em }\ndiv p.next { margin-top: 1em }\n\
        .rhyme > span { padding-left: 3em; text-indent: -3em }\n.rhyme .far { margin-left: 2em }";
    let page = |body: &str| {
        let linked = "<head><link rel=\"stylesheet\" href=\"looks.css\"/></head><body>";
        xhtml(body).replacen("<body>", linked, 1)
    };
    let contents = page(
        r##"<p id="top" class="label">What Is Here</p>
<p class="entry"><a href="first.xhtml#t1">1. The First Shelf</a></p>
<p class="entry"><a href="first-text.xhtml#lamp">The lamp</a></p>
<p class="entry"><a href="second.xhtml#gone">2. The Second Shelf</a></p>"##,
    );
    let first = page(
        r#"<div><p id="p1" class="label"><a id="t1"></a><span>1. The</span> <span>FIRST Shelf</span></p>
<p class="motto">Dust settles on the <span class="upright">patient</span>.</p>
<p class="whence">A Housekeeper</p></div>"#,
    );
    let first_text = page(
        r##"<p><span class="loud">Nobody had</span> opened the cupboard since the spring.</p>
<p>It <span class="key">stuck</span>, and it stayed shut.</p>
<p class="scene" id="lamp">The lamp burned low, <a href="#lamp">as it would</a>.</p>
<div class="verse"><p>A moth went round the lamp,</p>
<p class="in">and round,</p>
<p>and one <em>came after</em>.</p>
<p class="next in">Neither was found.</p></div>
<div class="letter"><p>Dear keeper, the jars are yours.</p>
<p>Leave the lamp.</p></div>
<p class="rhyme"><span>One jar is plum,</span><br/>
<span class="far">two are none.</span></p>
<p>She did not leave it.</p>"##,
    );
    let second = page(
        r#"<p class="label">2 The Second Shelf</p>
<p>It held jars, <a href="contents.xhtml#top">as said</a>.</p>
<p class="entry"><svg xmlns="http://www.w3.org/2000/svg" width="300" height="3000">
<title>A ladder</title><rect width="300" height="3000" fill="tan"/></svg></p>"#,
    );
    let nav = xhtml(
        r#"<nav epub:type="toc"><ol><li><a href="contents.xhtml">What is here</a></li>
<li><a href="first.xhtml#p1">1 – The First Shelf</a></li>
<li><a href="second.xhtml">2 – The Second Shelf</a></li></ol></nav>"#,
    );
    let docs = [
        ("contents.xhtml", contents),
        ("first.xhtml", first),
        ("first-text.xhtml", first_text),
        ("second.xhtml", second),
        ("nav.xhtml", nav),
    ];
    let mut manifest = String::new();
    let mut spine = String::from(">");
    for (name, _) in &docs {
        let (id, nav) = match name.strip_suffix(".xhtml") {
            Some("nav") => ("nav", r#" properties="nav""#),
            id => (id.unwrap_or(name), ""),
        };
        manifest.push_str(&format!(
            r#"<item id="{id}" href="{name}" media-type="application/xhtml+xml"{nav}/>"#
        ));
        if nav.is_empty() {
            spine.push_str(&format!(r#"<itemref idref="{id}"/>"#));
        }
    }
    let opf = package("<dc:title>A Plain Shelf</dc:title>", &manifest, &spine);
    let mut files: Vec<(&str, &[u8])> = docs.iter().map(|(n, d)| (*n, d.as_bytes())).collect();
    files.push(("looks.css", sheet.as_bytes()));
    epub(&opf, &files)
}

/// A book of `chapters` chapters of about 8 KB of prose each, War and Peace's shape: what the
/// drills time a large book's render on.
pub fn large(chapters: usize) -> Vec<u8> {
    let words = [
        "the", "prince", "said", "and", "with", "a", "smile", "Moscow", "evening", "letter",
        "anna", "pavlovna", "war", "of", "to", "her", "drawing", "room", "it", "was",
    ];
    let mut manifest = String::new();
    let mut spine = String::from(">");
    let mut docs = Vec::new();
    for c in 0..chapters {
        let mut body = format!("<h2>CHAPTER {}</h2>", c % 30 + 1);
        for p in 0..24 {
            body.push_str("<p>");
            for w in 0..60 {
                body.push_str(words[(c * 7 + p * 13 + w * 3) % words.len()]);
                body.push(' ');
            }
            body.push_str("end.</p>");
        }
        manifest.push_str(&format!(
            r#"<item id="c{c}" href="c{c}.xhtml" media-type="application/xhtml+xml"/>"#
        ));
        spine.push_str(&format!(r#"<itemref idref="c{c}"/>"#));
        docs.push((format!("c{c}.xhtml"), xhtml(&body)));
    }
    let opf = package("<dc:title>A Long Book</dc:title>", &manifest, &spine);
    let files: Vec<(&str, &[u8])> = (docs.iter())
        .map(|(n, d)| (n.as_str(), d.as_bytes()))
        .collect();
    epub(&opf, &files)
}
