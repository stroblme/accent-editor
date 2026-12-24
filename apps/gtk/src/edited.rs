//! Where a buffer was edited since it was last read, so a long text is not read whole again for
//! every pause in the typing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gtk::prelude::*;

/// How many characters lie before the first edit of a buffer since it was last read, and after the
/// last one.
#[derive(Default)]
pub struct Edited(Cell<Option<(i32, i32)>>);

impl Edited {
    /// `buffer`'s edits, counted from now on ahead of each landing.
    pub fn tracking(buffer: &sourceview5::Buffer) -> Rc<Edited> {
        let edited = Rc::new(Edited::default());
        let e = edited.clone();
        buffer.connect_insert_text(move |buffer, at, _| {
            e.edit(at.offset(), buffer.char_count() - at.offset());
        });
        let e = edited.clone();
        buffer.connect_delete_range(move |buffer, from, to| {
            e.edit(from.offset(), buffer.char_count() - to.offset());
        });
        edited
    }

    fn edit(&self, before: i32, after: i32) {
        let (b, a) = self.0.get().unwrap_or((before, after));
        self.0.set(Some((b.min(before), a.min(after))));
    }

    /// What was edited, `None` where nothing was.
    pub fn get(&self) -> Option<(i32, i32)> {
        self.0.get()
    }

    /// [`Edited::get`], counting from here again.
    pub fn take(&self) -> Option<(i32, i32)> {
        self.0.take()
    }
}

/// A buffer's text as it was last asked for. GTK walks every line of a buffer to copy it, 12 ms for
/// a 1 MB note, so only what was edited since is read from it again.
pub struct Kept {
    /// The text and how many characters it has, `None` before it is first asked for.
    text: RefCell<Option<(String, i32)>>,
    edited: Rc<Edited>,
}

impl Kept {
    /// For `buffer`, its edits counted from now on.
    pub fn tracking(buffer: &sourceview5::Buffer) -> Kept {
        Kept {
            text: RefCell::default(),
            edited: Edited::tracking(buffer),
        }
    }

    /// Take `text`, all of the buffer's as it is now, read already.
    pub fn hold(&self, text: String) {
        let chars = text.chars().count() as i32;
        self.text.replace(Some((text, chars)));
        self.edited.take();
    }

    /// All of `buffer`'s text as it is now.
    pub fn text(&self, buffer: &sourceview5::Buffer) -> String {
        let (mut kept, len) = (self.text.borrow_mut(), buffer.char_count());
        let (text, chars) = kept.get_or_insert_default();
        // The first time it is all read, as after an edit over all of it.
        let edited = match self.edited.take() {
            edited if *chars > 0 => edited,
            _ => Some((0, 0)),
        };
        if let Some((before, after)) = edited {
            let from = buffer.iter_at_offset(before);
            let middle = buffer.text(&from, &buffer.iter_at_offset(len - after), true);
            splice(text, before as usize..(*chars - after) as usize, &middle);
            *chars = len;
        }
        debug_assert!(
            *text == crate::highlight::text(buffer),
            "the kept text went stale"
        );
        text.clone()
    }
}

/// Put `with` in place of the characters `range` of `text`.
fn splice(text: &mut String, range: std::ops::Range<usize>, with: &str) {
    let byte_of = |text: &str, chars: usize| {
        let mut rest = text.chars();
        if let Some(last) = chars.checked_sub(1) {
            rest.nth(last);
        }
        text.len() - rest.as_str().len()
    };
    let start = byte_of(text, range.start);
    let end = start + byte_of(&text[start..], range.len());
    text.replace_range(start..end, with);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A text read again only between its edits is the text they left, whatever they were.
    #[test]
    fn a_kept_text_takes_in_what_was_edited() {
        let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed as usize % n
        };
        let words = ["", "a", "é", "日本", "🦀\n", "one\ntwo"];
        for _ in 0..2_000 {
            let mut now: Vec<char> = (0..below(6))
                .flat_map(|_| words[below(6)].chars())
                .collect();
            let (mut kept, mut chars) = (now.iter().collect::<String>(), now.len());
            for _ in 0..3 {
                let edited = Edited::default();
                for _ in 0..below(4) {
                    let from = below(now.len() + 1);
                    let to = from + below(now.len() - from + 1);
                    edited.edit(from as i32, (now.len() - to) as i32);
                    now.splice(from..to, words[below(6)].chars());
                }
                if let Some((before, after)) = edited.take() {
                    let (before, after) = (before as usize, after as usize);
                    let middle: String = now[before..now.len() - after].iter().collect();
                    splice(&mut kept, before..chars - after, &middle);
                    chars = now.len();
                }
                assert_eq!(kept, now.iter().collect::<String>());
            }
        }
    }
}
