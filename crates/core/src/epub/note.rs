//! An ebook as one note: its spine documents written as Markdown one after another, its pictures
//! linked from a folder beside the note, and its links between chapters pointed at the headings
//! they land on, by the slugs the preview scrolls to (`markdown::slugs`).
//!
//! Its footnotes are found first, over all its documents ([`footnotes`]). Each document is then
//! written twice. The first pass finds the heading each id is on or stands under, and the second
//! writes a link to one as a placeholder. Once the whole note is written its headings have their
//! slugs, and each placeholder becomes the slug of its heading.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::style::{self, Sheet};
use super::svg::{self, Drawing};
use super::{Epub, MAX_XHTML, footnotes, fragment, href_path};
use crate::markdown::{self, Anchors, Page, link_destination, slugs};
use crate::path::{basename, parent_dir};
use crate::{Error, Result};

/// How the note is written.
pub struct Options {
    /// The folder beside the note its pictures go in, by its name, which their links start with.
    pub pictures: String,
    /// What the front matter's `source:` says of a note of its own, a link to the ebook. `None`
    /// is the note a book is read as, without front matter and with what of the book's styling
    /// Markdown has no syntax for as HTML.
    pub source: Option<String>,
}

/// The note, and each picture it links to, in the order they are first met.
pub struct Converted {
    pub text: String,
    pub pictures: Vec<Picture>,
}

/// A picture a note links to by its name in the note's folder. [`Epub::picture`] gives its bytes.
#[derive(Debug)]
pub struct Picture {
    pub name: String,
    source: Source,
}

#[derive(Debug, PartialEq, Eq, Hash)]
enum Source {
    /// A picture of the book, by its path in the zip.
    Entry(String),
    /// A drawing of a page, as `svg::read` gives it.
    Drawing(String),
}

/// What a link's placeholder is written as before the slugs are known: `epub:<n>` in a link's
/// parentheses, `n` indexing the headings linked to.
const PLACEHOLDER: &str = "epub:";

/// A picture's path as its link writes it, `%` and `#` escaped, which a link would read as an
/// escape and as the start of an anchor (`C# 100%.epub`'s folder).
fn link_path(path: &str) -> String {
    path.replace('%', "%25").replace('#', "%23")
}

/// The name a picture at `at` in the zip is written under: its file name, where that is a
/// picture's and no hidden or empty name, so a book can write nothing but pictures into its
/// folder, and nowhere but into it.
fn picture_name(at: &str) -> Option<&str> {
    let name = basename(at).rsplit('\\').next().unwrap_or_default();
    (!name.is_empty() && !name.starts_with('.') && markdown::is_image(name)).then_some(name)
}

/// The pictures a note links to, each named once.
struct Pictures<'a> {
    book: &'a Epub,
    /// The folder they go in, as their links start.
    folder: &'a str,
    /// Each one's name, and how many were met before it.
    names: RefCell<HashMap<Source, (usize, String)>>,
    taken: RefCell<HashSet<String>>,
}

impl Pictures<'_> {
    /// The link to the picture at `at` in the zip, where it is one.
    fn entry(&self, at: &str) -> Option<String> {
        let name = picture_name(at).filter(|_| self.book.is_image(at))?;
        Some(self.link(Source::Entry(at.to_string()), name))
    }

    /// The link to the drawing `xml` of a page in the folder `dir`, and what describes it.
    fn drawing(&self, dir: &str, xml: &str) -> Option<(String, String)> {
        let picture = |address: &str| {
            Some(href_path(dir, address))
                .filter(|at| self.book.is_image(at) && picture_name(at).is_some())
        };
        let (drawing, mut alt) = svg::read(xml, &picture)?;
        let link = match drawing {
            Drawing::Picture(at) => {
                if alt.is_empty() && self.book.cover.as_ref() == Some(&at) {
                    alt = "Cover".into();
                }
                self.entry(&at)?
            }
            Drawing::Svg(svg) => self.link(Source::Drawing(svg), "figure.svg"),
        };
        Some((link, alt))
    }

    /// The link to `source`, called `name` or the first free name after it.
    fn link(&self, source: Source, name: &str) -> String {
        let mut names = self.names.borrow_mut();
        let met = names.len();
        let (_, name) = names.entry(source).or_insert_with(|| {
            let mut taken = self.taken.borrow_mut();
            let name = crate::attachment::free_path("", name, |name| taken.contains(name));
            taken.insert(name.clone());
            (met, name)
        });
        link_path(&format!("{}/{name}", self.folder))
    }

    fn list(self) -> Vec<Picture> {
        let mut list: Vec<_> = self.names.into_inner().into_iter().collect();
        list.sort_by_key(|(_, (met, _))| *met);
        (list.into_iter())
            .map(|(source, (_, name))| Picture { name, source })
            .collect()
    }
}

impl Epub {
    /// The bytes of a picture a note of this book links to.
    pub fn picture(&self, picture: &Picture) -> Result<Vec<u8>> {
        match &picture.source {
            Source::Entry(at) => self.read(at),
            Source::Drawing(svg) => Ok(svg::embedded(svg, &|at| self.read(at)).into_bytes()),
        }
    }

    /// The book as one note, as [`Options`] says, `stop` asked between documents.
    pub fn to_note(&self, options: &Options, stop: &dyn Fn() -> bool) -> Result<Converted> {
        let mut pages = Vec::with_capacity(self.spine.len());
        let mut total = 0;
        // Each stylesheet once, since the documents of a book share them.
        let (mut sheets, mut css) = (HashMap::new(), 0);
        let mut page = |at: &str, bytes: &[u8]| {
            let html = String::from_utf8_lossy(bytes);
            let sheets = style::sheets(&html, |address| {
                let path = href_path(parent_dir(at), address);
                let read = |path: &String| {
                    let bytes = self.read(path).ok()?;
                    css += bytes.len();
                    (css <= style::MAX_CSS)
                        .then(|| Rc::new(Sheet::read(&String::from_utf8_lossy(&bytes))))
                };
                sheets.entry(path).or_insert_with_key(read).clone()
            });
            Page::read(&html, &|name, attrs, open| {
                style::declared(&sheets, name, attrs, open)
            })
        };
        for at in &self.spine {
            if stop() {
                return Err(Error::Cancelled);
            }
            let bytes = self.read(at)?;
            total += bytes.len() as u64;
            if total > MAX_XHTML {
                return Err(Error::Invalid(
                    "the book's text is larger than 64 MiB".into(),
                ));
            }
            pages.push(page(at, &bytes));
        }
        let mut docs: Vec<&str> = self.spine.iter().map(String::as_str).collect();
        // A document of notes that cannot be read is notes missing, not a book that cannot be.
        for at in &self.asides {
            if let Ok(bytes) = self.read(at)
                && total + bytes.len() as u64 <= MAX_XHTML
            {
                total += bytes.len() as u64;
                pages.push(page(at, &bytes));
                docs.push(at);
            }
        }
        let places: HashMap<&str, usize> =
            docs.iter().enumerate().map(|(i, at)| (*at, i)).collect();
        // The path in the zip an address in the document `i` leads to.
        let path = |i: usize, address: &str| match address.starts_with('#') {
            true => docs[i].to_string(),
            false => href_path(parent_dir(docs[i]), address),
        };
        let usual = (options.source.is_none()).then(|| style::usual(&pages));
        // A title set as a paragraph is found by the table of contents, which says it too.
        for (at, page) in self.spine.iter().zip(&mut pages) {
            (self.toc.iter().filter(|t| t.path == *at))
                .any(|t| page.title((t.depth + 1).min(6), &t.label));
        }
        let notes = footnotes::number(&mut pages, self.spine.len(), &|i, address| {
            Some((*places.get(path(i, address).as_str())?, fragment(address)?))
        });
        pages.truncate(self.spine.len());
        let pictures = Pictures {
            book: self,
            folder: &options.pictures,
            names: RefCell::default(),
            taken: RefCell::default(),
        };
        // First pass: the heading each document's ids lead to, a table of contents' label giving
        // a heading to a document it names that has none.
        let mut anchors: Vec<Anchors> = Vec::with_capacity(pages.len());
        let mut titled: Vec<Option<String>> = vec![None; pages.len()];
        for (i, page) in pages.iter().enumerate() {
            if stop() {
                return Err(Error::Cancelled);
            }
            let dir = parent_dir(&self.spine[i]);
            let (_, mut found) = page.write(&markdown::Book {
                resolve: &|address| pictures.entry(&href_path(dir, address)),
                drawing: &|xml| pictures.drawing(dir, xml),
                usual,
            });
            if found.headings == 0
                && let Some(entry) = self.toc.iter().find(|t| t.path == self.spine[i])
            {
                titled[i] = Some(markdown::heading((entry.depth + 1).min(6), &entry.label));
                found.headings = 1;
            }
            anchors.push(found);
        }
        // Second pass, links to a heading written as placeholders.
        let targets: RefCell<Vec<(usize, usize)>> = RefCell::default();
        let link = |i: usize, address: &str| -> Option<String> {
            let at = path(i, address);
            if let Some(path) = pictures.entry(&at) {
                return Some(path);
            }
            let doc = *places
                .get(at.as_str())
                .filter(|&&doc| doc < anchors.len())?;
            // A document with no heading goes on under the last one before it.
            let target = match &anchors[doc] {
                found if found.headings > 0 => {
                    let on = fragment(address).and_then(|id| found.at.get(&id));
                    (doc, on.copied().unwrap_or(0))
                }
                _ => {
                    let doc = (0..doc).rev().find(|&doc| anchors[doc].headings > 0)?;
                    (doc, anchors[doc].headings - 1)
                }
            };
            let mut targets = targets.borrow_mut();
            targets.push(target);
            Some(format!("{PLACEHOLDER}{}", targets.len() - 1))
        };
        let write = |i: usize, page: &Page| {
            let (text, _) = page.write(&markdown::Book {
                resolve: &|address| link(i, address),
                drawing: &|xml| pictures.drawing(parent_dir(docs[i]), xml),
                usual,
            });
            text
        };
        let mut body = String::new();
        let mut starts = Vec::with_capacity(pages.len());
        for (i, page) in pages.iter().enumerate() {
            if stop() {
                return Err(Error::Cancelled);
            }
            let mut text = write(i, page);
            // The notes of a document that is no chapter, after the chapter that marks them.
            for aside in notes.iter().filter(|aside| aside.chapter == i) {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(&write(aside.page, &aside.note));
            }
            let text = match &titled[i] {
                Some(heading) if text.is_empty() => heading.clone(),
                Some(heading) => format!("{heading}\n\n{}", text.trim_start_matches("<br>\n\n")),
                // The first page's text, or that of a title with a page of its own.
                None if (body.rsplit("\n\n").next())
                    .is_none_or(|b| b.is_empty() || b.starts_with('#')) =>
                {
                    text.trim_start_matches("<br>\n\n").to_string()
                }
                None => text,
            };
            starts.push(body.len() + usize::from(!body.is_empty() && !text.is_empty()) * 2);
            if !text.is_empty() {
                if !body.is_empty() {
                    body.push_str("\n\n");
                }
                body.push_str(&text);
            }
        }
        let body = resolve_links(&body, &starts, &anchors, &targets.into_inner());
        let mut head = String::new();
        if let Some(source) = &options.source {
            head.push_str(&self.front_matter(source));
        }
        // A cover no page shows leads the note.
        let shown =
            |cover: &String| (pictures.names.borrow()).contains_key(&Source::Entry(cover.clone()));
        if let Some(cover) = self.cover.as_ref().filter(|c| !shown(c))
            && let Some(path) = pictures.entry(cover)
        {
            head.push_str(&format!("![Cover]({})\n\n", link_destination(&path)));
        }
        Ok(Converted {
            text: format!("{head}{body}\n"),
            pictures: pictures.list(),
        })
    }

    /// The front matter of a converted book: its title, its authors and `source`.
    fn front_matter(&self, source: &str) -> String {
        // A YAML double-quoted scalar is a JSON string.
        let quote = |s: &str| serde_json::to_string(s).expect("a string serializes");
        let mut out = String::from("---\n");
        if let Some(title) = &self.title {
            out.push_str(&format!("title: {}\n", quote(title)));
        }
        match self.authors.as_slice() {
            [] => {}
            [one] => out.push_str(&format!("author: {}\n", quote(one))),
            many => {
                let list: Vec<String> = many.iter().map(|a| quote(a)).collect();
                out.push_str(&format!("author: [{}]\n", list.join(", ")));
            }
        }
        out.push_str(&format!("source: {}\n---\n\n", quote(source)));
        out
    }
}

/// `body` with each placeholder link pointed at its heading's slug. The `k`-th heading of document
/// `d` is the `k`-th the note's own analysis finds from `starts[d]` on; where that analysis finds
/// another count than the first pass did, every link into the document goes to its first heading,
/// or to the last one before it.
fn resolve_links(
    body: &str,
    starts: &[usize],
    anchors: &[Anchors],
    targets: &[(usize, usize)],
) -> String {
    if targets.is_empty() {
        return body.to_string();
    }
    let headings = markdown::analyze(body).headings;
    let slugs = slugs(headings.iter().map(|h| h.text.as_str()));
    let first_from = |at: usize| headings.partition_point(|h| h.range.start < at);
    let slug_of = |&(doc, k): &(usize, usize)| -> String {
        let (from, to) = (
            first_from(starts[doc]),
            (starts.get(doc + 1)).map_or(headings.len(), |&s| first_from(s)),
        );
        let at = match to - from == anchors[doc].headings {
            true => from + k,
            false => {
                tracing::debug!(
                    doc,
                    found = to - from,
                    written = anchors[doc].headings,
                    "ebook headings miscounted"
                );
                match from < to {
                    true => from,
                    false => from.saturating_sub(1),
                }
            }
        };
        slugs.get(at).map_or(String::new(), |s| format!("#{s}"))
    };
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    let open = format!("]({PLACEHOLDER}");
    while let Some(at) = rest.find(&open) {
        let after = &rest[at + open.len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let target = after[..digits]
            .parse::<usize>()
            .ok()
            .filter(|_| after[digits..].starts_with(')'));
        match target.and_then(|n| targets.get(n)) {
            Some(target) => {
                out.push_str(&rest[..at + 2]);
                let slug = slug_of(target);
                out.push_str(if slug.is_empty() { "#" } else { &slug });
                rest = &after[digits..];
            }
            None => {
                out.push_str(&rest[..at + open.len()]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::super::fixture::{book, styled};
    use super::*;

    fn converted(source: Option<&str>) -> Converted {
        note(&book(), source)
    }

    fn note(book: &[u8], source: Option<&str>) -> Converted {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        std::fs::write(&path, book).unwrap();
        let options = Options {
            pictures: "book".into(),
            source: source.map(str::to_string),
        };
        Epub::open(&path)
            .unwrap()
            .to_note(&options, &|| false)
            .unwrap()
    }

    #[test]
    fn a_book_is_one_note_with_its_links_on_slugs_and_its_pictures_named_once() {
        let note = converted(None);
        let text = &note.text;
        assert!(!text.contains(PLACEHOLDER), "{text}");
        // The SVG wrapper page is the picture it wraps.
        assert!(
            text.starts_with("![Cover](book/cover.png)\n\n# CHAPTER I\n\n"),
            "{text}"
        );
        assert_eq!(text.matches("cover.png").count(), 1, "{text}");
        // The second CHAPTER I by its slug, a web link as it is, and a link that only looks like
        // a footnote's mark at the heading its paragraph stands under.
        assert!(
            text.contains(
                "It begins [there](#chapter-i-1), as [the web](https://example.org/) \
                 says[1](#interlude)."
            ),
            "{text}"
        );
        // A whole document's link lands on its first heading, a table of contents' label
        // where it had none.
        assert!(
            text.contains("back to [the start](#chapter-i) and on to [the interlude](#interlude)."),
            "{text}"
        );
        assert!(text.contains("## CHAPTER I\n\n"), "{text}");
        assert!(
            text.contains("\n\n# Interlude\n\nPlain words only[^1].\n\n1\\. A note.\n"),
            "{text}"
        );
        assert!(text.contains("![first](book/img.png)"), "{text}");
        assert!(text.contains("![second](<book/img 1.png>)"), "{text}");
        // The drawing is a picture of its own, the book's picture it shows inside it, and the
        // footnote stands after the chapter that marks it, its document being no chapter.
        assert!(
            text.ends_with("\n\n![Two squares](book/figure.svg)\n\n[^1]: The end note.\n"),
            "{text}"
        );
        let pictures: Vec<_> = (note.pictures.iter())
            .map(|p| (p.name.as_str(), &p.source))
            .collect();
        let entry = |at: &str| Source::Entry(at.to_string());
        assert_eq!(
            pictures,
            [
                ("cover.png", &entry("OEBPS/images/cover.png")),
                ("img.png", &entry("OEBPS/images/a/img.png")),
                ("img 1.png", &entry("OEBPS/images/b/img.png")),
                ("figure.svg", &note.pictures[3].source),
            ]
        );
    }

    /// A title set as a paragraph is the chapter's heading, said once, and a link leads to the
    /// heading its place stands under: in a document that has none the last one before it, and at
    /// an id nothing has the document's first. What the classes say is on the page the book is
    /// read on, a verse's lines and a letter as far in as they stand, where a note of its own
    /// keeps the italic, the bold and the capitals.
    #[test]
    fn a_book_of_styled_paragraphs_has_its_titles_its_links_and_its_looks() {
        let entry = |md: &str| {
            format!("<span style=\"display: block; text-align: center\">{md}</span>\n\n")
        };
        let entries = [
            "[1\\. The First Shelf](#1-the-first-shelf)",
            "[The lamp](#1-the-first-shelf)",
            "[2\\. The Second Shelf](#2-the-second-shelf)",
        ];
        let line = |inset: usize, md: &str| {
            format!(
                "<span style=\"display: block; margin-left: {inset}em; text-indent: 0\">{md}</span>"
            )
        };
        let verse = [
            line(2, "A moth went round the lamp,"),
            line(3, "and round,"),
            line(2, "and one *came after.*"),
        ];
        let rhyme = [line(2, "One jar is plum,"), line(4, "two are none.")];
        let set_in =
            |md: &str| format!("<span style=\"display: block; margin-left: 2em\">{md}</span>\n\n");
        let poems = [
            format!("{}\n\n<br>\n\n", verse.join("\n")),
            format!("{}\n\n<br>\n\n", line(3, "Neither was found.")),
            set_in("Dear keeper, the jars are yours."),
            set_in("Leave the lamp."),
            format!("<br>\n\n{}\n\n<br>\n\n", rhyme.join("\n")),
        ];
        let read = format!(
            "# What Is Here\n\n{}\
             # 1\\. The FIRST Shelf\n\n\
             {}\
             <span style=\"display: block; text-align: right\">\
             <span style=\"font-variant: small-caps\"><small>A Housekeeper</small></span></span>\n\n\
             <br>\n\n\
             NOBODY HAD opened the cupboard since the spring.\n\n\
             It **stuck**, and it stayed shut.\n\n\
             <br>\n\n\
             The lamp burned low, [as it would](#1-the-first-shelf).\n\n\
             <br>\n\n{}\
             She did not leave it.\n\n\
             # 2 The Second Shelf\n\n\
             It held jars, [as said](#what-is-here).\n\n{}\n",
            entries.map(entry).concat(),
            set_in("*Dust settles on the* patient."),
            poems.concat(),
            entry("![A ladder](book/figure.svg)").trim_end()
        );
        assert_eq!(note(&styled(), None).text, read);
        let own = note(&styled(), Some("[[book.epub]]")).text;
        let own = own.split_once("---\n\n").unwrap().1;
        let plain = format!(
            "# What Is Here\n\n{}\n\n\
             # 1\\. The FIRST Shelf\n\n\
             *Dust settles on the* patient.\n\n\
             A Housekeeper\n\n\
             NOBODY HAD opened the cupboard since the spring.\n\n\
             It **stuck**, and it stayed shut.\n\n\
             The lamp burned low, [as it would](#1-the-first-shelf).\n\n\
             A moth went round the lamp,\n\nand round,\n\nand one *came after.*\n\n\
             Neither was found.\n\nDear keeper, the jars are yours.\n\nLeave the lamp.\n\n\
             One jar is plum,\\\ntwo are none.\n\nShe did not leave it.\n\n\
             # 2 The Second Shelf\n\n\
             It held jars, [as said](#what-is-here).\n\n\
             ![A ladder](book/figure.svg)\n",
            entries.join("\n\n")
        );
        assert_eq!(own, plain);
    }

    #[test]
    fn a_converted_book_has_front_matter() {
        let note = converted(Some("[[book.epub]]"));
        assert!(
            note.text.starts_with(
                "---\ntitle: \"A Tale & Two\"\nauthor: [\"Ann Author\", \"Bo Writer\"]\n\
                 source: \"[[book.epub]]\"\n---\n\n![Cover]"
            ),
            "{}",
            note.text
        );
    }

    /// A folder named with a `#` or a `%` is still where the links lead.
    #[test]
    fn a_picture_folder_s_odd_characters_are_escaped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        std::fs::write(&path, book()).unwrap();
        let options = Options {
            pictures: "C# 100%".into(),
            source: None,
        };
        let note = Epub::open(&path)
            .unwrap()
            .to_note(&options, &|| false)
            .unwrap();
        let targets: Vec<String> = (markdown::analyze(&note.text).links.into_iter())
            .map(|l| l.target)
            .filter(|t| t.ends_with(".png"))
            .collect();
        assert!(
            targets.contains(&"C# 100%/img 1.png".to_string()),
            "{targets:?}"
        );
    }

    #[test]
    fn only_a_picture_s_plain_name_is_written() {
        assert_eq!(picture_name("OEBPS/images/a.png"), Some("a.png"));
        assert_eq!(picture_name("OEBPS/a\\..\\b.jpg"), Some("b.jpg"));
        assert_eq!(picture_name("OEBPS/notes.md"), None);
        assert_eq!(picture_name("OEBPS/.png"), None);
        assert_eq!(picture_name("OEBPS/images/"), None);
        assert_eq!(picture_name("OEBPS/x.drawio"), None);
    }
}
