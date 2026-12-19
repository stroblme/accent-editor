//! `ACCENT_BENCH_EBOOK`: an ebook read in a tab of its own from the cache, its place kept across
//! a restart, and converted to a note beside it (DESIGN.md, Ebook).

use super::git::xtest;
use super::*;
use crate::export::Paper;
use crate::rendered::Rendered;

/// The book the drill writes into the scratch vault, `epub::fixture::book`.
const BOOK: &str = "book.epub";

/// See `ACCENT_BENCH_EBOOK` in `mod.rs`.
pub(super) fn bench_ebook(app: &Rc<App>, step: &str) {
    scratch_only(app, "ACCENT_BENCH_EBOOK");
    let (app, step) = (app.clone(), step.to_string());
    glib::spawn_future_local(async move {
        until("ebook", "reconciled", 30_000, || app.reconciled.get()).await;
        match step.as_str() {
            "open" => open(&app).await,
            "back" => back(&app).await,
            "convert" => convert(&app).await,
            step => match step.strip_prefix("time:") {
                Some(book) => time(&app, book).await,
                None => println!("bench ebook unknown step {step}"),
            },
        }
        bench_quit(&app);
    });
}

/// The book tab of `key`, once its page is all in.
async fn shown(app: &Rc<App>, key: &str, ms: u64) -> Option<Rc<Rendered>> {
    let rendered = || app.doc_for(key)?.rendered().cloned();
    let ready = || {
        let r = rendered().filter(|r| r.book().is_some())?;
        let settled = r
            .preview()
            .as_ref()
            .is_some_and(|p| p.settled() && p.text_length() > 0);
        settled.then_some(r)
    };
    until("ebook", "the book's page", ms, ready).await
}

/// Every file and folder under `dir`.
fn count(dir: &Path) -> usize {
    (std::fs::read_dir(dir).into_iter().flatten().flatten())
        .map(|e| {
            1 + if e.path().is_dir() {
                count(&e.path())
            } else {
                0
            }
        })
        .sum()
}

/// The book written and opened: its tab, Outline, pictures and links, a link followed, the vault
/// left as it was, a second opening found in the cache, and a place deep in it kept.
async fn open(app: &Rc<App>) {
    let root = app.root();
    if let Err(e) = std::fs::write(root.join(BOOK), accent_core::epub::fixture::book()) {
        return println!("bench ebook wrote=false {e}");
    }
    let files = count(&root);
    app.open_path(BOOK);
    let Some(rendered) = shown(app, BOOK, 20_000).await else {
        return println!("bench ebook open none");
    };
    let Some(book) = rendered.book() else { return };
    let icon = (rendered.page.icon())
        .and_downcast::<gio::ThemedIcon>()
        .map(|i| i.names().join(","));
    println!(
        "bench ebook open title={} icon={} key={} vault_unchanged={}",
        rendered.page.title(),
        icon.unwrap_or_default(),
        rendered.key(),
        count(&root) == files
    );
    let rows: Vec<String> = book
        .rows()
        .into_iter()
        .map(|(depth, text, _)| format!("{depth}:{text}"))
        .collect();
    println!("bench ebook outline {rows:?}");
    glib::timeout_future(Duration::from_millis(500)).await;
    let pictures = image::preview_pictures(app).await;
    let loaded = pictures.iter().filter(|(_, loaded)| *loaded).count();
    println!("bench ebook pictures {loaded}/{}", pictures.len());
    // A link into the page by its anchor alone: its address names the cache's folder.
    let link = |(text, to): (String, String)| match to.split_once('#') {
        Some((kind, anchor)) => {
            let kind = kind.split(' ').next().unwrap_or_default();
            format!("{text}={kind} #{anchor}")
        }
        None => format!("{text}={to}"),
    };
    let links: Vec<String> = (rendered.preview().as_ref())
        .map(|p| p.links().into_iter().map(link).collect())
        .unwrap_or_default();
    println!("bench ebook links {links:?}");
    // The link to the second CHAPTER I, clicked.
    let at = rendered
        .preview()
        .as_ref()
        .and_then(|p| p.point_of("there"));
    if let Some((x, y)) = at {
        let (sx, sy) = app.window.surface_transform();
        xtest(&format!("move {} {}; focus; down; up", x + sx, y + sy)).await;
    }
    glib::timeout_future(Duration::from_millis(500)).await;
    let top = rendered
        .preview()
        .as_ref()
        .map(|p| (p.top_line(), p.line_at_top()));
    println!("bench ebook followed {top:?} place={}", book.place());
    // Closed and opened again: the same note, not converted again.
    let inode =
        |path: String| std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(path).ok()?).into();
    let before: Option<u64> = inode(book.note());
    app.close_page(&rendered.page);
    drop((rendered, book));
    app.open_path(BOOK);
    let Some(rendered) = shown(app, BOOK, 20_000).await else {
        return println!("bench ebook reopen none");
    };
    let Some(book) = rendered.book() else { return };
    println!(
        "bench ebook reopen hit={}",
        before.is_some() && inode(book.note()) == before
    );
    // Its paper and its page, as Export as PDF… and Export as HTML… write them.
    let (pdf, html) = (
        root.with_file_name("book.pdf"),
        root.with_file_name("book.html"),
    );
    if let Some(paper) = Paper::of(&Doc::Rendered(rendered.clone())) {
        app.pdf_to(paper, pdf.clone());
        export::toast(app, "Exported book.pdf").await;
    }
    if let Some(paper) = Paper::of(&Doc::Rendered(rendered.clone())) {
        app.html_to(paper, html.clone());
        export::toast(app, "Exported book.html").await;
    }
    let page = std::fs::read_to_string(&html).unwrap_or_default();
    println!(
        "bench ebook export pdf={} html_pictures={} interlude={}",
        std::fs::read(&pdf).is_ok_and(|b| b.starts_with(b"%PDF")),
        page.matches("data:image/png").count(),
        page.contains("Interlude")
    );
    // Read on from the Interlude, which the next launch puts back: asked for while the place
    // the book was left at, the followed link's, may still be on its way, which must not win.
    let interlude = book
        .rows()
        .into_iter()
        .find(|(_, text, _)| text == "Interlude")
        .map_or(1, |(_, _, at)| at.line + 1);
    rendered.scroll_to_line(interlude);
    until("ebook", "the place taken", 5000, || {
        book.place() == interlude
    })
    .await;
    app.save_session();
    println!("bench ebook place line={}", book.place());
}

/// The session's book tab put back where it was being read.
async fn back(app: &Rc<App>) {
    let Some(rendered) = shown(app, BOOK, 20_000).await else {
        return println!("bench ebook back none");
    };
    glib::timeout_future(Duration::from_millis(800)).await;
    let line = rendered.preview().as_ref().and_then(|p| p.line_at_top());
    let place = rendered.book().map(|b| b.place());
    println!("bench ebook back line={line:?} place={place:?}");
}

/// Convert to Note on the book's tab, twice: `book.md` and its pictures in `book/`, then `book 1.md`
/// and `book 1/`, each opened.
async fn convert(app: &Rc<App>) {
    let root = app.root();
    app.open_path(BOOK);
    if shown(app, BOOK, 20_000).await.is_none() {
        return println!("bench ebook convert none");
    }
    for note in ["book.md", "book 1.md"] {
        app.convert_ebook(BOOK);
        let opened = until("ebook", "the note's tab", 20_000, || app.tab_for(note)).await;
        let folder = note.trim_end_matches(".md");
        let mut pictures: Vec<String> = (std::fs::read_dir(root.join(folder))
            .into_iter()
            .flatten()
            .flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
        pictures.sort();
        let front = opened.is_some_and(|tab| app.is_active(&tab));
        let text = std::fs::read_to_string(root.join(note)).unwrap_or_default();
        println!(
            "bench ebook convert {note} front={front} source={} pictures={pictures:?}",
            text.contains("source: \"[[book.epub]]\"")
        );
    }
    // The book changed on disk, renamed as Rename renames it, and deleted.
    let Some(rendered) = app.doc_for(BOOK).and_then(|d| d.rendered().cloned()) else {
        return println!("bench ebook changed none");
    };
    let Some(book) = rendered.book() else { return };
    let _ = std::fs::write(root.join(BOOK), accent_core::epub::fixture::large(2));
    until("ebook", "the book read again", 20_000, || {
        book.rows().len() == 2
    })
    .await;
    let rows: Vec<String> = book.rows().into_iter().map(|(_, text, _)| text).collect();
    println!("bench ebook changed {rows:?}");
    let _ = std::fs::rename(root.join(BOOK), root.join("moved.epub"));
    app.follow_rename(BOOK, "moved.epub");
    println!(
        "bench ebook renamed key={} title={}",
        rendered.key(),
        rendered.page.title()
    );
    drop((rendered, book));
    let _ = std::fs::remove_file(root.join("moved.epub"));
    until("ebook", "the tab closed", 20_000, || {
        app.doc_for("moved.epub").is_none()
    })
    .await;
    println!(
        "bench ebook removed open={}",
        app.doc_for("moved.epub").is_some()
    );
}

/// `book`, a generated book of that many chapters of about 8 KB of markdown each or the path of
/// an ebook: its first render, its page rebuilt at the place it was left after the preview was let
/// go, and a jump to its top and back, as `bench ebook-time` (DESIGN.md, Ebook).
async fn time(app: &Rc<App>, book: &str) {
    const LONG: &str = "long.epub";
    let bytes = match book.parse() {
        Ok(chapters) => Ok(accent_core::epub::fixture::large(chapters)),
        Err(_) => std::fs::read(book),
    };
    if let Err(e) = bytes.and_then(|b| std::fs::write(app.root().join(LONG), b)) {
        return println!("bench ebook-time wrote=false {e}");
    }
    let (opened, beat) = (Instant::now(), native::Beat::start());
    app.open_path(LONG);
    let Some(rendered) = shown(app, LONG, 120_000).await else {
        return println!("bench ebook-time none");
    };
    let first_ms = ms_since(opened);
    let (_, first_busy) = beat.stop();
    let Some(book) = rendered.book() else { return };
    let rows = book.rows();
    let deep = rows
        .get(rows.len() * 5 / 6)
        .map_or(1, |(_, _, at)| at.line + 1);
    rendered.scroll_to_line(deep);
    until("ebook-time", "the place taken", 30_000, || {
        book.place() != 1
    })
    .await;
    let at = book.place();
    let back = || {
        let p = rendered.preview();
        p.as_ref()
            .filter(|p| p.settled())
            .and_then(|p| p.line_at_top())
    };
    let (rebuilt, beat) = (Instant::now(), native::Beat::start());
    rendered.bench_rebuild(app);
    until("ebook-time", "the page rebuilt", 120_000, || {
        back() == Some(at)
    })
    .await;
    let rebuild_ms = ms_since(rebuilt);
    let (_, rebuild_busy) = beat.stop();
    let back_at = back();
    let beat = native::Beat::start();
    rendered.scroll_to_line(1);
    until("ebook-time", "the top", 10_000, || back() == Some(1)).await;
    rendered.scroll_to_line(at);
    until("ebook-time", "the place again", 10_000, || {
        back() == Some(at)
    })
    .await;
    // The frames the two jumps drew, and what else the main thread did meanwhile.
    glib::timeout_future(Duration::from_millis(300)).await;
    let (_, jump_busy) = beat.stop();
    let blocks = rendered.preview().as_ref().map_or(0, |p| p.blocks().len());
    let pictures = image::preview_pictures(app).await;
    let loaded = pictures.iter().filter(|(_, loaded)| *loaded).count();
    println!(
        "bench ebook-time bytes={} blocks={blocks} headings={} pictures={loaded}/{} \
         first_ms={first_ms:.0} first_busy_ms={first_busy:.0} rebuild_ms={rebuild_ms:.0} \
         rebuild_busy_ms={rebuild_busy:.0} jump_busy_ms={jump_busy:.0} at={at} back_at={back_at:?}",
        book.text().len(),
        rows.len(),
        pictures.len()
    );
}
