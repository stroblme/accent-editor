//! What a PDF form's fields do beyond taking a value (`pdf_form`), each on a form of its own that
//! it writes into the vault and takes away again: `ACCENT_BENCH_PDF=comb`, comb fields typed into
//! at the least zoom, at 100 % and at 400 %, each letter in its cell, pictured being typed into and
//! filled in as `form-comb-typing-<zoom>.png` and `form-comb-<zoom>.png` under
//! `ACCENT_BENCH_SHOTS=<dir>`; `ACCENT_BENCH_PDF=baseline`, how far the letters typed into a field
//! of one line stand from where the filled-in field has them; and `ACCENT_BENCH_PDF=found`, what a
//! field says found by the find bar and the Search pane.

use super::pdf::{opened, written};
use super::pdf_form::{click_field, filed, shot};
use super::*;
use accent_core::pdf::FormField;

/// A page of three comb fields of five cells, their text set from the left, down the middle and
/// from the right (`/Q`).
fn comb_objects() -> Vec<String> {
    let field = |align: usize, name: &str| {
        let (bottom, top) = (70 - 25 * align, 90 - 25 * align);
        format!(
            "<</Type/Annot/Subtype/Widget/F 4/P 4 0 R/FT/Tx/Ff 16777216/MaxLen 5/T({name})\
             /Q {align}/DA(/Helv 12 Tf 0 g)/MK<</BC[0 0 0]>>/Rect[20 {bottom} 120 {top}]>>"
        )
    };
    vec![
        "<</Type/Catalog/Pages 2 0 R/AcroForm 3 0 R>>".to_string(),
        "<</Type/Pages/Kids[4 0 R]/Count 1>>".to_string(),
        "<</Fields[5 0 R 6 0 R 7 0 R]/DR<</Font<</Helv 8 0 R>>>>>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 140 100]/Annots[5 0 R 6 0 R 7 0 R]>>".to_string(),
        field(0, "left"),
        field(1, "middle"),
        field(2, "right"),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_string(),
    ]
}

/// Comb fields typed into: at each zoom how far, in pixels, the letter furthest from the middle of
/// its cell is, one line a zoom, pictured with the last text typed and with all of them filled in.
pub(super) async fn combs(app: &Rc<App>) {
    let rel = "form-comb.pdf";
    let path = app.root().join(rel);
    let file = accent_pdf::fixtures::document_of(&comb_objects());
    if let Err(e) = std::fs::write(&path, file) {
        return println!("bench comb wrote=false {e}");
    }
    let Some(pdf) = opened(app, rel).await else {
        return println!("bench comb no_tab");
    };
    let view = pdf.views()[0].clone();
    let Some(reader) = view.downcast_ref::<pdfview::PdfView>().cloned() else {
        return;
    };
    let Some(fields) = until("fields", "comb fields", 10_000, || pdf.fields_heard(0)).await else {
        return println!("bench comb no_fields");
    };
    // How far the letter furthest from its cell's middle is, the text starting `skipped` cells in.
    // The margin and where GTK says a letter is are whole pixels, so up to 1.5 is as good as none.
    let furthest = |f: &FormField, skipped: usize| {
        let editor = pdf.filling_view()?;
        let cell = f64::from(f.rect.width() * reader.pixels_per_point()) / 5.0;
        let buffer = editor.buffer();
        let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false);
        let off = text.chars().enumerate().map(|(i, c)| {
            let at = editor.iter_location(&buffer.iter_at_offset(i as i32));
            let (x, _) = editor.buffer_to_window_coords(gtk::TextWindowType::Widget, at.x(), 0);
            let wide = editor.create_pango_layout(Some(&c.to_string())).size().0;
            let wide = f64::from(wide) / f64::from(gtk::pango::SCALE);
            // Half its spacing stands before every letter but the first of the line.
            let before = if i == 0 { 0.0 } else { (cell - wide) / 2.0 };
            let middle = f64::from(x) + before + wide / 2.0;
            (middle - cell * ((skipped + i) as f64 + 0.5)).abs()
        });
        Some(off.fold(0.0, f64::max))
    };
    let typed = [
        ("left", "IIIII", 0),
        ("left", "WWWWW", 0),
        ("middle", "Wi", 1),
        ("right", "iW", 3),
        ("left", "WiWiW", 0),
    ];
    for (zoom, scale) in [("least", 0.1), ("100", 1.0), ("400", 4.0)] {
        pdf.set_zoom(pdfview::PdfZoom::Scale(scale));
        glib::timeout_future(Duration::from_secs(1)).await;
        let mut said = Vec::new();
        for (name, text, skipped) in typed {
            let Some(f) = fields.iter().find(|f| f.name == name) else {
                continue;
            };
            click_field(app, &reader, 0, f).await;
            super::git::xtest(&format!("key ctrl+a; type {text}; sleep 0.2")).await;
            let off = furthest(f, skipped);
            said.push(format!("{text}={}", off.is_some_and(|off| off <= 1.5)));
            println!("bench comb_off zoom={zoom} {text} {off:.2?}");
            if text == "WiWiW" {
                shot(&view, &format!("form-comb-typing-{zoom}.png"));
            }
            super::git::xtest("key Return; sleep 0.2").await;
        }
        println!("bench comb zoom={zoom} in_cells {}", said.join(" "));
        pdf.flush();
        written(app).await;
        shot(&view, &format!("form-comb-{zoom}.png"));
    }
    println!("bench comb filled {}", filed(&path));
    let _ = std::fs::remove_file(&path);
}

/// A page of one-line fields: Helvetica, a font of its own that says how far its glyphs reach, a
/// box shorter than its line, and a text fitted to its box.
fn line_objects() -> Vec<String> {
    let field = |name: &str, da: &str, [bottom, top]: [u32; 2]| {
        format!(
            "<</Type/Annot/Subtype/Widget/F 4/P 4 0 R/FT/Tx/T({name})/DA({da} 0 g)\
             /Rect[20 {bottom} 120 {top}]>>"
        )
    };
    vec![
        "<</Type/Catalog/Pages 2 0 R/AcroForm 3 0 R>>".to_string(),
        "<</Type/Pages/Kids[4 0 R]/Count 1>>".to_string(),
        "<</Fields[5 0 R 6 0 R 7 0 R 8 0 R]/DR<</Font<</Helv 9 0 R/Own 10 0 R>>>>>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 140 130]/Annots[5 0 R 6 0 R 7 0 R 8 0 R]>>"
            .to_string(),
        field("plain", "/Helv 12 Tf", [100, 120]),
        field("own", "/Own 12 Tf", [70, 90]),
        field("short", "/Helv 12 Tf", [48, 59]),
        field("fitted", "/Helv 0 Tf", [15, 35]),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_string(),
        "<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding/WinAnsiEncoding\
         /FontDescriptor<</Type/FontDescriptor/FontName/Times-Roman/Flags 34\
         /Ascent 683/Descent -217>>>>"
            .to_string(),
    ]
}

/// One-line fields typed into at 100 % and at 400 %: how far below the top of its box the lowest
/// ink of the first letter is while it is typed and once it is filled in, in pixels, one line a
/// field, then whether the two are within a pixel of each other, and whether the editor keeps to
/// its box. Pictured as `form-baseline-typing-<field>-<zoom>.png` and `form-baseline-<zoom>.png`.
pub(super) async fn baselines(app: &Rc<App>) {
    let rel = "form-baseline.pdf";
    let path = app.root().join(rel);
    let file = accent_pdf::fixtures::document_of(&line_objects());
    if let Err(e) = std::fs::write(&path, file) {
        return println!("bench baseline wrote=false {e}");
    }
    let Some(pdf) = opened(app, rel).await else {
        return println!("bench baseline no_tab");
    };
    let view = pdf.views()[0].clone();
    let Some(reader) = view.downcast_ref::<pdfview::PdfView>().cloned() else {
        return;
    };
    let Some(fields) = until("fields", "line fields", 10_000, || pdf.fields_heard(0)).await else {
        return println!("bench baseline no_fields");
    };
    // The row under the lowest ink of the first letter, from the top of `f`'s box.
    let lowest = |f: &FormField| {
        let overlay = view.parent()?.parent()?;
        let r = reader.widget_rect(0, &f.rect)?;
        let corner = graphene::Point::new(r.x() as f32, r.y() as f32);
        let corner = reader.compute_point(&overlay, &corner)?;
        let mut downloader = gtk::gdk::TextureDownloader::new(&super::diagram::picture(&overlay)?);
        downloader.set_format(gtk::gdk::MemoryFormat::R8g8b8a8);
        let (bytes, stride) = downloader.download_bytes();
        let scale = reader.pixels_per_point();
        // Its left half: the caret stands past the last letter.
        let columns = (2.0 * scale) as usize..(5.0 * scale) as usize;
        let ink = |row: usize| {
            columns.clone().any(|x| {
                let i = (corner.y() as usize + row) * stride + (corner.x() as usize + x) * 4;
                bytes[i..i + 3].iter().all(|&v| v < 128)
            })
        };
        let row = (0..r.height() as usize).rev().find(|&row| ink(row))?;
        Some(row + 1)
    };
    for (zoom, scale) in [("100", 1.0), ("400", 4.0)] {
        pdf.set_zoom(pdfview::PdfZoom::Scale(scale));
        glib::timeout_future(Duration::from_secs(1)).await;
        let mut typed = Vec::new();
        for f in &fields {
            click_field(app, &reader, 0, f).await;
            super::git::xtest("key ctrl+a; type HEH; sleep 0.3").await;
            let kept = (pdf.filling_at().zip(reader.widget_rect(0, &f.rect)))
                .is_some_and(|((at, ..), r)| at.h <= f64::from(r.height()));
            typed.push((lowest(f), kept));
            shot(
                &view,
                &format!("form-baseline-typing-{}-{zoom}.png", f.name),
            );
            super::git::xtest("key Return; sleep 0.2").await;
        }
        pdf.flush();
        written(app).await;
        glib::timeout_future(Duration::from_millis(500)).await;
        shot(&view, &format!("form-baseline-{zoom}.png"));
        let mut said = Vec::new();
        for (f, (typed, kept)) in fields.iter().zip(typed) {
            let filled = lowest(f);
            println!(
                "bench baseline_at zoom={zoom} {} {typed:?} {filled:?}",
                f.name
            );
            let same = typed.zip(filled).is_some_and(|(a, b)| a.abs_diff(b) <= 1);
            said.push(format!("{}={same},{kept}", f.name));
        }
        println!("bench baseline zoom={zoom} same,in_box {}", said.join(" "));
    }
    let _ = std::fs::remove_file(&path);
}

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
