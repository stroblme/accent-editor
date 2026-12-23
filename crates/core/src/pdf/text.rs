//! Glyphs into lines, and lines into Obsidian-style selection links and back.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use super::{Glyph, Rect, Selection, SelectionLink};

/// Split glyphs into the lines pdfium reads the page out in: each ends after the `\r\n` it puts
/// at a line's end, or after the U+0002 it puts for a hyphen it joins a word across a line end with,
/// which leaves no `\r\n` there.
///
/// Not by the glyphs' boxes: pdfium's own spaces between words have a box of no height on the
/// baseline, so a page that sets none of its own, as TeX does, was a line to every word there.
/// Held against poppler's lines in files from pdfTeX, LuaTeX, dvipdfmx, Word, LibreOffice, groff,
/// FOP and Pango, one- and two-column, right-to-left and turned (2026-12-23), pdfium's line ends
/// split a file's lines at 88 places at most, at a formula's sub- and superscripts, and ran three
/// together at most, where boxes that skip those spaces split up to 819 places (a font's box
/// changing mid-line) and a right-to-left or turned line at every word. A schematic's labels,
/// which pdfium strings together with spaces, run together, so a quad spans what lies between.
pub(super) fn line_groups(glyphs: &[Glyph]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..glyphs.len() {
        let ended = line_end(&glyphs[i - 1]) || glyphs[i - 1].ch == '\u{2}';
        if ended && !line_end(&glyphs[i]) {
            out.push(start..i);
            start = i;
        }
    }
    if !glyphs.is_empty() {
        out.push(start..glyphs.len());
    }
    out
}

/// Whether pdfium put this glyph at a line's end, half of the `\r\n` it writes there.
fn line_end(g: &Glyph) -> bool {
    matches!(g.ch, '\r' | '\n')
}

/// Map a glyph index to `(line index, offset within line)`.
pub(super) fn item_offset(lines: &[Range<usize>], idx: usize) -> (usize, usize) {
    for (i, line) in lines.iter().enumerate() {
        if idx < line.end {
            return (i, idx.saturating_sub(line.start));
        }
    }
    match lines.last() {
        Some(line) => (lines.len() - 1, line.end - line.start),
        None => (0, 0),
    }
}

// ---------------------------------------------------------------------------------------------
// Selections
// ---------------------------------------------------------------------------------------------

/// One rectangle per line the glyph range `start..end` touches, round its glyphs' boxes: pdfium's
/// own spaces and line ends have none, and a glyph it could not measure has an empty one at the
/// page's corner.
fn quads_between(glyphs: &[Glyph], lines: &[Range<usize>], start: usize, end: usize) -> Vec<Rect> {
    lines
        .iter()
        .filter_map(|line| {
            let (lo, hi) = (line.start.max(start), line.end.min(end));
            (lo < hi).then(|| boxed(&glyphs[lo..hi]))?
        })
        .collect()
}

/// The box round these glyphs' boxes, those of no area left out.
pub(super) fn boxed(glyphs: &[Glyph]) -> Option<Rect> {
    let solid = |r: &Rect| r.width() > 0.0 && r.height() > 0.0;
    glyphs
        .iter()
        .map(|g| g.rect)
        .filter(solid)
        .reduce(Rect::union)
}

/// Build an Obsidian-compatible link for a glyph range, plus the quads and text we keep for
/// re-anchoring.
///
/// Takes the page's glyphs rather than reading them: the caller that has a selection on screen
/// already holds them, and [`selection_quads`] has to walk the same lines to paint it again.
///
// ponytail: Obsidian's `selection=a,b,c,d` are PDF.js text-*item* indices with a character
// offset inside each item, and PDF.js segments a page differently from pdfium — there is no
// way to reproduce its numbering from here, so cross-engine fidelity is best-effort: a link we
// emit may land a few characters off when opened in Obsidian, and vice versa. That is why
// `SelectionLink` also carries `quads` and `text`: our own viewer re-anchors from those
// (quads first, text search as the fallback) and treats the numbers as a hint only.
pub fn selection_link(glyphs: &[Glyph], rel_pdf_path: &str, sel: &Selection) -> SelectionLink {
    let start = sel.start.min(glyphs.len());
    let end = sel.end.clamp(start, glyphs.len());
    let lines = line_groups(glyphs);

    let (a, b) = item_offset(&lines, start);
    let (c, d) = item_offset(&lines, end.saturating_sub(1));

    SelectionLink {
        // `d + 1`: PDF.js's end offset is exclusive.
        link: format!(
            "[[{rel_pdf_path}#page={}&selection={a},{b},{c},{}]]",
            sel.page + 1,
            d + 1
        ),
        quads: quads_between(glyphs, &lines, start, end),
        text: glyphs[start..end].iter().map(|g| g.ch).collect(),
    }
}

/// Use selected text as the wikilink alias for display and re-anchoring after document changes.
/// Collapse newlines and drop characters that terminate wikilinks, since they cannot be escaped.
pub fn link_with_alias(link: &str, text: &str) -> String {
    let alias = quoted(text);
    match alias.is_empty() {
        true => link.to_string(),
        false => format!("{}|{alias}]]", link.trim_end_matches("]]")),
    }
}

/// Text as a link's alias quotes it, on one line and without the characters a wikilink ends at.
pub(super) fn quoted(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").replace(['|', '[', ']'], "")
}

/// Each place these glyphs read as `quote` does, put as [`quoted`] puts both: its glyphs, and its
/// quads as [`selection_link`] gives them. Not pdfium's search, which finds no text across the
/// hyphen it joins a word with at a line's end.
fn quoted_quads(glyphs: &[Glyph], quote: &str) -> Vec<(Range<usize>, Vec<Rect>)> {
    let quote = quoted(quote);
    if quote.is_empty() {
        return Vec::new();
    }
    // The page's text as `quoted` puts it, each byte with the glyph it came from.
    let (mut text, mut from, mut space) = (String::new(), Vec::new(), true);
    for (i, g) in glyphs.iter().enumerate() {
        let white = g.ch.is_whitespace();
        if !(white && space) && !matches!(g.ch, '|' | '[' | ']') {
            let ch = if white { ' ' } else { g.ch };
            text.push(ch);
            from.extend(std::iter::repeat_n(i, ch.len_utf8()));
        }
        space = white;
    }
    let lines = line_groups(glyphs);
    (text.match_indices(&quote))
        .map(|(at, found)| {
            let (start, end) = (from[at], from[at + found.len() - 1] + 1);
            (start..end, quads_between(glyphs, &lines, start, end))
        })
        .collect()
}

/// Where a link to these glyphs lands, a note's highlight and a followed link alike: its numbers
/// while they cover the text its `alias` quotes, then that text nearest the line they name, then
/// the numbers alone. `None` where neither finds anything.
///
/// Numbers counted another way, by another engine, against another edition or by accent before it
/// counted lines by pdfium's, can fit the page and cover other text, so they hold only while they
/// cover what the link quotes. Failing its text, they still hold: an alias edited by hand, or
/// Obsidian's `paper, p.3`, quotes nothing on the page.
pub fn locate(
    glyphs: &[Glyph],
    selection: [usize; 4],
    alias: Option<&str>,
) -> Option<(Range<usize>, Vec<Rect>)> {
    let numbered = selection_quads(glyphs, selection);
    let quotes = |range: &Range<usize>| {
        let text: String = glyphs[range.clone()].iter().map(|g| g.ch).collect();
        alias.is_none_or(|alias| quoted(alias) == quoted(&text))
    };
    match numbered {
        Some(found) if quotes(&found.0) => Some(found),
        numbered => alias
            .and_then(|alias| {
                let hits = quoted_quads(glyphs, alias);
                // The link's own line number is still a hint at where on the page it was, even
                // when its numbering no longer fits: the nearest hit to that line, rather than
                // the first on the page, is what a second copy of the same phrase above it used
                // to steal.
                let Some(want) = line_top(glyphs, selection[0]) else {
                    return hits.into_iter().next();
                };
                let distance = |(_, quads): &(Range<usize>, Vec<Rect>)| {
                    quads.first().map_or(f32::MAX, |q| (q.top - want).abs())
                };
                hits.into_iter()
                    .min_by(|a, b| distance(a).total_cmp(&distance(b)))
            })
            .or(numbered),
    }
}

/// The reverse of [`selection_link`]: what `a,b,c,d` covers on this page today.
///
/// `None` when the numbers do not fit the page's lines, which is what a link written against
/// another engine's numbering, or against an edition of the document with different line breaks,
/// looks like. The caller falls back to searching the text the link quotes.
pub fn selection_quads(glyphs: &[Glyph], sel: [usize; 4]) -> Option<(Range<usize>, Vec<Rect>)> {
    let [a, b, c, d] = sel;
    let lines = line_groups(glyphs);
    let (first, last) = (lines.get(a)?, lines.get(c)?);
    let start = first.start + b;
    let end = last.start + d;
    if start > first.end || end > last.end || end <= start {
        return None;
    }
    Some((start..end, quads_between(glyphs, &lines, start, end)))
}

/// The top of the `line`-th visual line of a page, in page points.
///
/// What a selection link's first number means. A link whose numbers no longer fit the document
/// is re-anchored by searching the text it quotes, and that number is all there is to say which
/// of several identical phrases on the page was meant.
pub fn line_top(glyphs: &[Glyph], line: usize) -> Option<f32> {
    let lines = line_groups(glyphs);
    let range = lines.get(line)?.clone();
    glyphs[range].iter().map(|g| g.rect.top).reduce(f32::min)
}

/// The glyphs a double click on glyph `i` selects, as a text view's does: the word it is in,
/// letters, digits and underscores as GtkSourceView reads one, or else the run of other characters
/// between two words, neither going past the line.
pub fn word_at(glyphs: &[Glyph], i: usize) -> Range<usize> {
    let line = line_at(glyphs, i);
    let word = |j: usize| glyphs[j].ch.is_alphanumeric() || glyphs[j].ch == '_';
    let kind = word(i);
    let start = (line.start..i)
        .rev()
        .take_while(|&j| word(j) == kind)
        .last();
    let end = (i + 1..line.end).take_while(|&j| word(j) == kind).last();
    start.unwrap_or(i)..end.unwrap_or(i) + 1
}

/// The glyphs a triple click on glyph `i` selects: its line as pdfium reads the page out, between
/// the line breaks it puts there, which leave out the break as GTK's text view leaves out the
/// newline.
pub fn line_at(glyphs: &[Glyph], i: usize) -> Range<usize> {
    if glyphs.get(i).is_none_or(line_end) {
        return i..i + 1;
    }
    let start = glyphs[..i].iter().rposition(line_end).map_or(0, |b| b + 1);
    let end = glyphs[i..]
        .iter()
        .position(line_end)
        .map_or(glyphs.len(), |n| i + n);
    start..end
}

/// Whether the editor's `\b` falls between `before` and `after`, `None` being the edge of the
/// text: one is a word character and the other is not, by `\w` (letters, digits, marks and `_`),
/// as Match Whole Word reads a buffer (`crate::search::pattern`).
pub(super) fn word_edge(before: Option<char>, after: Option<char>) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\w$").expect("a valid pattern"));
    let word = |c: Option<char>| c.is_some_and(|c| WORD.is_match(c.encode_utf8(&mut [0; 4])));
    word(before) != word(after)
}

/// Whether two quad lists cover the same place, line by line, to half a point.
///
/// What tells an exported highlight from the note link it came from, so a second export writes
/// nothing and the painted overlay steps aside once the annotation is in the file. By lines, since
/// a highlight accent exported before it counted lines by pdfium's (2026-12-23) has a quad a word
/// on a page set as TeX sets one.
pub fn same_quads(a: &[Rect], b: &[Rect]) -> bool {
    let (a, b) = (rows(a), rows(b));
    a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            let close = |p: f32, q: f32| (p - q).abs() < 0.5;
            close(x.left, y.left)
                && close(x.top, y.top)
                && close(x.right, y.right)
                && close(x.bottom, y.bottom)
        })
}

/// Quads joined where they share a line, by more than half the lower one's height, those of no
/// area left out.
fn rows(quads: &[Rect]) -> Vec<Rect> {
    let mut out: Vec<Rect> = Vec::new();
    for q in quads.iter().filter(|q| q.width() > 0.0 && q.height() > 0.0) {
        let shared = |r: &&mut Rect| {
            q.bottom.min(r.bottom) - q.top.max(r.top) > q.height().min(r.height()) / 2.0
        };
        match out.iter_mut().find(shared) {
            Some(row) => *row = row.union(*q),
            None => out.push(*q),
        }
    }
    out
}
