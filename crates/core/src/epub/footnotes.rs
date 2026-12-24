//! A book's footnotes: the marks in its text and the notes they lead to, found over all its pages
//! at once and numbered through it, so a note reads both ways as a footnote of Markdown.
//!
//! A mark is a link the book says is one (`epub:type` or `role` `noteref`), or a short label
//! linking to what the book says is a note, or one linking to a place that links back to it, as
//! books without types write them. Whatever is not surely a note stays the text it is.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use crate::markdown::from_html::{Element, Node, Page, attr, is_block};

/// A note of a document that is no chapter, written after the chapter that marks it first.
pub(super) struct Aside {
    pub chapter: usize,
    /// The document it is in, which its own links are relative to.
    pub page: usize,
    pub note: Page,
}

/// The page and the id an address in a page leads to, as [`number`] asks for them.
type Target<'a> = dyn Fn(usize, &str) -> Option<(usize, String)> + 'a;

/// Make the marks and the notes of `pages` footnotes, the first `chapters` of them the book's
/// chapters and the others documents it only leads to, whose notes are taken out and answered.
pub(super) fn number(pages: &mut [Page], chapters: usize, target: &Target) -> Vec<Aside> {
    let book = Book::read(pages, target);
    let notes = book.notes(book.items.partition_point(|item| item.page < chapters));
    let mut plan = Plan::default();
    let mut first = Vec::new();
    for (i, note) in notes.iter().enumerate() {
        let n = i + 1;
        first.push(book.items[note.marks[0]].page);
        for &mark in &note.marks {
            let item = &book.items[mark];
            // A word linked to its note stays, the mark after it.
            let after = label(book.text(mark)).map(|_| (item.end, item.text.end));
            plan.marks.insert(mark, (n, after));
            if after.is_some() {
                plan.cuts.push(book.bracketed(item.text.clone()));
            }
        }
        plan.notes.insert(note.body, n);
        plan.cuts.extend(book.cuts(note));
    }
    plan.cuts.sort_by_key(|cut| cut.start);
    let mut at = Cursor::default();
    let mut asides = Vec::new();
    for (page, Page(root)) in pages.iter_mut().enumerate() {
        plan.apply(root, &mut at);
        if page >= chapters {
            take_notes(root, &mut |n, note| {
                asides.push((
                    n,
                    Aside {
                        chapter: first[n - 1],
                        page,
                        note: Page(Element {
                            children: vec![Node::Note(n, note)],
                            ..Element::default()
                        }),
                    },
                ))
            });
        }
    }
    asides.sort_by_key(|(n, _)| *n);
    asides.into_iter().map(|(_, aside)| aside).collect()
}

/// Take every note out of `e`.
fn take_notes(e: &mut Element, found: &mut impl FnMut(usize, Element)) {
    for child in std::mem::take(&mut e.children) {
        match child {
            Node::Note(n, note) => found(n, note),
            Node::Element(mut child) => take_notes(&mut child, found),
            _ => {}
        }
    }
}

/// An element of the book: its page, the element it is in, where the elements in it end, and
/// where its text is in the book's.
struct Item<'a> {
    element: &'a Element,
    page: usize,
    parent: usize,
    end: usize,
    text: Range<usize>,
}

/// Every element of a book in reading order, and its text without whitespace.
struct Book<'a> {
    items: Vec<Item<'a>>,
    text: String,
    /// Where whitespace is in `text`, sorted.
    gaps: Vec<usize>,
    /// Each link and the element it leads to, sorted.
    links: Vec<(usize, usize)>,
    /// What a link that may be a mark leads to, and the headings, sorted.
    targets: Vec<usize>,
    headings: Vec<usize>,
}

/// A note: the elements it is in, the last of them the one that is written, and its marks in
/// reading order.
struct Note {
    from: usize,
    body: usize,
    label: String,
    marks: Vec<usize>,
}

fn space(c: char) -> bool {
    c.is_whitespace()
}

/// Whether the book says `e` is any of `kinds`, by its `epub:type` or its `role`.
fn typed(e: &Element, kinds: &[&str]) -> bool {
    ["epub:type", "role"].iter().any(|name| {
        (attr(&e.attrs, name).unwrap_or_default().split_whitespace())
            .any(|kind| kinds.contains(&kind.strip_prefix("doc-").unwrap_or(kind)))
    })
}

/// What a book calls a note, and what it calls them all.
const NOTE: [&str; 3] = ["footnote", "endnote", "rearnote"];
const NOTES: [&str; 3] = ["footnotes", "endnotes", "rearnotes"];

/// Whether `e`'s name in the book is one a note or its mark gets (`footnote`, `linknote-2`,
/// `fn1`), and not all the notes'.
fn named(e: &Element) -> bool {
    ["id", "class", "name"].iter().any(|name| {
        let name = attr(&e.attrs, name)
            .unwrap_or_default()
            .to_ascii_lowercase();
        (name.contains("note") && !name.contains("notes")) || name.starts_with("fn")
    })
}

/// The label a mark shows, without its brackets: a few signs, a number, or a letter or two.
fn label(text: &str) -> Option<&str> {
    let label = text.trim_matches(['[', ']', '(', ')', '.', ':']);
    let length = label.chars().count();
    let all = |kind: fn(char) -> bool| label.chars().all(kind);
    let short = all(|c| "*†‡§¶‖#".contains(c))
        || all(|c| "ivxl".contains(c))
        || (all(char::is_alphanumeric) && (length <= 2 || label.contains(char::is_numeric)));
    ((1..=6).contains(&length) && short).then_some(label)
}

impl<'a> Book<'a> {
    fn read(pages: &'a [Page], target: &Target) -> Book<'a> {
        let mut book = Book {
            items: Vec::new(),
            text: String::new(),
            gaps: Vec::new(),
            links: Vec::new(),
            targets: Vec::new(),
            headings: Vec::new(),
        };
        for (page, Page(root)) in pages.iter().enumerate() {
            book.add(root, page, book.items.len());
        }
        let mut ids: HashMap<(usize, &str), usize> = HashMap::new();
        for (i, item) in book.items.iter().enumerate() {
            let e = item.element;
            let name = attr(&e.attrs, "name").filter(|_| e.name == "a");
            for id in attr(&e.attrs, "id").into_iter().chain(name) {
                ids.entry((item.page, id)).or_insert(i);
            }
        }
        let headings = ["h1", "h2", "h3", "h4", "h5", "h6"];
        for (i, item) in book.items.iter().enumerate() {
            if headings.contains(&item.element.name.as_str()) {
                book.headings.push(i);
            }
            if item.element.name == "a"
                && let Some(href) = attr(&item.element.attrs, "href")
                && let Some((page, id)) = target(item.page, href)
                && let Some(&to) = ids.get(&(page, id.as_str()))
            {
                book.links.push((i, to));
            }
        }
        let maybe = (book.links.iter()).filter(|(from, _)| book.may_mark(*from));
        let mut targets: Vec<usize> = maybe.map(|(_, to)| *to).collect();
        targets.sort_unstable();
        targets.dedup();
        book.targets = targets;
        book
    }

    fn add(&mut self, e: &'a Element, page: usize, parent: usize) {
        let (i, start) = (self.items.len(), self.text.len());
        self.items.push(Item {
            element: e,
            page,
            parent,
            end: 0,
            text: start..start,
        });
        for child in &e.children {
            match child {
                Node::Text(text) => {
                    for c in text.chars() {
                        if !space(c) {
                            self.text.push(c);
                        } else if self.gaps.last() != Some(&self.text.len()) {
                            self.gaps.push(self.text.len());
                        }
                    }
                }
                Node::Element(child) => self.add(child, page, i),
                _ => {}
            }
        }
        self.items[i].end = self.items.len();
        self.items[i].text.end = self.text.len();
    }

    fn text(&self, i: usize) -> &str {
        &self.text[self.items[i].text.clone()]
    }

    /// `i` and the elements it is in, innermost first.
    fn up(&self, i: usize) -> impl Iterator<Item = usize> {
        std::iter::successors(Some(i), |&i| {
            Some(self.items[i].parent).filter(|&parent| parent != i)
        })
    }

    /// The block `i` is in, or is.
    fn block(&self, i: usize) -> usize {
        (self.up(i).find(|&i| is_block(&self.items[i].element.name)))
            .unwrap_or_else(|| self.up(i).last().expect("an element is in itself"))
    }

    /// `cut` with the brackets around it.
    fn bracketed(&self, cut: Range<usize>) -> Range<usize> {
        let (before, after) = (&self.text[..cut.start], &self.text[cut.end..]);
        let pair = [('[', ']'), ('(', ')')]
            .iter()
            .any(|(open, close)| before.ends_with(*open) && after.starts_with(*close));
        match pair {
            true => cut.start - 1..cut.end + 1,
            false => cut,
        }
    }

    /// Whether the link `i` starts the block it is in, as a note's own number does.
    fn leads(&self, i: usize) -> bool {
        let start = self.bracketed(self.items[i].text.clone()).start;
        self.items[self.block(i)].text.start == start
    }

    /// Whether the link `i` may be a mark, by itself.
    fn may_mark(&self, i: usize) -> bool {
        let code = |i: usize| {
            ["pre", "code", "kbd", "samp", "tt"].contains(&self.items[i].element.name.as_str())
        };
        !self.up(i).any(code)
            && (typed(self.items[i].element, &["noteref"])
                || (label(self.text(i)).is_some() && !self.leads(i)))
    }

    /// The elements of the note at `target` and the one of them to write: the block there, or
    /// the one an empty anchor stands before, and the item or the `<aside>` that is only its.
    fn body(&self, target: usize) -> Option<(usize, usize)> {
        let start = self.items[target].text.start;
        let block = |i: usize| is_block(&self.items[i].element.name);
        let here = |&i: &usize| self.items[i].text.start == start && !self.items[i].text.is_empty();
        let own = |&i: &usize| here(&i) && (block(i) || typed(self.items[i].element, &NOTE));
        let mut at = (Some(target).filter(own))
            // ponytail: an anchor's own block is looked for past a few empty elements only.
            .or_else(|| {
                (target + 1..self.items.len())
                    .take(16)
                    .find(|i| here(i) && block(*i))
            })
            .or_else(|| Some(self.block(target)).filter(here))?;
        while let Some(up) = Some(self.items[at].parent).filter(|&up| up != at) {
            let (item, e) = (&self.items[up], self.items[up].element);
            let whole =
                matches!(e.name.as_str(), "li" | "aside" | "dd") || typed(e, &NOTE) || named(e);
            if !whole || !block(up) || item.text.start != start || self.others(up, target) {
                break;
            }
            at = up;
        }
        // A term that is the note's number has the note after it.
        let after = self.items[at].end;
        let name = |i: usize| self.items.get(i).map(|item| item.element.name.as_str());
        match (name(at), name(after)) {
            (Some("dt"), Some("dd")) => Some((at, after)),
            _ => Some((at, at)),
        }
    }

    /// Whether another note than `target`'s is in the element `i`, one whose anchor ends it
    /// being the note after it.
    fn others(&self, i: usize, target: usize) -> bool {
        let first = self.targets.partition_point(|&t| t < i);
        (self.targets[first..].iter())
            .take_while(|&&t| t < self.items[i].end)
            .any(|&t| t != target && self.items[t].text.start < self.items[i].text.end)
    }

    /// Whether the element `i` holds a heading.
    fn headed(&self, i: usize) -> bool {
        let first = self.headings.partition_point(|&h| h < i);
        self.headings
            .get(first)
            .is_some_and(|&h| h < self.items[i].end)
    }

    /// Whether `body`, which `target` leads to, is a note and nothing more.
    fn is_note(&self, body: usize, target: usize) -> bool {
        let e = self.items[body].element;
        (matches!(e.name.as_str(), "p" | "li" | "dd" | "aside") || typed(e, &NOTE) || named(e))
            && !matches!(e.name.as_str(), "table" | "tr" | "td" | "th" | "")
            && !self.headed(body)
            && !self.others(body, target)
    }

    /// The links in `from`..`to`.
    fn links_in(&self, from: usize, to: usize) -> &[(usize, usize)] {
        let at = |i: usize| self.links.partition_point(|(link, _)| *link < i);
        &self.links[at(from)..at(to)]
    }

    /// The book's notes in the order of their first marks, which are all before `chapters`.
    fn notes(&self, chapters: usize) -> Vec<Note> {
        let mut bodies: HashMap<usize, Option<(usize, usize)>> = HashMap::new();
        // By their bodies.
        let mut notes: HashMap<usize, Note> = HashMap::new();
        let mut more = Vec::new();
        for &(mark, target) in self.links_in(0, chapters) {
            if !self.may_mark(mark) {
                continue;
            }
            let found = bodies.entry(target).or_insert_with(|| {
                self.body(target)
                    .filter(|&(_, body)| self.is_note(body, target))
            });
            let Some((from, body)) = *found else { continue };
            let to = self.items[body].end;
            if (from..to).contains(&mark) {
                continue;
            }
            let (e, said) = (self.items[mark].element, label(self.text(mark)));
            let of_notes = |i: usize| {
                let e = self.items[i].element;
                typed(e, &NOTE) || typed(e, &NOTES)
            };
            // One no type tells looks like a mark, and the note's own start or an arrow in it
            // leads back to where it stands.
            let looks = || {
                let raised = self.items[mark..self.items[mark].end].iter();
                let bracketed = self.text[..self.items[mark].text.start].ends_with(['[', '('])
                    || self.text(mark).starts_with(['[', '(']);
                bracketed
                    || raised.clone().any(|item| item.element.look.sup)
                    || [mark, target, body]
                        .iter()
                        .any(|&i| named(self.items[i].element))
            };
            let returns = || {
                let block = self.block(mark);
                let block = block..self.items[block].end;
                (self.links_in(from, to).iter())
                    .any(|(link, to)| block.contains(to) && !self.may_mark(*link))
            };
            let sure = typed(e, &["noteref"])
                || (said.is_some() && self.up(target).chain([body]).any(of_notes))
                || (said.is_some() && looks() && returns());
            let said = said.unwrap_or_default().to_string();
            match notes.get_mut(&body) {
                Some(note) if sure || note.label == said => note.marks.push(mark),
                None if sure => {
                    let note = Note {
                        from,
                        body,
                        label: said,
                        marks: vec![mark],
                    };
                    if self.keeps_text(&note) {
                        notes.insert(body, note);
                    }
                }
                _ => more.push((mark, body, said)),
            }
        }
        // A mark before the one the note leads back to.
        for (mark, body, said) in more {
            if let Some(note) = notes.get_mut(&body).filter(|note| note.label == said) {
                note.marks.push(mark);
                note.marks.sort_unstable();
            }
        }
        let ordered: BTreeMap<usize, Note> = notes
            .into_values()
            .map(|note| (note.marks[0], note))
            .collect();
        ordered.into_values().collect()
    }

    /// Whether `note` says anything but its number and its way back.
    fn keeps_text(&self, note: &Note) -> bool {
        let body = &self.items[note.body].text;
        let cut: usize = (self.cuts(note).iter())
            .map(|cut| {
                cut.end
                    .min(body.end)
                    .saturating_sub(cut.start.max(body.start))
            })
            .sum();
        cut < body.len()
    }

    /// What Markdown writes itself of `note`: its number and the links back to its marks.
    fn cuts(&self, note: &Note) -> Vec<Range<usize>> {
        let body = &self.items[note.body];
        let mut cuts = Vec::new();
        if note.from != note.body {
            cuts.push(self.items[note.from].text.clone());
        }
        let mut start = body.text.start;
        for &(link, to) in self.links_in(note.body, body.end) {
            let text = self.text(link);
            let back = note.marks.iter().any(|&mark| {
                let block = self.block(mark);
                (block..self.items[block].end).contains(&to)
            });
            let way = typed(self.items[link].element, &["backlink"])
                || !text.contains(char::is_alphanumeric)
                || self.leads(link)
                || ["return", "back"]
                    .iter()
                    .any(|word| text.to_ascii_lowercase().contains(word));
            if back && way && !text.is_empty() {
                let cut = self.bracketed(self.items[link].text.clone());
                if cut.start == start {
                    start = cut.end;
                }
                cuts.push(cut);
            }
        }
        // Its number, where a link was not it.
        let text = &self.text[start..body.text.end];
        let bare = text.trim_start_matches(['[', '(']);
        if let Some(rest) = bare.strip_prefix(note.label.as_str())
            && start == body.text.start
            && !note.label.is_empty()
        {
            let after = body.text.end - rest.len();
            let rest = rest.trim_start_matches([']', ')', '.', ':']);
            let end = body.text.end - rest.len();
            // The label and no longer word or number that starts with it.
            let runs_on =
                |kind: fn(char) -> bool| note.label.ends_with(kind) && rest.starts_with(kind);
            let longer = runs_on(char::is_alphabetic) || runs_on(char::is_numeric);
            if end > after || self.gaps.binary_search(&after).is_ok() || !longer {
                cuts.push(start..end);
            }
        }
        cuts
    }
}

/// What becomes of the book's pages, by the elements' places in [`Book::items`].
#[derive(Default)]
struct Plan {
    /// Each mark's number, and where the elements and the text after it start if it goes itself.
    marks: HashMap<usize, (usize, Option<(usize, usize)>)>,
    notes: HashMap<usize, usize>,
    /// The text that goes, sorted.
    cuts: Vec<Range<usize>>,
}

/// A place in the book as its pages are walked: the next element, the text and the next cut.
#[derive(Default)]
struct Cursor {
    item: usize,
    text: usize,
    cut: usize,
}

impl Plan {
    fn apply(&self, e: &mut Element, at: &mut Cursor) {
        at.item += 1;
        for child in std::mem::take(&mut e.children) {
            let kept = match child {
                Node::Text(text) => {
                    Node::Text(text.chars().filter(|&c| self.keeps(c, at)).collect())
                }
                Node::Element(mut child) => match self.marks.get(&at.item) {
                    Some(&(n, Some(after))) => {
                        (at.item, at.text) = after;
                        Node::Mark(n)
                    }
                    Some(&(n, None)) => {
                        self.apply(&mut child, at);
                        e.children.push(Node::Element(child));
                        Node::Mark(n)
                    }
                    None => {
                        let note = self.notes.get(&at.item);
                        self.apply(&mut child, at);
                        match note {
                            Some(&n) => Node::Note(n, child),
                            None => Node::Element(child),
                        }
                    }
                },
                child => child,
            };
            e.children.push(kept);
        }
    }

    /// Whether `c` at `at`, which moves past it, stays.
    fn keeps(&self, c: char, at: &mut Cursor) -> bool {
        if space(c) {
            return true;
        }
        while self.cuts.get(at.cut).is_some_and(|cut| cut.end <= at.text) {
            at.cut += 1;
        }
        let cut = (self.cuts.get(at.cut)).is_some_and(|cut| cut.contains(&at.text));
        at.text += c.len_utf8();
        !cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `pages`, named `0`, `1`, … in links, as the notes written of the first `chapters` of
    /// them, each aside after its chapter.
    fn written(pages: &[&str], chapters: usize) -> Vec<String> {
        let mut read: Vec<Page> = pages
            .iter()
            .map(|html| Page::read(html, &|_, _, _| String::new()))
            .collect();
        let asides = number(&mut read, chapters, &|page, href| {
            let (to, id) = href.split_once('#')?;
            Some((to.parse().unwrap_or(page), id.to_string()))
        });
        let book = crate::markdown::Book {
            resolve: &|_| None,
            drawing: &|_| None,
            usual: None,
        };
        let mut out: Vec<String> = read[..chapters].iter().map(|p| p.write(&book).0).collect();
        for aside in asides {
            out[aside.chapter] += &format!("\n\n{}", aside.note.write(&book).0);
        }
        out
    }

    #[test]
    fn notes_a_book_names_are_footnotes_in_the_order_of_their_marks() {
        // Standard Ebooks' endnotes, a second mark of one, and a note of two paragraphs.
        let text = r#"<p>One<a href="1#n2" id="r2" epub:type="noteref">2</a>, two<a href="1#n1"
id="r1" epub:type="noteref">1</a> (<a href="1#n2" epub:type="noteref">2</a>).</p>"#;
        let notes = r##"<section epub:type="endnotes"><h2>Endnotes</h2><ol>
<li id="n1"><p>First. <a href="0#r1" epub:type="backlink">↩</a></p></li>
<li id="n2"><p>1914 was</p><p>second. <a href="0#r2" epub:type="backlink">↩</a></p></li>
</ol></section>"##;
        assert_eq!(
            written(&[text, notes], 2),
            [
                "One[^1], two[^2] [^1].",
                "## Endnotes\n\n[^2]: First.\n\n[^1]: 1914 was\n\n    second."
            ]
        );
        // A word linked to its note, and an aside in the text.
        let popup = r##"<p>An <a epub:type="noteref" href="#a">aardvark</a>: a beast.</p>
<aside epub:type="footnote" id="a">Earth pig.</aside>"##;
        assert_eq!(
            written(&[popup], 1),
            ["An aardvark[^1]\\: a beast.\n\n[^1]: Earth pig."]
        );
    }

    #[test]
    fn notes_only_their_links_tell_are_footnotes() {
        for (book, md) in [
            // Project Gutenberg's ways: a number, brackets round a link, and the anchor
            // in the note's own block or before it.
            (
                r##"<p>Peace <a href="#linknote-1" id="linknoteref-1">1</a> (a time)</p>
<p><a id="linknote-1"></a></p><p class="foot">1 (<a href="#linknoteref-1">return</a>)<br/>
[ So said Dion. ]<a id="linknote-2"></a></p><p class="foot">2 Not marked.</p>"##,
                "Peace [^1] (a time)\n\n[^1]: \\[ So said Dion. \\]\n\n2 Not marked.",
            ),
            (
                r##"<p>War.<a href="#fn-1" id="fnref-1"><sup>[1]</sup></a>(so)</p>
<p class="footnote"><a id="fn-1"></a> <a href="#fnref-1">[1]</a> 1 man.</p>"##,
                "War.[^1]\\(so)\n\n[^1]: 1 man.",
            ),
            (
                r##"<p>Rome<a id="FNanchor_A"></a><a class="fnanchor" href="#Footnote_A">[A]</a></p>
<div class="footnote"><p><a id="Footnote_A"></a><a href="#FNanchor_A"><span>[A]</span></a>
A city.</p><p>Of men.</p></div>"##,
                "Rome[^1]\n\n[^1]: A city.\n\n    Of men.",
            ),
            (
                r##"<p>Mind<a href="#note_1" id="ref_1"><span style="vertical-align: super">1</span></a>
</p><dl><dt><a href="#ref_1" id="note_1">1.</a></dt><dd>Jacobi.</dd></dl>"##,
                "Mind[^1]\n\n[^1]: Jacobi.",
            ),
        ] {
            assert_eq!(written(&[book], 1), [md]);
        }
    }

    #[test]
    fn a_link_that_only_looks_like_a_note_s_mark_stays_a_link() {
        for book in [
            // A chapter by its number and back to the contents.
            r##"<p>See <a id="t1" href="#c1"><sup>1</sup></a></p>
<h2 id="c1"><a href="#t1">1</a> Chapter</h2><p>Text.</p>"##,
            // Verses and their index, and two paragraphs marking each other.
            r##"<p>Index <a id="i1" href="#v1">1</a></p><p id="v1"><a href="#i1">1</a> In the beginning.</p>"##,
            r##"<p id="a">See<sup><a href="#b">2</a></sup> there.</p>
<p id="b">See<sup><a href="#a">1</a></sup> there.</p>"##,
            // Nothing leads back, a note that is all of a section, and one that says nothing.
            r##"<p>A<sup><a href="#n">1</a></sup></p><p id="n">1. A note.</p>"##,
            r##"<p>A<sup><a id="r" href="#n">1</a></sup></p><div id="n"><a href="#r">1</a> A
<p>story</p></div>"##,
            r##"<p>A<sup><a id="r" href="#n">1</a></sup></p><p id="n"><a href="#r">1</a></p>"##,
        ] {
            let text = written(&[book], 1);
            assert!(!text[0].contains("[^"), "{text:?} of {book}");
        }
    }

    /// The notes of a document that is no chapter follow the chapter marking them, and what else
    /// it holds is left out.
    #[test]
    fn an_aside_s_notes_follow_their_chapter() {
        let mark = |n: u8| format!(r##"<p>{n}<a epub:type="noteref" href="2#n{n}">*</a></p>"##);
        let notes = r##"<h1>Notes</h1><p epub:type="footnote" id="n1">* One.</p>
<p epub:type="footnote" id="n2">Two.</p><p epub:type="footnote" id="n3">Three.</p>"##;
        assert_eq!(
            written(&[&mark(2), &mark(1), notes], 2),
            ["2[^1]\n\n[^1]: Two.", "1[^2]\n\n[^2]: One."]
        );
    }
}
