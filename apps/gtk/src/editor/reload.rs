//! Read a tab's file again into its buffer, the reader staying where they are (DESIGN.md, States).

use super::*;

/// In how many places a file read again may differ, and how many of its lines may go, to be brought
/// up to date line by line: each place takes GTK and the edit's followers some 0.2 ms, and GTK is
/// slow to take tagged lines out.
const STRETCHES: usize = 256;
const LINES: usize = 2048;
/// How long a worker looks for the lines a long note read again shares with the one on show.
const COMPARED: Duration = Duration::from_secs(1);

/// A file read again, and what hears how putting it in the tab went ([`Tab::adopt_read`]).
pub(super) type Reload = (
    accent_api::Result<fs::Read>,
    Box<dyn FnOnce(accent_api::Result<Option<fs::Text>>)>,
);

impl Tab {
    /// Replace buffer text without dirtying the tab during loading or a pending write, as no step
    /// Undo takes back.
    ///
    /// Only the lines that differ are, unless they are too many ([`Tab::put_stretches`]).
    ///
    /// Notify the language layer explicitly because `loading` suppresses edit callbacks;
    /// otherwise symbols, folds and diagnostics would remain stale until typing resumes.
    pub fn set_text(self: &Rc<Self>, text: &str) {
        let put = || {
            // A fold is about the text as it was, so it opens until the language layer reads the
            // new.
            fold::unfold_all(self.text_buffer());
            let old = self.text();
            let stretches = accent_core::diff::replaced(&old, text);
            self.put_stretches(&old, stretches, text, false, (0, 0));
            // Where GTK's own replacement leaves the caret, with nothing selected.
            self.buffer.place_cursor(&self.buffer.end_iter());
        };
        self.replacing(put, |tab| tab.analyse_text(false));
    }

    /// Put `text` in for `old`, which the buffer holds and `stretches` tell it from, the reader
    /// staying where they are: every caret and selection, what is folded, the breakpoints and the
    /// paused line on the text they were on. Undo takes it back where it is a `step`, and starts
    /// over otherwise. `read` is the new text read ahead, for one too long to be read and styled
    /// in this turn. Answers where the character at `top` is now.
    pub(super) fn follow_text(
        self: &Rc<Self>,
        old: &str,
        stretches: Vec<(Range<usize>, String)>,
        text: &str,
        step: bool,
        read: Option<highlight::Read>,
        top: i32,
    ) -> i32 {
        let Some(view) = self.view.downcast_ref::<multicaret::View>() else {
            self.set_text(text);
            return top;
        };
        let (folded, carets) = (fold::folded(self.text_buffer()), view.places());
        let folds = folded.len();
        let pairs = [folded, carets].concat();
        let marks = breakpoints::places(self);
        breakpoints::unlist(self, &crate::diff::gone(old, &stretches, &marks));
        let places: Vec<i32> = std::iter::once(top)
            .chain(marks.iter().copied())
            .chain(pairs.iter().flat_map(|(a, b)| [*a, *b]))
            .collect();
        let places = crate::diff::follow(old, &stretches, &places);
        let (marks, pairs) = places[1..].split_at(marks.len());
        let pairs: Vec<(i32, i32)> = pairs.chunks(2).map(|p| (p[0], p[1])).collect();
        let (folded, carets) = pairs.split_at(folds);
        let put = || {
            view.moving_carets(carets, step, || {
                self.put_stretches(old, stretches, text, step, (top, places[0]));
                fold::refold(self.text_buffer(), folded);
            });
            breakpoints::follow(self, marks);
        };
        self.replacing(put, |tab| match read {
            Some(read) => tab.style(read, places[0]),
            None => tab.analyse_text(false),
        });
        places[0]
    }

    /// Whether `stretches` are too many, or take too many lines out, to be put in one by one.
    pub(super) fn whole(stretches: &[(Range<usize>, String)]) -> bool {
        let gone: usize = stretches.iter().map(|(old, _)| old.len()).sum();
        stretches.len() > STRETCHES || gone > LINES
    }

    /// Replace the lines of `old`, what the buffer holds, that `stretches` tell from `text`'s, or
    /// all of them where they are too many: as one `step` of Undo, or with Undo starting over. All
    /// of them go in above the line on `top` of the screen and from it on, apart, with where that
    /// is in either text given: GTK then holds the line where it is as it measures those above.
    fn put_stretches(
        &self,
        old: &str,
        mut stretches: Vec<(Range<usize>, String)>,
        text: &str,
        step: bool,
        top: (i32, i32),
    ) {
        match step {
            true => self.buffer.begin_user_action(),
            false => {
                self.merges.clear();
                self.buffer.begin_irreversible_action();
            }
        }
        if Tab::whole(&stretches) {
            self.replaced.set(self.replaced.get() + 1);
            stretches = crate::diff::halves(old, text, top.0, top.1);
        }
        crate::diff::put_lines(&self.buffer, old, stretches, |_, _| {});
        // Whatever the lines came to: the next save writes what the buffer reads.
        if self.text() != text {
            self.replaced.set(self.replaced.get() + 1);
            let (mut from, mut to) = self.buffer.bounds();
            self.buffer.delete(&mut from, &mut to);
            self.buffer.insert(&mut from, text);
        }
        match step {
            true => self.buffer.end_user_action(),
            false => self.buffer.end_irreversible_action(),
        }
    }

    /// Run `put`, which replaces text without dirtying the tab, and have the new text styled by
    /// `style` and read by all that reads an edit.
    fn replacing(self: &Rc<Self>, put: impl FnOnce(), style: impl FnOnce(&Rc<Self>)) {
        self.save.edits.set(self.save.edits.get() + 1);
        self.loading.set(true);
        put();
        self.loading.set(false);
        style(self);
        self.update_marks();
        lang::changed(self);
    }

    /// Whole-text replacement generation, identifying marks reset by reloads.
    pub fn replaced(&self) -> u32 {
        self.replaced.get()
    }

    /// Whether a long note's reload is on its way, for `ACCENT_BENCH_ANSWER=reload:`.
    #[cfg(feature = "bench")]
    pub fn reloading(&self) -> bool {
        self.reload.borrow().is_some()
    }

    /// Reload a clean tab on a worker, up to `cap` bytes ([`crate::App::read_cap`]), and call `done`
    /// once with the result.
    ///
    /// Large reads must not block watcher handling. Vault files read through `vault`, including
    /// remote paths; loose files read their own local path.
    pub fn reload_keep_cursor(
        self: &Rc<Self>,
        vault: Option<Arc<Vault>>,
        cap: Option<u64>,
        done: impl Fn(accent_api::Result<()>) + 'static,
    ) {
        let (rel, path) = (self.rel(), self.path());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read = crate::work::off_thread("reader", move || match vault {
                Some(vault) if crate::doc::host_file_path(&rel).is_some() => {
                    vault.read_named(crate::doc::host_file_path(&rel).unwrap())
                }
                Some(vault) => vault.read_text_within(&rel, cap),
                None if crate::doc::host_file_path(&rel).is_some() => {
                    Err(Core::Invalid("remote host file has no vault".into()).into())
                }
                None => fs::read_text_within(&path, cap).map_err(Into::into),
            })
            .await;
            let Some(tab) = weak.upgrade() else { return };
            let stopped = || Err(Core::Io("the reader stopped".into()).into());
            let asking = Rc::downgrade(&tab);
            tab.adopt_read(read.unwrap_or_else(stopped), move |read| {
                if let (Ok(Some(_)), Some(tab)) = (&read, asking.upgrade()) {
                    tab.asks_instead();
                }
                done(read.map(drop));
            });
        });
    }

    /// Put what was read of the file in the buffer, unless that holds edits nobody has saved, the
    /// only copy of them. Then `done` hears how that went: with the text where there are such edits
    /// and the buffer is left as it is.
    ///
    /// A long note's is compared, read and counted on a worker, and where too much of it differs
    /// ([`Tab::whole`]) the styling out of sight comes off the old text a slice a turn, so that the
    /// text changes in one short turn. What is out of sight then is styled in idle time. One goes in
    /// after another, so a file written all the time is still followed.
    pub(crate) fn adopt_read(
        self: &Rc<Self>,
        read: accent_api::Result<fs::Read>,
        done: impl FnOnce(accent_api::Result<Option<fs::Text>>) + 'static,
    ) {
        if self.reload.borrow().is_some() {
            let before = self.reload.replace(Some(Some((read, Box::new(done)))));
            if let Some(Some((_, done))) = before {
                done(Ok(None));
            }
            return;
        }
        let text = match read {
            Ok(fs::Read::Text(text)) => text,
            // It stopped being text while we had it open. The buffer keeps the last readable
            // version rather than showing the user a screen of replacement characters.
            Ok(_) => return done(Err(Core::Invalid("not text any more".into()).into())),
            Err(e) => return done(Err(e)),
        };
        if self.save.modified.get() {
            return done(Ok(Some(text)));
        }
        let old = self.text();
        let syntax = match self.flavour() {
            Flavour::Note(syntax) if old.len().max(text.text.len()) > open::LONG => syntax,
            _ => {
                let stretches = accent_core::diff::replaced(&old, &text.text);
                self.adopt_reload(&old, stretches, text, None);
                return done(Ok(None));
            }
        };
        self.reload.replace(Some(None));
        let (changes, etag) = (self.changes.get(), self.save.etag.get());
        let (weak, new) = (Rc::downgrade(self), text.text.clone());
        glib::spawn_future_local(async move {
            let read = crate::work::off_thread("styling", move || {
                let stretches = accent_core::diff::replaced_within(&old, &new, COMPARED);
                let words = crate::statusbar::word_count(&new);
                (old, stretches, words, highlight::Read::new(new, syntax))
            });
            let (read, Some(tab)) = (read.await, weak.upgrade()) else {
                return;
            };
            // A merge or a save has the file as it is now.
            let late = || tab.save.etag.get() != etag;
            let moved = || late() || tab.changes.get() != changes;
            if (read.as_ref()).is_some_and(|(_, stretches, ..)| Tab::whole(stretches)) {
                highlight::strip(&tab.buffer, || tab.on_show(), moved).await;
            }
            let next = tab.reload.take().flatten();
            match read {
                None => done(Err(Core::Io("the reader stopped".into()).into())),
                Some(_) if late() => {
                    tab.reanalyse_long();
                    done(Ok(None));
                }
                Some(_) if moved() || tab.flavour() != Flavour::Note(syntax) => {
                    tab.adopt_read(Ok(fs::Read::Text(text)), done);
                }
                Some((old, stretches, words, read)) => {
                    tab.adopt_reload(&old, stretches, text, Some(read));
                    tab.words.set(Some(words));
                    done(Ok(None));
                }
            }
            match next {
                // The watcher tells of one write more than once.
                Some((Ok(fs::Read::Text(text)), done))
                    if Some(text.etag) == tab.save.etag.get() =>
                {
                    done(Ok(None));
                }
                Some((read, done)) => tab.adopt_read(read, done),
                None => {}
            }
        });
    }

    /// Put a reload's text, which `stretches` tell from `old`, what the buffer holds, in the buffer
    /// and the reader back where they were looking.
    fn adopt_reload(
        self: &Rc<Self>,
        old: &str,
        stretches: Vec<(Range<usize>, String)>,
        text: fs::Text,
        read: Option<highlight::Read>,
    ) {
        let whole = Tab::whole(&stretches);
        self.keeping_top(whole, |top| {
            self.follow_text(old, stretches, &text.text, false, read, top)
        });
        // Read as the file is at open, which a formatter may have indented anew.
        if !self.flavour().is_note() {
            indent::adopt(&self.view, &text.text, self.buffer.language().as_ref());
        }
        self.lossy.set(text.lossy);
        let etag = text.etag;
        self.level_with(text);
        self.mark_clean(etag);
        self.clear_disk_alert();
    }

    /// Run `put`, given the character at the top of the view and answering where it is then, and
    /// leave the page where the reader was looking. The view does that itself where `put` replaces
    /// the `whole` text ([`Tab::put_stretches`]).
    pub(super) fn keeping_top(&self, whole: bool, put: impl FnOnce(i32) -> i32) {
        // Where the page is, measured before lines above it come and go, by the line GTK goes by,
        // the first below what shows through the margin.
        let scrolled = self.view.vadjustment().map_or(0.0, |v| v.value());
        let (top, _) = self.view.line_at_y(scrolled as i32);
        let top_y = self.view.line_yrange(&top).0;
        let shown = top_y >= self.view.visible_rect().y();
        if whole {
            let mark = self.buffer.create_mark(None, &top, true);
            self.scroll_as_measured();
            put(top.offset());
            // On show as it is, so this only measures the lines about it before the next frame,
            // those in the margin too.
            if shown {
                self.view.scroll_mark_onscreen(&mark);
            }
            self.buffer.delete_mark(&mark);
            return;
        }
        let top = put(top.offset());
        // One idle later, because the buffer has only just been replaced: a position measured
        // against lines the view has not laid out yet lands short of the line it was given.
        let (view, buffer) = (self.view.clone(), self.buffer.clone());
        glib::idle_add_local_once(move || {
            let moved = view.line_yrange(&buffer.iter_at_offset(top)).0 - top_y;
            if let Some(vadjustment) = view.vadjustment() {
                vadjustment.set_value(scrolled + f64::from(moved));
            }
        });
    }

    /// Let the view hold the line on its top while all of the text is replaced and the new measured.
    /// It scrolls on by the height each slice of them comes to, before it says the page is that
    /// much taller: cut at the height known until then, the scroll would end on another line.
    fn scroll_as_measured(&self) {
        let Some(adjustment) = self.view.vadjustment() else {
            return;
        };
        let room = adjustment.upper();
        // Called again for what it sets itself, so it sets the same twice over.
        let widen = move |adjustment: &gtk::Adjustment| {
            adjustment.set_upper(adjustment.upper().max(adjustment.value() + room));
        };
        widen(&adjustment);
        let mut widened = Some(adjustment.connect_upper_notify(widen));
        // An idle's turn comes once GTK, whose own goes first, has measured every line, and the
        // styling still to come has it measure them again.
        let (view, buffer) = (self.view.clone(), self.buffer.clone());
        glib::idle_add_local(move || {
            if highlight::busy(&buffer) {
                return glib::ControlFlow::Continue;
            }
            if let Some(widened) = widened.take() {
                adjustment.disconnect(widened);
            }
            // Which has the view say its height again.
            view.queue_allocate();
            glib::ControlFlow::Break
        });
    }
}
