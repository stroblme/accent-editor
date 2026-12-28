//! The hidden document's drill, `ACCENT_BENCH_PDF=rest`: three pages written into the vault, a
//! stroke drawn on the first, a search stepped to its second match, all three pages' text
//! selected and the last scrolled to, then hidden and told to let go of what it can make again,
//! as it does by itself a minute after. Back in front its selection, the links Copy Link makes of
//! it, the matches, the place, the history and the pixels are as they were, and Undo and Redo
//! still take the stroke off and put it on. A click drops the selection, and hidden again the tab
//! holds no page's glyphs, which a selection back in front reads again. Takes the file away again.

use super::pdf::{opened, written};
use super::*;

const NAME: &str = "rest-drill.pdf";

pub(super) fn run(app: &Rc<App>) {
    let path = app.root().join(NAME);
    let bytes = accent_pdf::fixtures::document_of(&super::pdf_compact::objects());
    if let Err(e) = std::fs::write(&path, bytes) {
        println!("bench rest wrote=false {e}");
        return bench_quit(app);
    }
    let app = app.clone();
    glib::spawn_future_local(async move {
        rest(&app).await;
        let _ = std::fs::remove_file(&path);
        bench_quit(&app);
    });
}

async fn rest(app: &Rc<App>) {
    let note = "rest-drill.md";
    let _ = std::fs::write(app.root().join(note), "# Beside it\n");
    let Some(pdf) = opened(app, NAME).await else {
        return println!("bench rest no_tab");
    };
    pdf.draw(0, vec![(20.0, 20.0), (80.0, 40.0), (140.0, 20.0)]);
    written(app).await;
    pdf.find("Page", Default::default(), true);
    let found = || pdf.matches_found().len() == 3;
    until("rest", "matches", 10_000, found).await;
    pdf.step_match(true);
    pdf.select_pages(3);
    until("rest", "selection", 10_000, || !pdf.selection().is_empty()).await;
    pdf.goto_page(2);
    let sharp = || pdf.unrendered().0.is_empty() && pdf.unsharp().0 == 0;
    until_every("rest", "sharp", 10_000, 50, First::Sleep, sharp).await;

    let clipboard = app.window.clipboard();
    let state = async || {
        pdf.copy_link();
        let links = clipboard.read_text_future().await.ok().flatten();
        let links = links.map(|l| l.to_string()).unwrap_or_default();
        let text = format!("{:?} {links:?}", pdf.selection());
        let place = pdf.anchor();
        let at = format!("{} {:?} {:?}", pdf.matches_label(), place, pdf.history());
        (text, at, pdf.digests().0)
    };
    let before = state().await;
    let hide = async || {
        app.open_path(note);
        until("rest", "hidden", 5000, || app.active_pdf().is_none()).await;
        pdf.rest();
        // Answered after it, so by then the render thread has let go.
        let answer = pdf.tex_page(0);
        until("rest", "rested", 10_000, || answer.try_recv().is_ok()).await;
    };
    let back = async || {
        app.open_path(NAME);
        until_every("rest", "back", 10_000, 50, First::Sleep, sharp).await;
    };
    let pages = || {
        pdf.held()
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_string()
    };
    hide().await;
    let kept = pages();
    back().await;
    let after = state().await;
    let same = |(tile, pixels): (&_, &_)| before.2.get(tile) == Some(pixels);
    println!(
        "bench rest selected={} links={} text_and_links={} matches_place_history={} pixels={} \
         glyph_pages={}",
        ["Page 1", "Page 2", "Page 3"]
            .iter()
            .all(|text| before.0.contains(text)),
        before.0.matches("[[").count(),
        before.0 == after.0,
        before.1 == after.1,
        !after.2.is_empty() && after.2.iter().all(same),
        kept
    );
    let _ = WidgetExt::activate_action(&app.window, "win.pdf-undo", None);
    until("rest", "undone", 5000, || pdf.history() == (false, true)).await;
    let _ = WidgetExt::activate_action(&app.window, "win.pdf-redo", None);
    until("rest", "redone", 5000, || pdf.history() == (true, false)).await;
    written(app).await;
    let inks = accent_core::pdf::PdfDoc::open(pdf.path()).and_then(|doc| doc.inks(0));
    println!("bench rest redone inks={}", inks.map_or(0, |i| i.len()));
    let view = pdf.views()[0].clone().downcast().expect("the reading view");
    pdf.click(&view, 1.0, 1.0);
    hide().await;
    println!("bench rest unselected glyph_pages={}", pages());
    back().await;
    pdf.select_pages(3);
    until("rest", "selected again", 10_000, || {
        !pdf.selection().is_empty()
    })
    .await;
    println!("bench rest again glyph_pages={}", pages());
    let _ = std::fs::remove_file(app.root().join(note));
}
