//! A code block's text, set plain by [`super::text`], coloured as the editor colours it
//! (`codeblocks.rs`, whose runs and tags it shares): at once where its language and code have runs
//! kept already, a long one's as its lines go in a slice at a time ([`Slices`]), else once the
//! page's text is all in, a budget a turn, each block as soon as it is highlighted. A restyle gives
//! the tags the theme's looks.

use super::text::Writer;
use super::{Laid, Page};
use crate::codeblocks::{self, BUDGET, Runs};
use accent_core::markdown::{Block, Node};
use gtk::glib;
use gtk::prelude::*;
use pulldown_cmark::{CodeBlockKind, Event, Tag, TagEnd};
use std::cell::RefCell;
use std::ops::Range;
use std::time::Instant;

/// How many of a block's runs are painted at a time, some 10 ms of them: each turn also reads the
/// block's text again and has GTK lay out what it painted, so more turns would cost more in all.
const RUNS: usize = 2048;

/// How many lines of a long block go in first, more than a screen shows, and how many at a time
/// after them.
const HEAD: usize = 256;
const SLICE: usize = 64;

/// The lines of a long code block between its first [`HEAD`] and its last, still to go into a page
/// written from the top, where the block is the last one so far.
pub(super) struct Slices {
    code: String,
    runs: Runs,
    /// The bytes of `code` still to go in.
    rest: Range<usize>,
    /// How many characters of `code` have their colours.
    painted: i32,
}

/// A code block still to be highlighted, or painted to its end.
struct Waiting {
    /// Where its code starts. Right gravity: a block written anew above it leaves it on the code.
    mark: gtk::TextMark,
    language: sourceview5::Language,
    code: String,
    /// How many of its runs are painted.
    painted: usize,
}

thread_local! {
    /// The code blocks the previews have written since a render last settled.
    static WAITING: RefCell<Vec<Waiting>> = RefCell::default();
}

/// The code block in `lang` the writer just put at `range` (offsets from its block's start).
pub(super) fn fence(w: &mut Writer, lang: &str, range: Range<i32>) {
    let Some(language) = language(lang) else {
        return;
    };
    let buffer = &w.page.buffer;
    let start = buffer.iter_at_offset(w.at.offset() - (range.end - range.start));
    let code = buffer.slice(&start, w.at, true).to_string();
    // A sheet's at once, so it is coloured once its text is in: what waits is coloured whenever
    // some page settles, which tells a sheet nothing. Any other's only if its runs are kept.
    let until = w.page.sheet.is_none().then(Instant::now);
    match codeblocks::runs(&language, &code, until) {
        Some(runs) => paint(buffer, &start, &runs),
        None => WAITING.with_borrow_mut(|all| {
            all.push(Waiting {
                mark: buffer.create_mark(None, &start, false),
                language,
                code,
                painted: 0,
            })
        }),
    }
}

/// `laid` as its first lines and its last alone, a block like any other to write, and what goes in
/// between them, where it is a long code block in no other block whose runs are kept.
// ponytail: one in a list or a quote goes in whole, as does one a patch writes; slices for those
// need the writer to stop in the middle of a block.
pub(super) fn long(laid: &Laid) -> Option<(Laid, Slices)> {
    let (mut info, mut code) = (None, String::new());
    for node in &laid.block.nodes {
        match node {
            Node::Event(Event::Start(Tag::CodeBlock(CodeBlockKind::Fenced(of)))) => {
                info = Some(of);
            }
            Node::Event(Event::Text(text)) if info.is_some() => code.push_str(text),
            Node::Event(Event::End(TagEnd::CodeBlock)) | Node::Line { .. } => {}
            _ => return None,
        }
    }
    // As the writer puts it in ([`Writer::text`]).
    let mut code = code.replace('\u{fffc}', "\u{fffd}");
    if !code.ends_with('\n') {
        code.push('\n');
    }
    let head = length(&code, HEAD);
    let last = code[..code.len() - 1].rfind('\n')? + 1;
    let language = language(info?.split_whitespace().next()?)?;
    let runs =
        (head < last).then(|| codeblocks::runs(&language, &code, Some(Instant::now())))??;
    let mut text = Some([&code[..head], &code[last..]].concat());
    let nodes = (laid.block.nodes.iter())
        .filter_map(|node| match node {
            // In no language, for `fence` to leave its colours to `Slices`.
            Node::Event(Event::Start(_)) => Some(Node::Event(Event::Start(Tag::CodeBlock(
                CodeBlockKind::Indented,
            )))),
            Node::Event(Event::Text(_)) => Some(Node::Event(Event::Text(text.take()?.into()))),
            other => Some(other.clone()),
        })
        .collect();
    let block = Block {
        bytes: laid.block.bytes.clone(),
        lines: laid.block.lines.clone(),
        nodes,
    };
    let slices = Slices {
        code,
        runs,
        rest: head..last,
        painted: 0,
    };
    let notes = Vec::new();
    Some((Laid { block, notes }, slices))
}

/// How many bytes the first `lines` lines of `code` are.
fn length(code: &str, lines: usize) -> usize {
    code.split_inclusive('\n').take(lines).map(str::len).sum()
}

impl Slices {
    /// Put the next lines in before the block's last, and colour what is in up to there: whether
    /// the block is whole. Asked for the first time as the block is written, so no line shows
    /// plain but the last, which a screen of lines keeps out of sight until its turn.
    pub(super) fn turn(&mut self, page: &Page) -> bool {
        let buffer = &page.buffer;
        let start = (page.shown.borrow().last()).map(|block| buffer.iter_at_mark(&block.mark));
        let Some(start) = start.map(|start| start.offset()) else {
            return true;
        };
        let next = self.rest.start + length(&self.code[self.rest.clone()], SLICE);
        let mut at = buffer.end_iter();
        at.backward_char();
        at.set_line_offset(0);
        let line = at.line();
        // In the tags of the lines above and below it.
        buffer.insert(&mut at, &self.code[self.rest.start..next]);
        let end = at.offset();
        crate::wrap::char_wrap(buffer, line, at.line());
        self.rest.start = next;
        let to = match self.rest.is_empty() {
            true => i32::MAX,
            false => end - start,
        };
        let first = self
            .runs
            .partition_point(|(run, _)| run.end <= self.painted);
        let runs: Vec<_> = (self.runs[first..].iter())
            .take_while(|(run, _)| run.start < to)
            .map(|(run, name)| (run.start.max(self.painted)..run.end.min(to), name.clone()))
            .collect();
        paint(buffer, &buffer.iter_at_offset(start), &runs);
        self.painted = to;
        #[cfg(feature = "bench")]
        SLICED.set(SLICED.get() + 1);
        self.rest.is_empty()
    }
}

/// The language as the editor reads a fence's: `rust` of `rust,ignore`.
fn language(name: &str) -> Option<sourceview5::Language> {
    codeblocks::language(name.split([',', '{']).next().unwrap_or_default())
}

/// The theme changed: the code's tags take its looks.
pub(super) fn restyle(page: &Page) {
    codeblocks::restyle(&page.buffer);
}

/// A render is all in: highlight the blocks written meanwhile, the first first, and colour each
/// that is still on show as it was written, [`BUDGET`] a turn. Started here rather than from an
/// idle below the render's, which a busy window (its watchers, a terminal's output) may never let
/// run.
pub(super) fn settled() {
    let mut waiting = WAITING.take();
    if waiting.is_empty() {
        return;
    }
    // Taken from the end.
    waiting.reverse();
    #[cfg(feature = "bench")]
    COLOURING.set(COLOURING.get() + 1);
    glib::idle_add_local(move || {
        let until = Instant::now() + BUDGET;
        while Instant::now() < until
            && let Some(block) = waiting.last_mut()
        {
            if block.turn(until) {
                waiting.pop();
            }
        }
        if !waiting.is_empty() {
            return glib::ControlFlow::Continue;
        }
        #[cfg(feature = "bench")]
        COLOURING.set(COLOURING.get() - 1);
        glib::ControlFlow::Break
    });
}

#[cfg(feature = "bench")]
thread_local! {
    static COLOURING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "bench")]
thread_local! {
    /// How many slices of long code blocks went in, for `ACCENT_BENCH_PREVIEW=render`.
    pub static SLICED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether code a render wrote is still to be coloured, for `ACCENT_BENCH_PREVIEW=time:`.
#[cfg(feature = "bench")]
pub fn colouring() -> bool {
    COLOURING.get() > 0
}

impl Waiting {
    /// Highlight the block, then paint its runs, until `until`: whether it is done with. So it is
    /// too once its code is no longer on show where it was written, asked again each turn: a render
    /// that wrote it anew coloured it itself. Highlighted again if the runs kept were dropped
    /// meanwhile.
    fn turn(&mut self, until: Instant) -> bool {
        let Some(buffer) = self.mark.buffer() else {
            return true;
        };
        let Some(runs) = codeblocks::runs(&self.language, &self.code, Some(until)) else {
            return false;
        };
        let start = buffer.iter_at_mark(&self.mark);
        let mut end = start;
        end.forward_chars(self.code.chars().count() as i32);
        if buffer.slice(&start, &end, true) == self.code {
            for some in runs[self.painted..].chunks(RUNS) {
                paint(&buffer, &start, some);
                self.painted += some.len();
                // After a slice, so that each turn gets on however long the look above took.
                if self.painted < runs.len() && Instant::now() >= until {
                    return false;
                }
            }
        }
        buffer.delete_mark(&self.mark);
        true
    }
}

/// Lend each run's look to the code starting at `start`.
fn paint(buffer: &gtk::TextBuffer, start: &gtk::TextIter, runs: &[(Range<i32>, String)]) {
    let table = buffer.tag_table();
    let at = |offset: i32| buffer.iter_at_offset(start.offset() + offset);
    for (range, name) in runs.iter() {
        if let Some(tag) = codeblocks::tag(&table, name) {
            buffer.apply_tag(&tag, &at(range.start), &at(range.end));
        }
    }
}
