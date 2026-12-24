//! Paste a single address over selected note text as `[selection](address)`, or org's
//! `[[address][selection]]` in an org note, and formatted text another application copied or
//! drags in as the Markdown or org it reads as. `Ctrl+Shift+V` bypasses both (DESIGN.md, Editing).

use super::{Flavour, Syntax, Tab};
use crate::clipboard::HTML;
use crate::multicaret;
use accent_core::paste;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::Cell;
use std::rc::Rc;

/// What a formatted paste makes of clipboard HTML: the Markdown or org it writes, or `None` for
/// the clipboard's plain text.
pub(crate) type Convert = fn(&str) -> Option<String>;

/// What VS Code copies beside its HTML, whose styled spans are code, not formatting.
const VSCODE: &str = "vscode-editor-data";

/// How a view of `flavour` converts a formatted paste: a markdown note or cell into its Markdown,
/// an org note into org. Code and tables take the plain text.
pub(crate) fn converter(flavour: Flavour) -> Option<Convert> {
    match flavour {
        Flavour::Note(Syntax::Markdown) => Some(accent_core::markdown::from_html),
        Flavour::Note(Syntax::Org) => Some(accent_core::org::from_html),
        Flavour::Code | Flavour::Csv(_) => None,
    }
}

/// `convert` where `formats` hold HTML beside text, and no VS Code copy, whose styled spans are
/// code: what a paste and a drop both ask before they convert.
fn offered(convert: Option<Convert>, formats: &gdk::ContentFormats) -> Option<Convert> {
    convert.filter(|_| {
        formats.contains_type(glib::Type::STRING)
            && formats.contain_mime_type(HTML)
            && !formats.contain_mime_type(VSCODE)
    })
}

/// A diagram label's formatted paste: the Markdown its editor keeps (`accent_drawio::label`),
/// bold, italic, underline, bullets and line breaks. `None`, for the plain text, where the copy
/// marks none of those, or holds a table or code, whose cells and lines a label runs together.
pub(crate) fn label_markdown(html: &str) -> Option<String> {
    use accent_drawio::label::{Run, html_to_runs, runs_to_markdown};
    let copied = accent_core::markdown::formatted(html)?;
    let lower = copied.to_ascii_lowercase();
    if lower.contains("<table") || lower.contains("<pre") {
        return None;
    }
    let runs = html_to_runs(copied, true);
    let shown = runs.iter().any(|run| match run {
        Run::Block(block) => block.marker.is_some(),
        Run::Text { text, marks } => {
            !text.trim().is_empty() && (marks.bold || marks.italic || marks.underline)
        }
        _ => false,
    });
    shown.then(|| runs_to_markdown(&runs))
}

/// The link a `clipboard` of one address makes of `selection` in a note's `flavour`
/// ([`accent_core::paste::link`]), or `None` for the ordinary paste.
fn link(clipboard: &str, selection: &str, flavour: Flavour) -> Option<String> {
    match flavour {
        Flavour::Note(syntax) => paste::link(clipboard, selection, syntax),
        _ => None,
    }
}

/// Take the paste a note, a cell or a label editor does its own way, in the flavour `flavour`
/// holds at that moment, which a tab's rename changes (`Tab::set_syntax`): a URL over a selection
/// [`link`]s it, and formatted text `convert` reads in that flavour becomes its Markdown or org,
/// outside a code block, the front matter and a table, where the plain text goes in. Each is one
/// undo step.
///
/// Anything else is GTK's paste: a column of carets, a view not editable, and a clipboard with no
/// text, whose image is filed as an attachment (`App::wire_attachments`) by a handler connected
/// after this one. Answers the handler's id, which [`Tab::paste_verbatim`] holds back.
pub(super) fn formatted_paste(
    view: &sourceview5::View,
    flavour: Rc<Cell<Flavour>>,
    convert: fn(Flavour) -> Option<Convert>,
) -> glib::SignalHandlerId {
    view.connect_paste_clipboard(move |view| {
        let flavour = flavour.get();
        let buffer = view.buffer();
        let column = view
            .downcast_ref::<multicaret::View>()
            .is_some_and(|v| v.has_carets());
        let clipboard = view.clipboard();
        let formats = clipboard.formats();
        if column || !view.is_editable() || !formats.contains_type(glib::Type::STRING) {
            return;
        }
        let (start, end) = buffer.selection_bounds().unwrap_or_else(|| {
            let caret = buffer.iter_at_mark(&buffer.get_insert());
            (caret, caret)
        });
        let selection = buffer.text(&start, &end, true);
        let linking = flavour.is_note() && paste::linkable(&selection);
        let convert =
            offered(convert(flavour), &formats).filter(|_| !verbatim(&buffer, &start, flavour));
        if !linking && convert.is_none() {
            return;
        }
        view.stop_signal_emission_by_name("paste-clipboard");
        // The reads are asynchronous even from this process; the marks ride out an edit meanwhile.
        let (from, to) = (
            buffer.create_mark(None, &start, true),
            buffer.create_mark(None, &end, false),
        );
        let view = view.downgrade();
        glib::spawn_future_local(async move {
            let plain = clipboard.read_text_future().await.ok().flatten();
            let linked = (plain.as_deref())
                .filter(|_| linking)
                .and_then(|plain| link(plain, &selection, flavour));
            let converted = match (&linked, convert) {
                (None, Some(convert)) => crate::clipboard::html(&clipboard)
                    .await
                    .as_deref()
                    .and_then(convert),
                _ => None,
            };
            let Some(view) = view.upgrade() else { return };
            let buffer = view.buffer();
            let (mut start, mut end) = (buffer.iter_at_mark(&from), buffer.iter_at_mark(&to));
            buffer.delete_mark(&from);
            buffer.delete_mark(&to);
            let Some(text) = linked.or(converted).or(plain.map(String::from)) else {
                return;
            };
            // One undo step, the link, the Markdown or the paste.
            buffer.begin_user_action();
            buffer.delete(&mut start, &mut end);
            buffer.insert(&mut start, &text);
            buffer.end_user_action();
            view.scroll_mark_onscreen(&buffer.get_insert());
        });
    })
}

/// Take formatted text another application drags onto the view, a browser's selection say, as
/// [`formatted_paste`] takes it off the clipboard, in one undo step where it is let go: written as
/// `convert` writes it in the flavour `flavour` holds, else its plain text. A drop with no HTML,
/// one onto a code block, the front matter or a table, and one onto a view whose flavour converts
/// nothing are GTK's own, which puts in the text.
pub(super) fn formatted_drop(
    view: &sourceview5::View,
    flavour: Rc<Cell<Flavour>>,
    convert: fn(Flavour) -> Option<Convert>,
) {
    let formats = gdk::ContentFormats::new(&[HTML]);
    let target = gtk::DropTargetAsync::new(Some(formats), gdk::DragAction::COPY);
    let accepting = flavour.clone();
    target.connect_accept(move |_, drop| {
        drop.actions().contains(gdk::DragAction::COPY)
            && offered(convert(accepting.get()), &drop.formats()).is_some()
    });
    // GTK's own target still shows where the text would land.
    let aim = |target: &gtk::DropTargetAsync, _: &gdk::Drop, x: f64, y: f64| {
        let view = target.widget().and_downcast::<sourceview5::View>();
        match view.and_then(|view| super::drag::drop_point(&view, x, y)) {
            Some(_) => gdk::DragAction::COPY,
            None => gdk::DragAction::empty(),
        }
    };
    target.connect_drag_enter(aim);
    target.connect_drag_motion(aim);
    target.connect_drop(move |target, drop, x, y| {
        let Some(view) = target.widget().and_downcast::<sourceview5::View>() else {
            return false;
        };
        let (flavour, buffer) = (flavour.get(), view.buffer());
        let (Some(at), Some(convert)) = (super::drag::drop_point(&view, x, y), convert(flavour))
        else {
            return false;
        };
        if verbatim(&buffer, &at, flavour) {
            return false;
        }
        let at = crate::attach::InsertAt::new(&buffer, &at, &at);
        let drop = drop.clone();
        glib::spawn_future_local(async move {
            let converted = (crate::clipboard::dropped_html(&drop).await)
                .as_deref()
                .and_then(convert);
            let text = match converted {
                Some(text) => Some(text),
                None => (drop.read_value_future(glib::Type::STRING, glib::Priority::DEFAULT))
                    .await
                    .ok()
                    .and_then(|value| value.get::<String>().ok()),
            };
            if let Some(text) = &text {
                at.fill(text);
            }
            drop.finish(match text {
                Some(_) => gdk::DragAction::COPY,
                None => gdk::DragAction::empty(),
            });
        });
        true
    });
    view.add_controller(target);
}

/// Whether `at` is in a code block, the front matter or a table row, where markup is text.
fn verbatim(buffer: &gtk::TextBuffer, at: &gtk::TextIter, flavour: Flavour) -> bool {
    if crate::typing::verbatim(buffer, at) {
        return true;
    }
    let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
    let lines: Vec<&str> = text.split('\n').collect();
    let at = at.line() as usize;
    match flavour {
        Flavour::Note(Syntax::Org) => lines[at].trim_start().starts_with('|'),
        _ => accent_core::markdown::in_table(&lines, at),
    }
}

/// Paste verbatim at all of `view`'s carets using GTK, suppressing its [`formatted_paste`]
/// handler `link` for this emission (`Ctrl+Shift+V`).
pub(crate) fn paste_verbatim(view: &sourceview5::View, link: &glib::SignalHandlerId) {
    view.block_signal(link);
    view.emit_paste_clipboard();
    view.unblock_signal(link);
}

impl Tab {
    /// [`paste_verbatim`] in this tab.
    pub fn paste_verbatim(&self) {
        paste_verbatim(&self.view, &self.paste_link);
    }
}

#[cfg(test)]
mod tests {
    use super::label_markdown;

    /// A label keeps bold, italic, underline, bullets and lines, and pastes the plain text of a
    /// copy that marks none of them or holds a table, whose cells it would run together.
    #[test]
    fn a_label_takes_what_it_can_show() {
        assert_eq!(
            label_markdown("<h2>Title</h2><ul><li>one <i>it</i></li></ul>").as_deref(),
            Some("**Title**\n- one *it*")
        );
        for html in [
            "<table><tr><th>Tool</th><th>Time</th></tr><tr><td><b>rg</b></td><td>1s</td></tr></table>",
            "<p><img src='https://a.org/x.png' alt=''></p>",
            "<p>see <a href='https://a.org/'>the page</a></p>",
            "<p>text <code>x</code></p>",
        ] {
            assert_eq!(label_markdown(html), None, "{html}");
        }
    }
}
