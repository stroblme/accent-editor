//! What another app shares, as a note takes it (MOBILE_DESIGN.md, Share): the Markdown a link, a
//! text and a file become, where that goes in a note, and the name a file gets. All of it is
//! another app's word, so a text stands in the note as text and a name in its path as one name.

use chrono::NaiveDateTime;

use crate::attachment::wikilink;
use crate::clip::{address, encode, line, segment};
use crate::markdown::from_html::{escape, escape_pipes};
use crate::markdown::{bare_urls, is_tag_char, link_destination};

/// The address `text` is, where it is a web address and nothing else: what a browser shares.
pub fn link(text: &str) -> Option<String> {
    let text = text.trim();
    match bare_urls(text).next() {
        Some(url) if url.start == 0 && text.starts_with("http") => whole(text),
        _ => None,
    }
}

/// `url` as a clip's [`address`], but with its fragment, where some sites name the page.
fn whole(url: &str) -> Option<String> {
    let mut out = address(url)?;
    if let Some((_, at)) = url.split_once('#').filter(|(_, at)| !at.is_empty()) {
        out.push('#');
        encode(&mut out, at);
    }
    Some(out)
}

/// A list item linking to `url` under the page's `title`, or by its address without one.
fn link_entry(title: &str, url: &str) -> String {
    match line(title, 300) {
        title if title.is_empty() => format!("- <{url}>"),
        title => format!("- [{}]({})", words(&title), link_destination(url)),
    }
}

/// `text` as a paragraph, a line of the note for each of its own, with its web addresses linked and
/// everything else in it only words. Empty for a text of blanks.
fn text_entry(text: &str) -> String {
    let mut out = String::new();
    // A line of blanks is one blank line, so a text full of them is no longer than its words.
    let mut lines = text.lines().map(str::trim).peekable();
    while let Some(text) = lines.next() {
        if text.is_empty() && lines.peek().is_none_or(|next| next.is_empty()) {
            continue;
        }
        let mut from = 0;
        let mut written = String::new();
        for url in bare_urls(text) {
            let Some(address) = whole(&text[url.clone()]) else {
                continue;
            };
            escaped(&mut written, &text[from..url.start]);
            written.push_str(&format!("<{address}>"));
            from = url.end;
        }
        escaped(&mut written, &text[from..]);
        out.push_str(&written);
        out.push('\n');
    }
    out.trim_matches('\n').to_string()
}

/// `text`, all of it on one line, as words.
fn words(text: &str) -> String {
    let mut out = String::new();
    escaped(&mut out, text);
    out
}

/// Add `text` to the line `out` as words alone: with the paste's escapes, a table's bars and a
/// tag's `#` among them.
fn escaped(out: &mut String, text: &str) {
    // What stands before the text says whether it starts the line.
    let mut md: String = out.chars().next_back().into_iter().collect();
    let start = md.len();
    escape(&mut md, text);
    let written = escape_pipes(&md[start..]);
    let mut chars = written.chars().peekable();
    let mut before = None;
    while let Some(c) = chars.next() {
        if c == '#' && before != Some('\\') && chars.peek().is_some_and(|&c| is_tag_char(c)) {
            out.push('\\');
        }
        out.push(c);
        before = Some(c);
    }
}

/// What a share of `text` and the files now at `rels` adds to a note, a page's `title` standing
/// for its address where the text is one.
pub fn entry(text: &str, title: &str, rels: &[String]) -> String {
    let words = match link(text) {
        Some(url) => link_entry(title, &url),
        None => text_entry(text),
    };
    match (words.is_empty(), rels.is_empty()) {
        (false, false) => format!("{words}\n\n{}", files_entry(rels)),
        (_, true) => words,
        (true, _) => files_entry(rels),
    }
}

/// The shared files at `rels` as a note shows or links them, a line each. By their whole paths:
/// what a name alone finds is the index's to say, which a share does not wait for.
fn files_entry(rels: &[String]) -> String {
    let links: Vec<String> = rels.iter().map(|rel| wikilink(rel, Some(""))).collect();
    links.join("\n")
}

/// `note` with `entry` at its end, a list item in the list the note ends with, else a block of its
/// own. `None` where the note ends with it already: the same share again.
pub fn append(note: &str, entry: &str) -> Option<String> {
    let crlf = note.contains("\r\n");
    let entry = match crlf {
        true => entry.replace('\n', "\r\n"),
        false => entry.to_string(),
    };
    let newline = if crlf { "\r\n" } else { "\n" };
    let body = note.trim_end_matches(['\n', '\r']);
    if (body.strip_suffix(&entry)).is_some_and(|before| before.is_empty() || before.ends_with('\n'))
    {
        return None;
    }
    let item = |line: &str| line.starts_with("- ");
    let last = body.rsplit('\n').next().unwrap_or_default();
    let gap = match () {
        _ if body.is_empty() => String::new(),
        _ if item(last) && item(&entry) => newline.to_string(),
        _ => newline.repeat(2),
    };
    Some(format!("{body}{gap}{entry}{newline}"))
}

/// The name of a note of its own for a shared `text`: its first words.
pub fn note_name(text: &str, now: NaiveDateTime) -> String {
    let first = text.lines().map(|text| segment(&line(text, 80)));
    let name = first.into_iter().find(|name| !name.is_empty());
    format!("{}.md", name.unwrap_or_else(|| unnamed(now)))
}

/// The name in the vault of a file its app calls `name`, of the type `mime`: one name in a path,
/// with the extension a picture and a PDF are known by, or any known type's where it has none.
pub fn file_name(name: &str, mime: &str, now: NaiveDateTime) -> String {
    let known = match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        "image/webp" => "webp",
        "image/avif" => "avif",
        "image/bmp" | "image/x-ms-bmp" => "bmp",
        "image/svg+xml" => "svg",
        "application/pdf" => "pdf",
        "text/plain" => "txt",
        "text/markdown" => "md",
        _ => "",
    };
    let (stem, ext) = match name.rsplit_once('.') {
        // An extension is a short word, not the rest of a sentence.
        Some((stem, ext)) if ext.len() <= 10 && ext.chars().all(char::is_alphanumeric) => {
            (stem, ext)
        }
        _ => (name, ""),
    };
    let same = ext.eq_ignore_ascii_case(known)
        || (known == "jpg" && ext.eq_ignore_ascii_case("jpeg"))
        || (mime.starts_with("text/") && !ext.is_empty());
    let (stem, ext) = match same || known.is_empty() {
        true => (stem, ext),
        false => (name, known),
    };
    let stem = Some(segment(stem)).filter(|stem| !stem.is_empty());
    let stem = stem.unwrap_or_else(|| unnamed(now));
    match ext {
        "" => stem,
        ext => format!("{stem}.{ext}"),
    }
}

fn unnamed(now: NaiveDateTime) -> String {
    format!("Shared {}", now.format("%Y%m%d%H%M%S"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{LinkKind, Macros, analyze, options, to_html};
    use pulldown_cmark::{Event, Parser, Tag};

    fn now() -> NaiveDateTime {
        (chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap())
            .and_hms_opt(9, 5, 7)
            .unwrap()
    }

    #[test]
    fn a_link_is_a_text_that_is_one_address() {
        let shared = " https://example.org/?utm_source=x#top\n";
        assert_eq!(link(shared).as_deref(), Some("https://example.org/#top"));
        let room = "https://matrix.to/#/%23a:b.org";
        assert_eq!(link(room).as_deref(), Some(room));
        for text in [
            "Look https://example.org/",
            "https://example.org/ is down",
            "example.org",
            "mailto:ann@example.org",
            "accent://open/x",
            "\"domain\"\n",
            "",
        ] {
            assert_eq!(link(text), None, "{text}");
        }
    }

    #[test]
    fn a_link_is_an_item_under_its_title() {
        let url = "https://example.org/a_(b";
        let entry = link_entry("A [[note]] #tag\n# `x` | $1$", url);
        let a = analyze(&entry);
        assert_eq!(a.links.len(), 1, "{entry}");
        assert_eq!(a.links[0].target, url);
        assert!(a.tags.is_empty(), "{entry}");
        assert!(!entry.contains('\n'));
        assert_eq!(link_entry(" \n", "https://e.org/"), "- <https://e.org/>");
    }

    /// Nothing of a shared text is more than words but the web addresses in it.
    #[test]
    fn a_text_is_words_and_addresses() {
        let text = "---\ntags: [x]\n---\n\n\n\n# Not a heading #tag (#two)\n\
                    [[note]] ![[x.png]] [a](accent://open/x) ![b](file:///etc/passwd)\n\
                    ```accent-search\nx\n```\n~~~\n    code\n> quote\n- item\n+ item\n1. one\n\
                    * *star* _under_ ~~gone~~ `code` $x^2$ $$y$$ <b>bold</b> &amp; \\[z\\]\n\
                    a | b\n:-- | :--\nc | d\n===\n[^1]: foot\n[d]: https://e.org\n<!-- c -->\n\
                    see https://e.org/a?b=1&c=_2_*, (http://f.org/x#<y>).\naccent://task/1";
        let entry = text_entry(text);
        for event in Parser::new_ext(&entry, options()) {
            let plain = match &event {
                Event::Start(Tag::Link { dest_url, .. }) => dest_url.starts_with("http"),
                Event::Start(tag) => *tag == Tag::Paragraph,
                Event::End(_) | Event::Text(_) | Event::SoftBreak => true,
                _ => false,
            };
            assert!(plain, "{event:?} in\n{entry}");
        }
        let a = analyze(&entry);
        assert!(a.tags.is_empty() && a.frontmatter.is_none(), "{entry}");
        let targets: Vec<&str> = a.links.iter().map(|l| l.target.as_str()).collect();
        let addresses = [
            "https://e.org/",
            "https://e.org/a?b=1&c=_2_*",
            "http://f.org/x",
        ];
        assert_eq!(targets, addresses);
        assert!(a.links.iter().all(|l| l.kind == LinkKind::External));
        // Every word is still read, in the lines it came in.
        let html = to_html(&entry, &Macros::default());
        for word in [
            "# Not a heading #tag",
            "accent-search",
            "[[note]]",
            "$x^2$",
            "&amp;amp;",
        ] {
            assert!(html.contains(word), "{word} in {html}");
        }
        assert_eq!(
            text_entry("one\r\n  two\n\n\n\nthree\n"),
            "one\ntwo\n\nthree"
        );
        assert_eq!(text_entry(" \n\t\n"), "");
    }

    #[test]
    fn an_entry_goes_to_the_end_once() {
        let item = "- <https://e.org/>";
        for (note, with) in [
            ("", "- <https://e.org/>\n"),
            ("# Day", "# Day\n\n- <https://e.org/>\n"),
            ("# Day\n\n\n", "# Day\n\n- <https://e.org/>\n"),
            ("- a\n- b\n", "- a\n- b\n- <https://e.org/>\n"),
            (
                "---\ntags: x\n---\n",
                "---\ntags: x\n---\n\n- <https://e.org/>\n",
            ),
            (
                "# Day\r\n\r\nx\r\n",
                "# Day\r\n\r\nx\r\n\r\n- <https://e.org/>\r\n",
            ),
        ] {
            let after = append(note, item).unwrap();
            assert_eq!(after, with, "{note:?}");
            assert_eq!(append(&after, item), None, "{note:?}");
        }
        assert_eq!(append("- a\n", "words").unwrap(), "- a\n\nwords\n");
        let two = "a\nb";
        let crlf = append("x\r\n", two).unwrap();
        assert_eq!(crlf, "x\r\n\r\na\r\nb\r\n");
        assert_eq!(append(&crlf, two), None);
        // The end of another line is not the entry.
        assert_eq!(append("say no", "no").unwrap(), "say no\n\nno\n");
    }

    #[test]
    fn files_are_shown_or_linked_by_their_paths() {
        let rels = ["Daily/a.jpg", "Daily/b (v2).pdf", "c.md"].map(String::from);
        assert_eq!(
            files_entry(&rels),
            "![[Daily/a.jpg]]\n[[Daily/b (v2).pdf]]\n[[c]]"
        );
    }

    #[test]
    fn a_name_is_one_name_with_its_extension() {
        for (name, mime, want) in [
            ("holiday.jpg", "image/jpeg", "holiday.jpg"),
            ("holiday.JPEG", "image/jpeg", "holiday.JPEG"),
            ("A paper (v2).pdf", "application/pdf", "A paper (v2).pdf"),
            (
                "../../.obsidian/evil\n]].md",
                "image/png",
                "obsidian evil .md.png",
            ),
            ("", "image/png", "Shared 20261224090507.png"),
            ("..", "application/pdf", "Shared 20261224090507.pdf"),
            (
                ".gitignore",
                "text/plain",
                "Shared 20261224090507.gitignore",
            ),
            ("notes.md", "text/plain", "notes.md"),
            ("chat export", "text/plain", "chat export.txt"),
            ("book.epub", "application/epub+zip", "book.epub"),
            ("data", "application/octet-stream", "data"),
            ("Dr. Who said so", "", "Dr. Who said so"),
            (
                "a.sync-conflict-20260101-000000-ABCDEFG.png",
                "image/png",
                "a sync-conflict-20260101-000000-ABCDEFG.png",
            ),
        ] {
            assert_eq!(file_name(name, mime, now()), want, "{name:?} {mime}");
        }
        let long = file_name(&"ä".repeat(400), "image/png", now());
        assert!(long.len() <= 210 && long.ends_with(".png"));
        assert_eq!(
            note_name("\n \"Hello\" [[you]]\nmore", now()),
            "Hello you.md"
        );
        assert_eq!(note_name("???", now()), "Shared 20261224090507.md");
    }
}
