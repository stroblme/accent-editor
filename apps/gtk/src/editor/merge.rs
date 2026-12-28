//! Merge what was written to a tab's file outside into its unsaved edits (DESIGN.md, States).

use super::*;
use crate::conflict;
use crate::widgets::{Debounce, FADE_MS};

/// How long the lines a merge put in stay tinted (DESIGN.md, Motion).
const SHOWN: Duration = Duration::from_secs(3);

/// A merge, which is one step of Undo. The file is known by another version on either side of it.
struct Merge {
    /// The buffer's text before the step, and after it.
    ours: Digest,
    merged: Digest,
    /// What [`SaveState::etag`] and [`SaveState::digest`] are on the side the buffer is not on.
    file: (Option<Etag>, Option<Digest>),
    /// Whether Undo has taken it back, and if so whether the banner was up before that.
    undone: Option<bool>,
    /// Whether it put the whole text in anew, which Undo and Redo of it then do too.
    whole: bool,
}

/// A tab's merges since Undo last started over, and the tint on the lines the last put in.
pub(super) struct Merges {
    buffer: sourceview5::Buffer,
    steps: RefCell<Vec<Merge>>,
    /// The text and where the breakpoints and the paused line are in it, as Undo or Redo is about
    /// to put the whole text in anew ([`Tab::merge_stepping`]).
    places: RefCell<Option<(String, Vec<i32>)>>,
    tag: gtk::TextTag,
    shown: Debounce,
    fade: Rc<RefCell<Option<adw::TimedAnimation>>>,
}

impl Merges {
    pub(super) fn new(buffer: &sourceview5::Buffer) -> Merges {
        let tag = gtk::TextTag::new(Some("merged"));
        buffer.tag_table().add(&tag);
        Merges {
            buffer: buffer.clone(),
            steps: RefCell::default(),
            places: RefCell::default(),
            tag,
            shown: Debounce::new(SHOWN),
            fade: Rc::default(),
        }
    }

    /// Undo starts over, and with it every merge it could take back.
    pub(super) fn clear(&self) {
        self.steps.borrow_mut().clear();
    }

    /// Take the tint off at once.
    fn hide(&self) {
        self.shown.cancel();
        if let Some(fade) = self.fade.take() {
            fade.skip();
        }
        let (start, end) = self.buffer.bounds();
        self.buffer.remove_tag(&self.tag, &start, &end);
    }

    /// Tint `put` as a conflict's incoming side is for [`SHOWN`], and then fade it out, which
    /// libadwaita skips with animations off.
    fn show(&self, view: &sourceview5::View, put: &[Range<i32>]) {
        // One still fading would take the tag off the new lines too.
        if let Some(fade) = self.fade.take() {
            fade.skip();
        }
        let page = highlight::page(adw::StyleManager::default().is_dark());
        let (tint, _) = conflict::tints(view.color(), page)[2];
        self.tag.set_paragraph_background_rgba(Some(&tint));
        for range in put {
            let at = |offset| self.buffer.iter_at_offset(offset);
            self.buffer
                .apply_tag(&self.tag, &at(range.start), &at(range.end));
        }
        let (tag, buffer) = (self.tag.clone(), self.buffer.downgrade());
        let (view, playing) = (view.downgrade(), self.fade.clone());
        self.shown.call(move || {
            let Some(view) = view.upgrade() else { return };
            let fading = tag.clone();
            let target = adw::CallbackAnimationTarget::new(move |left| {
                let tint = tint.with_alpha(tint.alpha() * left as f32);
                fading.set_paragraph_background_rgba(Some(&tint));
            });
            let fade = adw::TimedAnimation::new(&view, 1.0, 0.0, FADE_MS, target);
            fade.set_easing(adw::Easing::EaseOutCubic);
            fade.connect_done(move |_| {
                if let Some(buffer) = buffer.upgrade() {
                    buffer.remove_tag(&tag, &buffer.start_iter(), &buffer.end_iter());
                }
            });
            playing.replace(Some(fade.clone()));
            fade.play();
        });
    }
}

/// The merge an Undo, or a Redo where `back` is false, takes next.
fn next(steps: &mut [Merge], back: bool) -> Option<&mut Merge> {
    match back {
        true => steps.iter_mut().rfind(|step| step.undone.is_none()),
        false => steps.iter_mut().find(|step| step.undone.is_some()),
    }
}

impl Tab {
    /// Put what `theirs`, the file as its writer left it, changed of the text last read or saved
    /// into the unsaved edits, as one step of Undo ([`Tab::merge_stepped`]), and save the two a
    /// pause later, over that version of the file alone. Answers whether any line went in, or
    /// `None`, with nothing done, where a change of one meets a change of the other.
    pub(crate) fn merge_outside(self: &Rc<Self>, theirs: fs::Text) -> Option<bool> {
        // What could not be read of it would be written back as something else.
        if theirs.lossy {
            return None;
        }
        let old = self.text();
        // The spaces a save takes off are no edit, on whichever side they are.
        let read = |text: &str| fs::for_disk(text, false, self.strips());
        let base = read(&self.base.borrow());
        let stretches = accent_core::diff::merge(&base, &read(&old), &read(&theirs.text))?;
        let put = diff::put_at(&old, &stretches);
        if !put.is_empty() {
            let text = accent_core::diff::replace_lines(&old, &stretches);
            let replaced = self.replaced();
            let whole = Tab::whole(&stretches);
            self.keeping_top(whole, |top| {
                self.follow_text(&old, stretches, &text, true, None, top)
            });
            self.merges.show(&self.view, &put);
            self.merges.steps.borrow_mut().push(Merge {
                ours: fs::digest(&old),
                merged: fs::digest(&text),
                file: (self.save.etag.get(), self.save.digest.get()),
                undone: None,
                whole: self.replaced() != replaced,
            });
        }
        let etag = theirs.etag;
        self.level_with(theirs);
        match Some(fs::digest(&self.for_disk())) == self.save.digest.get() {
            true => self.mark_clean(etag),
            false => self.schedule_autosave(),
        }
        self.on_edited.emit(self);
        Some(!put.is_empty())
    }

    /// Whether the text the next merge starts from is what the file held as it was last read or
    /// written. `ACCENT_BENCH_ANSWER=merge:` only.
    #[cfg(feature = "bench")]
    pub fn base_is_known(&self) -> bool {
        let base = fs::for_disk(&self.base.borrow(), self.crlf.get(), false);
        Some(fs::digest(&base)) == self.save.digest.get()
    }

    /// Undo is about to take a step `back`, or Redo one forward. A merge that put the whole text in
    /// anew leaves every mark at the start of it either way, so where they are is kept until
    /// [`merge_stepped`](Self::merge_stepped) puts them back on their lines.
    pub(super) fn merge_stepping(&self, back: bool) {
        let whole = next(&mut self.merges.steps.borrow_mut(), back).is_some_and(|step| step.whole);
        let places = whole.then(|| (self.text(), breakpoints::places(self)));
        self.merges.places.replace(places);
    }

    /// Undo has taken a step `back`, or Redo one forward. Where that step is a merge, the file is
    /// known by the version it was on that side of it: before the merge that is one the file has
    /// moved on from, so the banner asks and nothing is saved over the lines that went.
    pub(super) fn merge_stepped(self: &Rc<Self>, back: bool) {
        let places = self.merges.places.take();
        let mut steps = self.merges.steps.borrow_mut();
        let Some(step) = next(&mut steps, back) else {
            return;
        };
        let text = self.text();
        if fs::digest(&text) != if back { step.ours } else { step.merged } {
            return;
        }
        if let Some((old, places)) = places {
            let stretches = accent_core::diff::replaced(&old, &text);
            breakpoints::follow(self, &crate::diff::follow(&old, &stretches, &places));
        }
        self.merges.hide();
        let asked = step.undone.take();
        step.undone = back.then(|| self.save.disk_changed.get());
        let (etag, digest) = step.file;
        step.file = (
            self.save.etag.replace(etag),
            self.save.digest.replace(digest),
        );
        drop(steps);
        if back {
            self.asks_instead();
        } else if asked == Some(false) {
            self.save.disk_changed.set(false);
            self.clear_disk_alert();
            self.schedule_autosave();
        }
    }

    /// A write landed, of all the buffer holds where it is `clean`: it answered for a merge that
    /// is undone, and for one whose lines were taken out by hand.
    pub(crate) fn merges_saved(&self, clean: bool) {
        self.awaited.cancel();
        let mut steps = self.merges.steps.borrow_mut();
        if steps.is_empty() {
            return;
        }
        let text = clean.then(|| fs::digest(&self.text()));
        steps.retain(|step| step.undone.is_none() && Some(step.ours) != text);
    }
}
