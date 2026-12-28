//! The syntax a file's links, tags and headings are written in, for what reads them alike in
//! either: the index, the notes provider, a move's or a Save As's link updates and a jump to an
//! anchor. A `match` per call, so another syntax is one more arm in each.

use crate::markdown::{Macros, Span};
use crate::{markdown, org, path};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Markdown,
    Org,
}

impl Syntax {
    /// Org for an `.org` file, markdown for any other: a note, or whatever else is read as one.
    pub fn of(rel: &str) -> Syntax {
        match path::is_org(rel) {
            true => Syntax::Org,
            false => Syntax::Markdown,
        }
    }

    pub fn analyze(self, text: &str) -> markdown::Analysis {
        match self {
            Syntax::Markdown => markdown::analyze(text),
            Syntax::Org => org::analyze(text),
        }
    }

    /// [`analyze`](Self::analyze), and where the note may be cut to read a part of it alone.
    pub fn analyze_cut(self, text: &str) -> (markdown::Analysis, Cuts) {
        match self {
            Syntax::Markdown => markdown::analyze_cut(text),
            Syntax::Org => org::analyze_cut(text),
        }
    }

    /// The blocks `text`'s page shows, its formulas read after `macros` ([`markdown::page`]).
    pub fn page<'t>(self, text: &'t str, macros: &Macros) -> Vec<markdown::Block<'t>> {
        match self {
            Syntax::Markdown => markdown::page(text, macros),
            Syntax::Org => org::page(text, macros),
        }
    }

    /// The preview's HTML of `text`, the note at `rel` ([`markdown::to_html_of`]).
    pub fn to_html(self, text: &str, rel: &str, macros: &Macros) -> String {
        match self {
            Syntax::Markdown => markdown::to_html_of(text, rel, macros),
            Syntax::Org => org::to_html_of(text, rel, macros),
        }
    }

    /// `text`, the note at `rel`, as an exported file holds it ([`markdown::to_html_file`]).
    pub fn to_html_file(self, text: &str, rel: &str, macros: &Macros) -> String {
        match self {
            Syntax::Markdown => markdown::to_html_file(text, rel, macros),
            Syntax::Org => org::to_html_file(text, rel, macros),
        }
    }

    /// What a click on the box of the task on line `line` of `text` writes
    /// ([`markdown::click_box`]).
    pub fn click_box(self, text: &str, line: u32) -> Option<(usize, char)> {
        match self {
            Syntax::Markdown => markdown::click_box(text, line),
            Syntax::Org => org::click_box(text, line),
        }
    }

    /// The `id` `text`'s page gives what `anchor` names ([`markdown::anchor_id`]).
    pub fn anchor_id(self, text: &str, anchor: &str) -> Option<String> {
        match self {
            Syntax::Markdown => markdown::anchor_id(text, anchor),
            Syntax::Org => org::anchor_id(text, anchor),
        }
    }

    /// The blocks of code `text` names a language for ([`markdown::code_blocks`]).
    pub fn code_blocks(self, text: &str) -> Vec<markdown::CodeBlock> {
        match self {
            Syntax::Markdown => markdown::code_blocks(text),
            Syntax::Org => org::code_blocks(text),
        }
    }

    /// The text of a file a move took from `src_old` to `src_new` with its links pointing again
    /// at what they named, or `None` when none has to change ([`markdown::rewrite_moved`]).
    pub fn rewrite_moved(
        self,
        text: &str,
        src_old: &str,
        src_new: &str,
        targets: &HashMap<String, String>,
        moves: &HashMap<String, String>,
    ) -> Option<String> {
        match self {
            Syntax::Markdown => markdown::rewrite_moved(text, src_old, src_new, targets, moves),
            Syntax::Org => org::rewrite_moved(text, src_old, src_new, targets, moves),
        }
    }

    /// The key of every path `text` spells from `src` ([`markdown::path_link_keys`]).
    pub fn path_link_keys(self, text: &str, src: &str) -> Vec<String> {
        match self {
            Syntax::Markdown => markdown::path_link_keys(text, src),
            Syntax::Org => org::path_link_keys(text, src),
        }
    }
}

/// What reading a whole note leaves for reading a few of its blocks alone once it is edited, as
/// the whole note would have them: the lines nothing above reaches past, a block of markdown's page
/// after a blank line or an ATX heading, or an org heading, and what the rest of the note gives a
/// part its meaning by. A note without one, a conflict's say, is read whole.
#[derive(Debug, Clone, Default)]
pub struct Cuts {
    /// Where those lines start, in bytes, or in whatever else [`scaled`](Self::scaled) made them.
    starts: Vec<usize>,
    /// Where the last line starts that closes a front matter block opened anywhere above it.
    closes: Option<usize>,
    /// How long the note is.
    len: usize,
    /// What gives the rest of the note its meaning from where it stands, as text that does so from
    /// above: a label's definition, or a `#+TODO` line.
    named: Vec<(usize, String)>,
}

/// The part of an edited note that says how one of its lines is styled.
#[derive(Debug, PartialEq, Eq)]
pub struct Part {
    pub range: Range<usize>,
    /// Where it ended before the edits, `None` for one that ends with the note.
    ended: Option<usize>,
}

impl Cuts {
    pub(crate) fn new(
        starts: Vec<usize>,
        closes: Option<usize>,
        len: usize,
        named: Vec<(usize, String)>,
    ) -> Cuts {
        Cuts {
            starts,
            closes,
            len,
            named,
        }
    }

    /// These with every place in the text given as `to` has it, characters say.
    pub fn scaled(mut self, to: impl Fn(usize) -> usize) -> Cuts {
        self.starts.iter_mut().for_each(|at| *at = to(*at));
        self.named.iter_mut().for_each(|(at, _)| *at = to(*at));
        self.closes = self.closes.map(&to);
        self.len = to(self.len);
        self
    }

    /// The part to read for `line` of the note, now `len` long and edited since these were found
    /// with only its first `before` and last `after` left as they were: the blocks holding the line
    /// and the edits, and one either side, whose own first lines are then as they were too.
    pub fn part(&self, line: Range<usize>, (before, after): (usize, usize), len: usize) -> Part {
        let above = self
            .starts
            .partition_point(|&s| s <= line.start.min(before));
        let start = above.checked_sub(2).map_or(0, |i| self.starts[i]);
        // Where a line past the edits, `s` here, is now.
        let now = |s: usize| s + len - self.len;
        let below = (self.starts).partition_point(|&s| s + after <= self.len || now(s) <= line.end);
        let ended = self.starts.get(below + 1).copied();
        Part {
            range: start..ended.map_or(len, now),
            ended,
        }
    }

    /// The spans of `text`, the note's `part`, its bytes counted from the part's start.
    pub fn spans(&self, syntax: Syntax, text: &str, part: &Part) -> Vec<Span> {
        let below = |at: usize| part.ended.is_some_and(|end| at >= end);
        let mut note: String = (self.named.iter())
            .filter(|(at, _)| *at < part.range.start || below(*at))
            .map(|(_, named)| named.as_str())
            .collect();
        // A rule, which no block below it reaches past.
        if syntax == Syntax::Markdown && !note.is_empty() {
            note.push_str("***\n\n");
        }
        let from = note.len();
        note.push_str(text);
        // What closes a front matter block opened in the part, and is a rule otherwise.
        if self.closes.is_some_and(below) {
            note.push_str("\n\n---\n");
        }
        (syntax.analyze(&note).spans.into_iter())
            .filter(|span| span.range.start >= from)
            .map(|span| Span {
                range: span.range.start - from..span.range.end - from,
                style: span.style,
            })
            .collect()
    }
}

/// Where `anchor` lands in `text`, the text of `rel`, by the file it lands in whichever syntax the
/// link was written in, as a heading's anchor is: a `/regexp/` its first match in any file, as an
/// org link's search names one ([`org::Search`]), else an org file's target, heading or custom ID
/// ([`org::anchor_range`]) and any other file's heading or block ([`markdown::anchor_range`]).
pub fn anchor_range(rel: &str, text: &str, anchor: &str) -> Option<Range<usize>> {
    match org::Search::of(anchor) {
        search @ org::Search::Regex(_) => search.in_text(text),
        _ if path::is_org(rel) => org::anchor_range(text, anchor),
        _ => markdown::anchor_range(text, anchor),
    }
}

/// What `anchor` looks for in `rel`, read as [`anchor_range`] reads it, for saying it is not there:
/// "heading Intro", "block ^id", "match for /re/".
pub fn looked_for(rel: &str, anchor: &str) -> String {
    match org::Search::of(anchor) {
        search @ org::Search::Regex(_) => search.to_string(),
        search if path::is_org(rel) => search.to_string(),
        _ if anchor.trim_start().starts_with('^') => format!("block {anchor}"),
        _ => format!("heading {anchor}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A regexp matches in any file, and the rest is read as the file reads an anchor: an org
    /// file's custom ID, target or heading, a markdown note's heading or block.
    #[test]
    fn an_anchor_is_read_as_the_file_it_lands_in_reads_one() {
        let at = |rel: &str, text: &'static str, anchor: &str| {
            anchor_range(rel, text, anchor).map(|r| &text[r])
        };
        assert_eq!(at("main.c", "int a;\nint b;\n", "/T B/"), Some("t b"));
        assert_eq!(at("x.md", "# 2\nb\n", "2"), Some("# 2"));
        assert_eq!(looked_for("x.org", "#id"), "heading with CUSTOM_ID id");
        assert_eq!(looked_for("x.md", "^id"), "block ^id");
        assert_eq!(looked_for("x.md", "2"), "heading 2");
    }

    /// The spans of `text` over its line holding the byte `at`, as the whole of it gives them and
    /// as the part read for that line does, and how much that part holds: `text` is a note `cuts`
    /// were found in, edited but for its first `before` and last `after` bytes. `None` where an
    /// edit hid a definition outside the part, in a fence opened above it say, which the next full
    /// pass tells.
    fn both(
        syntax: Syntax,
        cuts: &Cuts,
        text: &str,
        at: usize,
        kept: (usize, usize),
    ) -> Option<([Vec<Span>; 2], usize)> {
        let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
        let end = text[at..].find('\n').map_or(text.len(), |i| at + i);
        let on_line = |spans: Vec<Span>, from: usize| {
            (spans.into_iter())
                .map(|s| Span {
                    range: (s.range.start + from).max(start)..(s.range.end + from).min(end),
                    style: s.style,
                })
                .filter(|s| s.range.start < s.range.end)
                .collect()
        };
        let part = cuts.part(start..end, kept, text.len());
        let (whole, now) = syntax.analyze_cut(text);
        let mut outside = (cuts.named.iter())
            .filter(|(at, _)| *at < part.range.start || part.ended.is_some_and(|end| *at >= end));
        if !outside.all(|(_, named)| now.named.iter().any(|(_, n)| n == named)) {
            return None;
        }
        let spans = cuts.spans(syntax, &text[part.range.clone()], &part);
        let read = [on_line(whole.spans, 0), on_line(spans, part.range.start)];
        Some((read, part.range.len()))
    }

    /// Notes put together of every block there is, each edited a few times at random as a typist
    /// would and with whole marks: the line edited last, or any other, is styled from its part as
    /// it is from the whole note.
    #[test]
    fn a_line_reads_the_same_from_its_part_as_from_the_whole_note() {
        const MARKDOWN: &[&str] = &[
            "Prose with **bold**, [label], [x][Other Label] and #tag,\nover two lines [^f](u).\n",
            "# Heading\n",
            "Setext\n===\n",
            "```rust\nfn a() {}\n\n# not a heading\n```\n",
            "    indented\n\n    code\n",
            "- item\n- [ ] task\n\n  more of it\n\n- item\n",
            "1. one\n   ```\n   code\n   ```\n",
            "- one\n  - deep\n- two\nlazily on\n- three\n  ---\n- four\n",
            "7) seven\n8) eight\n\n   # in it\n9) nine\n",
            "> quote\nlazily on\n>\n> more\n",
            "| a | b |\n| --- | --- |\n| [label] | *c* |\n",
            "<!-- a comment\n\nover blocks -->\n",
            "<div>\nhtml\n</div>\n",
            "$$\nx = 1\n$$\n",
            "[label]: https://example.org\n",
            "[other label]: <x> \"title\"\n",
            "[^f]: a footnote\n\n    more of it\n",
            "---\n",
            "---\nkey: value\n---\n",
            "***\n",
            "\n",
        ];
        const ORG: &[&str] = &[
            "Prose with *bold*, [[link]] and =code=\n",
            "* TODO Heading :tag:\n",
            "** NEXT Heading\n",
            "#+TODO: NEXT WAIT | DONE\n",
            "#+begin_src rust\nfn a() {}\n#+end_src\n",
            ":PROPERTIES:\n:ID: 1\n:END:\n",
            "- item\n",
            ": fixed\n",
            "# comment\n",
            "\n",
        ];
        const TYPED: &[&str] = &[
            "x",
            " ",
            "    ",
            "\n",
            "\n\n",
            "#",
            "# ",
            "*",
            "**",
            "`",
            "```",
            "```\n",
            "~~~",
            ">",
            "> ",
            "- ",
            "1. ",
            "|",
            "| --- |",
            "[",
            "]",
            "[label]",
            "[^f]",
            "]: x",
            "<!--",
            "-->",
            "<div>",
            "$$",
            "---",
            "---\n",
            "===",
            "\\",
            "* ",
            "#+begin_src\n",
            "#+end_src",
            ":END:",
            "TODO ",
        ];
        // xorshift, so that a failure comes back.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut pick = move |below: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % below as u64) as usize
        };
        let mut hidden = 0;
        for round in 0..2_000 {
            let (syntax, blocks) = match round % 4 {
                0 => (Syntax::Org, ORG),
                _ => (Syntax::Markdown, MARKDOWN),
            };
            let mut text = String::new();
            for _ in 0..3 + pick(12) {
                let block = blocks[pick(blocks.len())];
                // Of a label defined twice the parser tells the first place alone.
                if !(block.starts_with('[') && text.contains(block)) {
                    text.push_str(block);
                }
                text.push_str(["", "\n"][pick(2)]);
            }
            let (was, cuts) = (text.clone(), syntax.analyze_cut(&text).1);
            let (mut kept, mut at) = ((text.len(), text.len()), pick(text.len()));
            for _ in 0..1 + pick(3) {
                if pick(3) == 0 {
                    at = pick(text.len() + 1);
                }
                let cut = match pick(3) {
                    0 => (text.len() - at).min(pick(5)),
                    _ => 0,
                };
                kept = (kept.0.min(at), kept.1.min(text.len() - at - cut));
                let typed = TYPED[pick(TYPED.len())];
                text.replace_range(at..at + cut, typed);
                at += typed.len();
            }
            for at in [at, pick(text.len() + 1)] {
                let Some(([whole, part], _)) = both(syntax, &cuts, &text, at, kept) else {
                    hidden += 1;
                    continue;
                };
                assert_eq!(
                    whole, part,
                    "round {round}, byte {at} of {text:?}, was {was:?}"
                );
            }
        }
        assert!(hidden < 200, "{hidden} lines not compared");
    }

    #[test]
    fn a_line_of_a_long_note_is_read_with_a_few_blocks_alone() {
        let text = "Some prose.\n\n```\ncode\n```\n\n".repeat(1000);
        let cuts = Syntax::Markdown.analyze_cut(&text).1;
        let at = text.len() / 2;
        let kept = (at, text.len() - at);
        let (_, read) = both(Syntax::Markdown, &cuts, &text, at, kept).unwrap();
        assert!(read < 100, "{read} bytes");
        // And of one that is a single list with its items.
        let text = "- an item\n  of two lines\n".repeat(1000);
        let cuts = Syntax::Markdown.analyze_cut(&text).1;
        let kept = (at, text.len() - at);
        let (_, read) = both(Syntax::Markdown, &cuts, &text, at, kept).unwrap();
        assert!(read < 150, "{read} bytes");
    }
}
