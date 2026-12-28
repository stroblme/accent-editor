//! Compact PDF's drill, `ACCENT_BENCH_PDF=compact`: a document of three pages written into the
//! vault, two strokes drawn on its first page, the second taken back by Undo and its second page
//! deleted, then Compact PDF from the tab's menu, which lists it after Export as PDF…. The file
//! shrinks to the stroke and the pages left, the tab reads it again with Undo empty, and Compact
//! PDF once more, from the window, has nothing to drop. Takes the file away again.

use super::export::toast;
use super::pdf::{opened, written};
use super::*;
use accent_core::pdf::PdfDoc;

const NAME: &str = "compact-drill.pdf";

/// Three pages of 300 × 200 points, each saying its number in Helvetica.
pub(super) fn objects() -> Vec<String> {
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R 4 0 R 5 0 R]/Count 3>>".to_string(),
    ];
    for n in 0..3 {
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Resources<</Font<</F1 9 0 R>>>>\
             /Contents {} 0 R>>",
            6 + n
        ));
    }
    for n in 1..=3 {
        let content = format!("BT /F1 24 Tf 20 100 Td (Page {n}) Tj ET");
        objects.push(format!(
            "<</Length {}>>stream\n{content}\nendstream",
            content.len()
        ));
    }
    objects.push("<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string());
    objects
}

/// The file's size, its pages and the strokes on its first page, as another reader finds them.
fn on_disk(path: &std::path::Path) -> (u64, usize, usize) {
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    let Ok(doc) = PdfDoc::open(path) else {
        return (size, 0, 0);
    };
    (size, doc.page_count(), doc.inks(0).map_or(0, |i| i.len()))
}

pub(super) fn run(app: &Rc<App>) {
    let path = app.root().join(NAME);
    if let Err(e) = std::fs::write(&path, accent_pdf::fixtures::document_of(&objects())) {
        println!("bench compact wrote=false {e}");
        return bench_quit(app);
    }
    let app = app.clone();
    glib::spawn_future_local(async move {
        let Some(pdf) = opened(&app, NAME).await else {
            println!("bench compact no_tab");
            return quit(&app, &path);
        };
        let act = |action: &str| WidgetExt::activate_action(&app.window, action, None);
        pdf.draw(0, vec![(20.0, 20.0), (80.0, 40.0), (140.0, 20.0)]);
        pdf.draw(0, vec![(20.0, 60.0), (80.0, 80.0), (140.0, 60.0)]);
        written(&app).await;
        let _ = act("win.pdf-undo");
        pdf.goto_page(1);
        let _ = act("win.pdf-delete-page");
        written(&app).await;
        let (before, pages, inks) = on_disk(&path);
        let undo = pdf.history().0;
        println!("bench compact edited pages={pages} inks={inks} undo={undo}");

        // The first through the tab's menu, which names the tab it was opened on.
        let tabs = app.pane().tabs.clone();
        tabs.emit_by_name::<()>("setup-menu", &[&Some(pdf.page.clone())]);
        let menu = tabs.menu_model().map(|m| crate::fileops::labels(&m));
        let makes = ["Print", "Export", "Compact"];
        let prints: Vec<String> = (menu.unwrap_or_default().into_iter())
            .filter(|l| makes.iter().any(|p| l.starts_with(p)))
            .collect();
        println!("bench compact menu {prints:?}");
        let _ = act("win.pdf-compact");
        tabs.emit_by_name::<()>("setup-menu", &[&None::<adw::TabPage>]);
        let said = toast(&app, "Compacted").await;
        let emptied = || (pdf.history() == (false, false)).then_some(());
        let undo_empty = until("compact", "undo empty", 10_000, emptied)
            .await
            .is_some();
        let (after, pages, inks) = on_disk(&path);
        let named = said.is_some_and(|t| t.starts_with(&format!("Compacted {NAME} from ")));
        println!(
            "bench compact compacted toast={named} smaller={} pages={pages} inks={inks} \
             undo_empty={undo_empty}",
            after < before
        );

        let _ = act("win.pdf-compact");
        let again = toast(&app, &format!("{NAME} has")).await;
        let same = on_disk(&path).0 == after;
        println!("bench compact again toast={again:?} same_size={same}");
        quit(&app, &path);
    });
}

fn quit(app: &Rc<App>, path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    bench_quit(app);
}
