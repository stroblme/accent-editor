//! A rename to another extension: the open tab follows the file as what its new name makes it.

use super::*;

/// `ACCENT_BENCH_RETYPE=1` opens `retype.md` before `other.md` and renames it through the move
/// path to `.txt` (a note becoming code), `.py` (another language), `.org` (code becoming a note),
/// `.md` (another syntax), each keeping its tab, and `.png` (no text at all, a tab of its own),
/// typing into the text tab before each and undoing that once the rename has landed. After each
/// prints `bench retype <name> doc=<kind> flavour=<flavour> language=<id> same=<same tab>
/// undo=<undo kept> undone=<the typing undone> mono=<monospace> styled=<a note's tags applied>
/// at=<place in the bar>`.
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
            if let Some(tab) = &before {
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
            println!(
                "bench retype {to} doc={kind} flavour={:?} language={:?} same={} undo={undo} \
                 undone={} mono={} styled={} at={at:?}",
                tab.map(|t| t.flavour()),
                tab.map(|t| crate::lang::language_id(t)),
                tab.zip(before.as_ref())
                    .is_some_and(|(a, b)| Rc::ptr_eq(a, b)),
                tab.is_some_and(|t| Some(t.text()) == untyped),
                tab.is_some_and(|t| t.view.is_monospace()),
                tab.is_some_and(|t| styled(t)),
            );
            from = to.to_string();
        }
        bench_quit(&app);
    });
}

/// Whether `tab` carries any of a note's tags for a heading or an emphasis, as a note's styling
/// leaves them and code's takes them off.
fn styled(tab: &Tab) -> bool {
    ["h1", "em", "strong"].iter().any(|name| {
        let mut at = tab.buffer.start_iter();
        (tab.buffer.tag_table().lookup(name))
            .is_some_and(|tag| at.forward_to_tag_toggle(Some(&tag)))
    })
}
