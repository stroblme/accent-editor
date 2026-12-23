//! A rename to another extension: the open tab follows the file as what its new name makes it.

use super::*;

/// `ACCENT_BENCH_RETYPE=1` opens `retype.md` before `other.md` and renames it through the move
/// path to `.txt` (a note becoming code), `.py` (another language), `.org` (code becoming a note),
/// `.md` (another syntax), each keeping its tab, and `.png` (no text at all, a tab of its own),
/// typing into the text tab before each and undoing that once the rename has landed. It is compared
/// with the disk through the first two, and merged through the next two. After each prints
/// `bench retype <name> doc=<kind> flavour=<flavour> language=<id> same=<same tab>
/// undo=<undo kept> undone=<the typing undone> mono=<monospace> styled=<a note's tags applied>
/// at=<place in the bar> beside=<the columns beside it set up as it is, and their rows level>`,
/// then `bench retype_titles <name> <what the title rows of the comparison or the merge say>`.
pub(super) fn bench_retype(app: &Rc<App>) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        let Some(ops) = app.ops().cloned() else {
            println!("bench retype no_vault");
            return bench_quit(&app);
        };
        until("retype", "reconcile", 30_000, || app.reconciled.get()).await;
        for rel in ["retype.md", "other.md"] {
            app.open_path(rel);
            until("retype", rel, 10_000, || app.tab_for(rel)).await;
        }
        let mut from = "retype.md".to_string();
        for to in [
            "retype.txt",
            "retype.py",
            "retype.org",
            "retype.md",
            "retype.png",
        ] {
            let before = app.tab_for(&from);
            let untyped = before.as_ref().map(|tab| tab.text());
            if let Some((tab, text)) = before.as_ref().zip(untyped.clone()) {
                match to {
                    "retype.txt" => {
                        app.compare_with_disk(tab);
                        until("retype", "compared", 10_000, || tab.comparison()).await;
                    }
                    "retype.org" => {
                        tab.merge([text.clone(), text.clone(), text]);
                    }
                    _ => {}
                }
                // In front, as only columns on screen are laid.
                app.open_path(&from);
                tab.buffer.begin_user_action();
                tab.buffer.insert(&mut tab.buffer.end_iter(), "typed\n");
                tab.buffer.end_user_action();
            }
            crate::fileops::move_all(&ops, vec![(from.clone(), to.to_string())]);
            let landed = || {
                app.doc_for(to)
                    .filter(|doc| !matches!(doc, Doc::Loading(_)))
            };
            let Some(doc) = until("retype", to, 10_000, landed).await else {
                return bench_quit(&app);
            };
            let tab = doc.tab();
            let kind = match &doc {
                Doc::Text(_) => "text",
                Doc::Image(_) => "image",
                Doc::Status(_) => "status",
                _ => "other",
            };
            let at = app
                .pane_of(doc.page())
                .map(|pane| pane.tabs.page_position(doc.page()));
            let undo = tab.is_some_and(|t| t.buffer.can_undo());
            if undo && let Some(tab) = tab {
                tab.buffer.undo();
            }
            // The rows laid again under the columns' new fonts.
            glib::timeout_future(Duration::from_millis(500)).await;
            println!(
                "bench retype {to} doc={kind} flavour={:?} language={:?} same={} undo={undo} \
                 undone={} mono={} styled={} at={at:?} beside={:?}",
                tab.map(|t| t.flavour()),
                tab.map(|t| crate::lang::language_id(t)),
                tab.zip(before.as_ref())
                    .is_some_and(|(a, b)| Rc::ptr_eq(a, b)),
                tab.is_some_and(|t| Some(t.text()) == untyped),
                tab.is_some_and(|t| t.view.is_monospace()),
                tab.is_some_and(|t| !styles(t.buffer.upcast_ref()).is_empty()),
                tab.and_then(|t| beside(t)),
            );
            if let Some(hosted) = tab.and_then(|tab| tab.hosted()) {
                println!("bench retype_titles {to} {:?}", titles(hosted.widget()));
            }
            from = to.to_string();
        }
        bench_quit(&app);
    });
}

/// What the title rows under `widget` say, left to right.
fn titles(widget: &gtk::Widget) -> Vec<String> {
    let children = std::iter::successors(widget.first_child(), |w| w.next_sibling());
    children
        .flat_map(|child| match child.downcast_ref::<gtk::Label>() {
            Some(label) if label.has_css_class("heading") => vec![label.label().to_string()],
            _ => titles(&child),
        })
        .collect()
}

/// Which of a note's tags for a heading or an emphasis `buffer` carries, as a note's styling leaves
/// them and code's takes them off.
fn styles(buffer: &gtk::TextBuffer) -> Vec<&'static str> {
    let mut styles = vec!["h1", "em", "strong"];
    styles.retain(|name| {
        let mut at = buffer.start_iter();
        (buffer.tag_table().lookup(name)).is_some_and(|tag| at.forward_to_tag_toggle(Some(&tag)))
    });
    styles
}

/// Whether every column beside `tab`'s editor is set up as it is, by its language, its font and
/// its styling, and their rows level with its own; `None` with none beside it.
fn beside(tab: &Tab) -> Option<(bool, bool)> {
    use crate::diff::Side;
    let (columns, misaligned) = match (tab.comparison(), tab.merging()) {
        (Some(c), _) => (vec![c.view(Side::New).clone().upcast()], c.misaligned()),
        (_, Some(m)) => (vec![m.view(0), m.view(2)], m.misaligned()),
        _ => return None,
    };
    let look = |view: &gtk::TextView| {
        let buffer = view.buffer();
        let source = buffer.downcast_ref::<sourceview5::Buffer>();
        let language = source.and_then(|b| b.language()).map(|l| l.id());
        (language, view.is_monospace(), styles(&buffer))
    };
    let own = look(tab.view.upcast_ref());
    Some((
        columns.iter().all(|view| look(view) == own),
        misaligned == 0,
    ))
}
