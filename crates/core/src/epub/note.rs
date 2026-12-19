//! An ebook as one note: its spine documents written as Markdown one after another, its pictures
//! linked from a folder beside the note, and its links between chapters pointed at the headings
//! they land on, by the slugs the preview scrolls to (`markdown::slugs`).
//!
//! Each document is written twice. The first pass finds the ids landing on each heading, so the
//! second can tell a link to a heading, written as a placeholder, from one to a footnote or a
//! paragraph, which stays text. Once the whole note is written its headings have their slugs,
//! and each placeholder becomes the slug of its heading.

use std::cell::RefCell;
use std::collections::HashMap;

use super::{Epub, MAX_XHTML, href_path};
use crate::markdown::{self, ebook_page, link_destination, slugs};
use crate::path::{basename, parent_dir};
use crate::{Error, Result};

/// How the note is written.
pub struct Options {
    /// The folder beside the note its pictures go in, by its name, which their links start with.
    pub pictures: String,
    /// What the front matter's `source:` says, a link to the ebook; `None` writes no front matter.
    pub source: Option<String>,
}

/// The note, and each picture it links to by its path in the zip and its name in the folder.
pub struct Converted {
    pub text: String,
    pub pictures: Vec<(String, String)>,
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

impl Epub {
    /// The book as one note, as [`Options`] says, `stop` asked between documents.
    pub fn to_note(&self, options: &Options, stop: &dyn Fn() -> bool) -> Result<Converted> {
        let mut pages = Vec::with_capacity(self.spine.len());
        let mut total = 0;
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
            pages.push(String::from_utf8_lossy(&bytes).into_owned());
        }
        let docs: HashMap<&str, usize> = (self.spine.iter().enumerate())
            .map(|(i, at)| (at.as_str(), i))
            .collect();
        // Pictures by their paths in the zip, each named once, in the order they are first met.
        let names: RefCell<Vec<(String, String)>> = RefCell::default();
        let picture = |at: &str| -> Option<String> {
            let mut names = names.borrow_mut();
            if let Some((_, name)) = names.iter().find(|(zip, _)| zip == at) {
                return Some(link_path(&format!("{}/{name}", options.pictures)));
            }
            let name = picture_name(at).filter(|_| self.is_image(at))?;
            let taken = |n: &str| names.iter().any(|(_, used)| used == n);
            let name = crate::attachment::free_path("", name, taken);
            names.push((at.to_string(), name.clone()));
            Some(link_path(&format!("{}/{name}", options.pictures)))
        };
        // First pass: the ids on each document's headings, a table of contents' label giving
        // a heading to a document it names that has none.
        let mut ids: Vec<Vec<Vec<String>>> = Vec::with_capacity(pages.len());
        let mut titled: Vec<Option<String>> = vec![None; pages.len()];
        for (i, page) in pages.iter().enumerate() {
            if stop() {
                return Err(Error::Cancelled);
            }
            let dir = parent_dir(&self.spine[i]);
            let (_, mut found) = ebook_page(page, &|a| picture(&href_path(dir, a)));
            if found.is_empty()
                && let Some(entry) = self.toc.iter().find(|t| t.path == self.spine[i])
            {
                titled[i] = Some(markdown::heading((entry.depth + 1).min(6), &entry.label));
                found.push(entry.fragment.iter().cloned().collect());
            }
            ids.push(found);
        }
        // Second pass, links to a heading written as placeholders.
        let targets: RefCell<Vec<(usize, usize)>> = RefCell::default();
        let mut body = String::new();
        let mut starts = Vec::with_capacity(pages.len());
        for (i, page) in pages.iter().enumerate() {
            if stop() {
                return Err(Error::Cancelled);
            }
            let dir = parent_dir(&self.spine[i]);
            let link = |address: &str| -> Option<String> {
                let at = match address.starts_with('#') {
                    true => self.spine[i].clone(),
                    false => href_path(dir, address),
                };
                if let Some(path) = picture(&at) {
                    return Some(path);
                }
                let doc = *docs.get(at.as_str())?;
                let heading = match address.split_once('#').map(|(_, f)| f) {
                    None | Some("") => (!ids[doc].is_empty()).then_some(0)?,
                    Some(fragment) => {
                        let fragment = markdown::percent_decode(fragment);
                        ids[doc].iter().position(|on| on.contains(&fragment))?
                    }
                };
                let mut targets = targets.borrow_mut();
                targets.push((doc, heading));
                Some(format!("{PLACEHOLDER}{}", targets.len() - 1))
            };
            let (text, _) = ebook_page(page, &link);
            let text = match &titled[i] {
                Some(heading) if text.is_empty() => heading.clone(),
                Some(heading) => format!("{heading}\n\n{text}"),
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
        let body = resolve_links(&body, &starts, &ids, &targets.into_inner());
        let mut head = String::new();
        if let Some(source) = &options.source {
            head.push_str(&self.front_matter(source));
        }
        // A cover no page shows, as one behind an SVG wrapper, leads the note.
        let shown = |cover: &String| names.borrow().iter().any(|(zip, _)| zip == cover);
        if let Some(cover) = self.cover.as_ref().filter(|c| !shown(c))
            && let Some(path) = picture(cover)
        {
            head.push_str(&format!("![Cover]({})\n\n", link_destination(&path)));
        }
        Ok(Converted {
            text: format!("{head}{body}\n"),
            pictures: names.into_inner(),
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
    ids: &[Vec<Vec<String>>],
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
        let at = match to - from == ids[doc].len() {
            true => from + k,
            false => {
                tracing::debug!(
                    doc,
                    found = to - from,
                    written = ids[doc].len(),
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
    use super::super::fixture::book;
    use super::*;

    fn converted(source: Option<&str>) -> Converted {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("book.epub");
        std::fs::write(&path, book()).unwrap();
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
        // The SVG wrapper page writes nothing; its cover leads the note, once.
        assert!(
            text.starts_with("![Cover](book/cover.png)\n\n# CHAPTER I\n\n"),
            "{text}"
        );
        assert_eq!(text.matches("cover.png").count(), 1, "{text}");
        // The second CHAPTER I by its slug, a web link as it is, a footnote's mark as text.
        assert!(
            text.contains(
                "It begins [there](#chapter-i-1), as [the web](https://example.org/) says1."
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
            text.contains("\n\n# Interlude\n\nPlain words only.\n\n1\\. A note.\n"),
            "{text}"
        );
        assert!(text.contains("![first](book/img.png)"), "{text}");
        assert!(text.contains("![second](<book/img 1.png>)"), "{text}");
        assert_eq!(
            note.pictures,
            [
                ("OEBPS/images/a/img.png".to_string(), "img.png".to_string()),
                (
                    "OEBPS/images/b/img.png".to_string(),
                    "img 1.png".to_string()
                ),
                (
                    "OEBPS/images/cover.png".to_string(),
                    "cover.png".to_string()
                ),
            ]
        );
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
