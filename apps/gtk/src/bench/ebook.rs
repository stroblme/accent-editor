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
            "look" => look(&app).await,
            "back" => back(&app).await,
            "convert" => convert(&app).await,
            "outside" => outside(&app).await,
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

/// The book written and opened: its tab, Outline, pictures and links, a link followed, its
/// footnote followed both ways, the vault left as it was, a second opening found in the cache, and a place deep in it kept.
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
    until("ebook", "the pictures", 10_000, || image::all_loaded(app)).await;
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
    // The footnote's mark, then its number, which leads back to the mark.
    for (link, there) in [("#fn:1", "The end note."), ("#fnref:1", "Plain words only")] {
        let followed = rendered
            .preview()
            .as_ref()
            .is_some_and(|p| p.follow_url(link));
        glib::timeout_future(Duration::from_millis(500)).await;
        let y = (rendered.preview().as_ref()).and_then(|p| Some(p.point_of(there)?.1));
        let height = f64::from(app.window.height());
        println!(
            "bench ebook footnote {link} followed={followed} in_view={}",
            y.is_some_and(|y| (0.0..height).contains(&y))
        );
    }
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

/// A book whose looks are all in its stylesheet, on its page: where each paragraph starts, and a
/// drawing taller than the window fitted into it, again once the window is less tall.
async fn look(app: &Rc<App>) {
    let book = accent_core::epub::fixture::styled();
    if let Err(e) = std::fs::write(app.root().join("shelf.epub"), book) {
        return println!("bench ebook wrote=false {e}");
    }
    app.open_path("shelf.epub");
    let Some(rendered) = shown(app, "shelf.epub", 20_000).await else {
        return println!("bench ebook look none");
    };
    let starts = rendered.preview().as_ref().map(|p| p.starts());
    println!("bench ebook look {:?}", starts.unwrap_or_default());
    let (width, height) = app.window.default_size();
    let mut tall = Vec::new();
    for height in [height, height * 2 / 3] {
        app.window.set_default_size(width, height);
        glib::timeout_future(Duration::from_millis(1000)).await;
        let preview = rendered.preview();
        let figure = preview.as_ref().and_then(|p| p.figures().0.pop());
        tall.extend(figure.map(|f| (f.loaded && f.fits, f.size.1, f.size.1 < height)));
    }
    let whole = tall.iter().all(|(fits, _, whole)| *fits && *whole);
    let less = matches!(tall[..], [(_, first, _), (_, then, _)] if then < first);
    println!("bench ebook tall whole={whole} less={less}");
}

/// A book outside the vault: written over, it is read again; its tab closed while it converts, the
/// conversion stops and leaves the cache as it was; and opened again right after, it reads.
async fn outside(app: &Rc<App>) {
    use accent_core::epub::fixture;
    let root = app.root();
    let (small, long) = (root.with_file_name("a.epub"), root.with_file_name("b.epub"));
    let written = std::fs::write(&small, fixture::book())
        .and_then(|_| std::fs::write(&long, fixture::large(360)));
    if let Err(e) = written {
        return println!("bench ebook outside wrote=false {e}");
    }
    let key = small.to_string_lossy().into_owned();
    app.open_path(&key);
    let Some(rendered) = shown(app, &key, 20_000).await else {
        return println!("bench ebook outside none");
    };
    let Some(book) = rendered.book() else { return };
    let _ = std::fs::write(&small, fixture::large(2));
    until("ebook", "the book read again", 20_000, || {
        book.rows().len() == 2
    })
    .await;
    let rows: Vec<String> = book.rows().into_iter().map(|(_, text, _)| text).collect();
    println!("bench ebook outside changed {rows:?}");
    let books = glib::user_cache_dir().join("accent/books");
    let before = count(&books);
    let key = long.to_string_lossy().into_owned();
    let reading = || app.fetching.borrow().contains_key(&key);
    for again in [false, true] {
        app.open_path(&key);
        until("ebook", "the conversion", 5000, reading).await;
        if let Some(doc) = app.doc_for(&key) {
            app.close_page(doc.page());
        }
        if again {
            app.open_path(&key);
            let shown = shown(app, &key, 60_000).await.is_some();
            println!("bench ebook outside again shown={shown}");
        } else {
            until("ebook", "the conversion stopped", 60_000, || !reading()).await;
            println!(
                "bench ebook outside closed cache_unchanged={}",
                count(&books) == before
            );
        }
    }
}

/// `book`, a generated book of that many chapters of about 8 KB of markdown each or the path of
/// an ebook, then `@` and how far in its place is, in percent of its headings (83 unless said):
/// its first render; then, that place taken, how long it takes its page to show
/// that place and to be all in when the book is opened again and when its preview, let go, is
/// built again; and a jump to its top and back, as `bench ebook-time` (DESIGN.md, Ebook).
async fn time(app: &Rc<App>, book: &str) {
    const LONG: &str = "long.epub";
    let (book, depth) = match book.rsplit_once('@') {
        Some((book, depth)) => (book, depth.parse().unwrap_or(83)),
        None => (book, 83),
    };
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
        .get(rows.len() * depth / 100)
        .map_or(1, |(_, _, at)| at.line + 1);
    rendered.scroll_to_line(deep);
    until("ebook-time", "the place taken", 30_000, || {
        book.place() != 1
    })
    .await;
    glib::timeout_future(Duration::from_millis(500)).await;
    let at = book.place();
    app.save_session();
    // The book closed and opened again, and its page let go and built again, each timed to its
    // place at the top and to its last batch.
    app.close_page(&rendered.page);
    drop((rendered, book));
    let tab = || app.doc_for(LONG).and_then(|d| d.rendered().cloned());
    let top = || tab()?.preview().as_ref()?.line_at_top();
    let all_in = || tab().is_some_and(|r| r.preview().as_ref().is_some_and(|p| p.settled()));
    let reopen = Placed::start();
    app.open_path(LONG);
    let reopen = reopen.at(|| top() == Some(at), all_in).await;
    let reopen_at = top();
    let Some(rendered) = tab() else { return };
    let Some(book) = rendered.book() else { return };
    let rebuild = Placed::start();
    rendered.bench_rebuild(app);
    let rebuild = rebuild.at(|| top() == Some(at), all_in).await;
    let back_at = top();
    let beat = native::Beat::start();
    rendered.scroll_to_line(1);
    until("ebook-time", "the top", 10_000, || top() == Some(1)).await;
    rendered.scroll_to_line(at);
    until("ebook-time", "the place again", 10_000, || {
        top() == Some(at)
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
         first_ms={first_ms:.0} first_busy_ms={first_busy:.0} reopen {reopen} \
         rebuild {rebuild} jump_busy_ms={jump_busy:.0} at={at} reopen_at={reopen_at:?} back_at={back_at:?}",
        book.text().len(),
        rows.len(),
        pictures.len()
    );
}

/// How long a page took to show its place and to be all in: wall and main thread to the place,
/// and wall to the last batch.
struct Placed {
    started: Instant,
    beat: native::Beat,
    place: (f64, f64),
    all_in: f64,
}

impl Placed {
    fn start() -> Placed {
        Placed {
            started: Instant::now(),
            beat: native::Beat::start(),
            place: (0.0, 0.0),
            all_in: 0.0,
        }
    }

    /// Wait for `placed`, then for `all_in`.
    async fn at(mut self, placed: impl Fn() -> bool, all_in: impl Fn() -> bool) -> Placed {
        until("ebook-time", "the place", 120_000, &placed).await;
        let wall = ms_since(self.started);
        let beat = std::mem::replace(&mut self.beat, native::Beat::start());
        self.place = (wall, beat.stop().1);
        until("ebook-time", "the last batch", 120_000, all_in).await;
        self.all_in = ms_since(self.started);
        self
    }
}

impl std::fmt::Display for Placed {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let ((wall, busy), all_in) = (self.place, self.all_in);
        write!(
            f,
            "place_ms={wall:.0} place_busy_ms={busy:.0} all_in_ms={all_in:.0}"
        )
    }
}
