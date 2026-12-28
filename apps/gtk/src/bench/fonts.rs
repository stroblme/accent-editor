//! The fonts a window's text is in as another window opens (DESIGN.md, Typography).

use super::*;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

const NOTE: &str = "fonts.md";
const CODE: &str = "fonts.py";
const BOOK: &str = "fonts.ipynb";
const COMPARED: &str = "fonts-compared.md";

/// `ACCENT_BENCH_PREVIEW=fonts`: a note beside its preview, a code file, a notebook and a
/// comparison open in one window, and which of its widgets are in another font once one of the
/// vault's notes opens in a window of its own (`apart`), another vault does (`vault`), and the
/// system names another document font (`system`), which writes the display's rule again: first
/// as Preferences are by default, then with an editor font and a zoom of the reader's own. Each
/// pass begins with whether the note and its preview are in two fonts at all. Writes the files
/// and a vault in `$TMPDIR` for each pass.
pub(super) fn bench_fonts(app: &Rc<App>) {
    // The windows it opens run the hooks too.
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::Relaxed) {
        return;
    }
    scratch_only(app, "ACCENT_BENCH_PREVIEW=fonts");
    let app = app.clone();
    glib::spawn_future_local(async move {
        until("fonts", "reconciled", 60_000, || app.reconciled.get()).await;
        run(&app).await;
        bench_quit(&app);
    });
}

async fn run(app: &Rc<App>) {
    let text = "# Heading\n\nProse and `code`.\n\n```python\nx = 1\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
    let book = r##"{"cells": [{"cell_type": "markdown", "metadata": {}, "source": ["# Cell\n", "\n", "Prose"]},
 {"cell_type": "code", "execution_count": 1, "metadata": {}, "source": ["print(1)"],
  "outputs": [{"output_type": "stream", "name": "stdout", "text": ["1\n"]}]}],
 "metadata": {}, "nbformat": 4, "nbformat_minor": 5}"##;
    for (rel, text) in [
        (NOTE, text),
        (CODE, "x = 1\n"),
        (BOOK, book),
        (COMPARED, text),
    ] {
        std::fs::write(app.root().join(rel), text).expect("the vault");
    }
    app.open_path(BOOK);
    app.open_path(CODE);
    let Some(compared) = opened_tab(app, "fonts", COMPARED, 5_000).await else {
        return;
    };
    let buffer = &compared.buffer;
    buffer.insert(&mut buffer.start_iter(), "typed\n\n");
    app.compare_with_disk(&compared);
    glib::timeout_future(Duration::from_millis(1000)).await;
    let Some(note) = opened_tab(app, "fonts", NOTE, 5_000).await else {
        return;
    };
    super::preview::beside(app).await;
    let Some(rendered) = super::native::settled(app).await else {
        return println!("bench fonts no_preview");
    };
    let (Some(shell), Some(gtk_app)) = (
        app.shell.upgrade(),
        app.window.application().and_downcast::<adw::Application>(),
    ) else {
        return;
    };
    for pass in ["default", "chosen"] {
        if pass == "chosen" {
            app.config.borrow_mut().editor_font = Some("DejaVu Serif 13".to_string());
            app.config_changed();
            app.set_zoom(1.5);
        }
        glib::timeout_future(Duration::from_millis(1500)).await;
        let prose = find_widget(rendered.page.child().upcast_ref(), &|w| {
            w.is::<gtk::TextView>() && w.has_css_class("accent-doc")
        });
        let prose = prose.map(|w| family(&w));
        println!(
            "bench fonts {pass} two={}",
            prose.is_some_and(|prose| prose != family(note.view.upcast_ref()))
        );
        for step in ["apart", "vault", "system"] {
            let mut before = Vec::new();
            fonts(app.window.upcast_ref(), &mut before);
            match step {
                "apart" => {
                    shell.open_apart(&gtk_app, &app.root().join(NOTE), Opened::Kept);
                }
                "vault" => {
                    let other = std::env::temp_dir().join(format!("fonts-{pass}"));
                    std::fs::create_dir_all(&other).expect("the scratch directory");
                    shell.open_vault(&gtk_app, other, None);
                }
                _ => install_document_font(),
            }
            glib::timeout_future(Duration::from_millis(1500)).await;
            let changed: BTreeSet<String> = (before.iter())
                .filter(|(widget, was)| widget.root().is_some() && font(widget) != *was)
                .map(|(widget, was)| {
                    let classes = widget.css_classes().join(".");
                    format!("{}.{classes}: {was} -> {}", widget.css_name(), font(widget))
                })
                .collect();
            println!(
                "bench fonts {pass} {step} read={} changed={changed:?}",
                before.len() > 100
            );
        }
    }
}

/// Every label and text under `root`, and the font its style gives it.
fn fonts(root: &gtk::Widget, all: &mut Vec<(gtk::Widget, String)>) {
    if root.is::<gtk::Label>() || root.is::<gtk::TextView>() {
        all.push((root.clone(), font(root)));
    }
    let mut child = root.first_child();
    while let Some(widget) = child {
        fonts(&widget, all);
        child = widget.next_sibling();
    }
}

fn font(widget: &gtk::Widget) -> String {
    let font = widget.create_pango_context().font_description();
    font.map_or_else(String::new, |font| font.to_string())
}

fn family(widget: &gtk::Widget) -> Option<String> {
    let font = widget.create_pango_context().font_description()?;
    font.family().map(|family| family.to_string())
}
