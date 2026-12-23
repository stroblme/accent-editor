//! A code block's text, set plain by [`super::text`], coloured as the editor colours it
//! (`codeblocks.rs`, whose runs and tags it shares): at once where its language and code have runs
//! kept already, else once the page's text is all in, a budget a turn, each block as soon as it is
//! highlighted. A restyle gives the tags the theme's looks.

use super::Page;
use super::text::Writer;
use crate::codeblocks::{self, BUDGET};
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::ops::Range;
use std::time::Instant;

/// How many of a block's runs are painted at a time, some 10 ms of them: each turn also reads the
/// block's text again and has GTK lay out what it painted, so more turns would cost more in all.
const RUNS: usize = 2048;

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
    // The language as the editor reads a fence's: `rust` of `rust,ignore`.
    let name = lang.split([',', '{']).next().unwrap_or_default();
    let Some(language) = codeblocks::language(name) else {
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
