//! What a PDF form's field says, found, `ACCENT_BENCH_PDF=found`: by the find bar and by the
//! Search pane, on a form of its own that it writes into the vault and takes away again.

use super::pdf::{opened, written};
use super::pdf_form::click_field;
use super::*;

/// A field filled in, on the second page of a form whose first has none, and found: by the find
/// bar before the save, its box the mark, pictured as `form-found.png`, then by the Search pane,
/// whose row opens the page, and by neither once it is undone. Takes the file away again.
pub(super) async fn found(app: &Rc<App>) {
    let rel = "form-found.pdf";
    let path = app.root().join(rel);
    let mut objects = accent_pdf::fixtures::form_objects();
    let fieldless = objects[3].find("/Annots").unwrap_or(objects[3].len());
    objects[3].replace_range(fieldless.., ">>");
    if let Err(e) = std::fs::write(&path, accent_pdf::fixtures::document_of(&objects)) {
        return println!("bench found wrote=false {e}");
    }
    // The pages of the file the vault's search has `word` on.
    let pages = async |word: &'static str| {
        let vault = app.vault().cloned();
        let hits = crate::work::off_thread("search", move || vault?.search(word, 10, false).ok());
        let hits = hits.await.flatten().unwrap_or_default();
        let ours = hits.into_iter().filter(|hit| hit.rel_path == rel);
        ours.filter_map(|hit| hit.page).collect::<Vec<_>>()
    };
    let indexed = async |word: &'static str, there: bool| {
        for _ in 0..150 {
            if pages(word).await.is_empty() != there {
                return true;
            }
            glib::timeout_future(Duration::from_millis(200)).await;
        }
        false
    };
    // Read as it stands, so the save after the fill is what has it read again.
    println!("bench found read={}", indexed("form", true).await);
    let (Some(pdf), Some(sidebar)) = (opened(app, rel).await, app.sidebar.get()) else {
        return println!("bench found no_tab");
    };
    let view = pdf.views()[0].clone();
    let Some(reader) = view.downcast_ref::<pdfview::PdfView>().cloned() else {
        return;
    };
    pdf.goto_page(1);
    let Some(fields) = until("fields", "found fields", 10_000, || pdf.fields_heard(1)).await else {
        return println!("bench found no_fields");
    };
    glib::timeout_future(Duration::from_millis(500)).await;
    let Some(address) = fields.iter().find(|f| f.name == "address") else {
        return;
    };
    click_field(app, &reader, 1, address).await;
    super::git::xtest("type Zebra; key space; type Lane; sleep 0.2").await;
    let _ = WidgetExt::activate_action(&app.window, "win.find", None);
    app.pane().find.query_box().set_text("zebra lane");
    let label = || pdf.matches_label();
    let settled = || !label().is_empty() && label() != "Searching…";
    until("fields", "find", 5_000, settled).await;
    let boxed = pdf.matches_found() == [(1, vec![address.rect])];
    println!("bench found bar {} boxed={boxed}", label());
    if let Ok(dir) = std::env::var("ACCENT_BENCH_SHOTS") {
        glib::timeout_future(Duration::from_millis(500)).await;
        let shot = std::path::Path::new(&dir).join("form-found.png");
        super::minimap::window_png(&app.window, &shot);
    }
    pdf.flush();
    written(app).await;
    println!("bench found indexed={}", indexed("zebra", true).await);
    pdf.find("", accent_core::search::Options::default(), false);
    pdf.goto_page(0);
    sidebar.show_pane("search");
    sidebar.set_search_text("zebra");
    glib::timeout_future(Duration::from_secs(1)).await;
    super::search::bench_label_open(app, "found");
    until("fields", "hit", 5_000, settled).await;
    glib::timeout_future(Duration::from_millis(500)).await;
    println!(
        "bench found opened page={} {}",
        pdf.current_page() + 1,
        label()
    );
    let _ = WidgetExt::activate_action(&app.window, "win.pdf-undo", None);
    pdf.flush();
    written(app).await;
    println!(
        "bench found undone {} gone={}",
        label(),
        indexed("zebra", false).await
    );
    let _ = std::fs::remove_file(&path);
}
