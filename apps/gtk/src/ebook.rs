//! An ebook's tab (DESIGN.md, Ebook): the book converted to a note in the cache outside every
//! vault (`accent_core::epub::cache`), shown read only in a preview tab of its own whose note is
//! that conversion (`rendered::open_book`).

use super::*;
use accent_api::Pos;
use accent_core::epub::Cached;
use std::time::Instant;

/// Where the books read are converted to: the user's cache, `~/.cache/accent/books` (in the
/// Flatpak its own cache folder), never a vault.
fn cache_root() -> PathBuf {
    glib::user_cache_dir().join("accent").join("books")
}

/// A book open in a tab: the note it reads as, that note's outline, and where it is being read.
pub struct Book {
    /// Its tab's page.
    pub page: adw::TabPage,
    key: RefCell<String>,
    cached: RefCell<Cached>,
    rows: RefCell<Vec<(u8, String, Pos)>>,
    /// The note's source line at the top of the page, 1-based: where the reader is.
    place: Cell<u32>,
    /// The monitor on a loose book, which nothing else watches (`App::watch_loose`).
    _monitor: Option<gio::FileMonitor>,
}

/// A book read on a worker: its note, and the note's outline.
pub(crate) struct Read {
    cached: Cached,
    rows: Vec<(u8, String, Pos)>,
}

impl Book {
    pub fn key(&self) -> String {
        self.key.borrow().clone()
    }

    /// A rename landed on the book.
    pub fn retarget(&self, key: &str) {
        *self.key.borrow_mut() = key.to_string();
    }

    pub fn place(&self) -> u32 {
        self.place.get()
    }

    pub fn set_place(&self, line: u32) {
        self.place.set(line);
    }

    /// The note's absolute path in the cache, beside which its pictures are found.
    pub fn note(&self) -> String {
        self.cached.borrow().note.to_string_lossy().into_owned()
    }

    pub fn text(&self) -> String {
        self.cached.borrow().text.clone()
    }

    /// The Outline's rows: each heading's depth, text and place.
    pub fn rows(&self) -> Vec<(u8, String, Pos)> {
        self.rows.borrow().clone()
    }

    /// The row of the heading the page's top is under, `None` above the first.
    pub fn row_at(&self, line: u32) -> Option<usize> {
        let rows = self.rows.borrow();
        rows.partition_point(|(_, _, at)| at.line <= line)
            .checked_sub(1)
    }
}

impl App {
    /// Read the book `key` into its held tab: converted on a worker, or found in the cache.
    pub(crate) fn read_book(self: &Rc<Self>, key: &str, how: Opened) {
        let (key, weak) = (key.to_string(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let held = |app: Rc<App>| match app.doc_for(&key)? {
                Doc::Loading(held) => Some(app.book_read(&key, &held.page)),
                _ => None,
            };
            let Some(read) = weak.upgrade().and_then(held) else {
                return;
            };
            // Its tab closed meanwhile, or closed and was opened again, which reads for itself.
            let Some(read) = read.await else { return };
            let Some(app) = weak.upgrade().filter(|app| app.holds(&key)) else {
                return;
            };
            match read {
                Ok(read) => app.adopt_book(&key, read, how),
                Err(e) => app.read_failed(&key, e),
            }
        });
    }

    /// The book `key` read on a worker for the tab `page`, its note and outline: a remote one's
    /// download counted in the status bar, and a conversion that takes a moment said there as it
    /// runs. Both end once that tab and every other one waiting on the book have closed, and the
    /// answer is `None` (`open::Fetching`).
    fn book_read(
        self: &Rc<Self>,
        key: &str,
        page: &adw::TabPage,
    ) -> impl std::future::Future<Output = Option<accent_api::Result<Read>>> + use<> {
        let vault = self.vault().filter(|_| !doc::is_loose_key(key)).cloned();
        let stop = self.fetch_for(key, page);
        let (ended, page) = (Rc::downgrade(self), page.clone());
        let bytes = Arc::new(statusbar::Bytes::default());
        let name = doc::file_name(key).to_string();
        let key = key.to_string();
        let work = work::off_thread("book reader", {
            let (key, bytes, stop) = (key.clone(), bytes.clone(), stop.clone());
            move || {
                let root = cache_root();
                let cached = match vault {
                    Some(vault) => {
                        let progress = |done, total| bytes.set(done, total);
                        vault.read_ebook(&key, &root, &progress, &stop)?
                    }
                    None => {
                        let path = PathBuf::from(&key);
                        let etag = Etag::of(&path)?;
                        let id = format!("{key}\0{}:{}:{}", etag.mtime_ns, etag.size, etag.ino);
                        let stem = accent_core::path::stem(&key);
                        accent_core::epub::cache(&root, &id, &stem, || Ok(path), &|| {
                            stop.stopped()
                        })?
                    }
                };
                let rows = lang::outline_of(None, "book.md", &cached.text);
                Ok(Read { cached, rows })
            }
        });
        let (say, retell) = (Rc::downgrade(self), Rc::downgrade(self));
        let started = Instant::now();
        async move {
            let line = move || {
                let opening = format!("Opening {name}");
                bytes.line(&opening).or_else(|| {
                    (started.elapsed() > loading::OPENING).then(|| format!("{opening}…"))
                })
            };
            let read = statusbar::counting(
                move |text, running| {
                    if let Some(app) = say.upgrade() {
                        app.statusbar.set_transfer(text, running);
                    }
                },
                move |from, to| {
                    if let Some(app) = retell.upgrade() {
                        app.statusbar.retell_transfer(from, to);
                    }
                },
                line,
                work,
            )
            .await
            .unwrap_or_else(|| Err(accent_core::Error::Io("the reader stopped".into()).into()));
            if let Some(app) = ended.upgrade() {
                app.fetch_ended(&key, &page);
            }
            (!stop.stopped()).then_some(read)
        }
    }

    /// The book `key` is read: its tab, held until now, shows it at the place it was left.
    fn adopt_book(self: &Rc<Self>, key: &str, read: Read, how: Opened) {
        let Some(held) = self.take_held(key) else {
            return;
        };
        let place = (self.vault())
            .and_then(|v| v.session().book.get(key).copied())
            .unwrap_or(1);
        let book = Rc::new(Book {
            page: held.page.clone(),
            key: RefCell::new(key.to_string()),
            cached: RefCell::new(read.cached),
            rows: RefCell::new(read.rows),
            place: Cell::new(place),
            _monitor: self.watch_loose(key, Path::new(key)),
        });
        let rendered = self.open_book(&held, book);
        let page = rendered.page.clone();
        self.docs.borrow_mut().push(Doc::Rendered(rendered));
        self.landed(&page, how);
    }

    /// The book of `rendered` changed on disk: read again, into a new folder of the cache, and
    /// shown again where it was being read.
    pub(crate) fn reread_book(self: &Rc<Self>, rendered: &Rc<rendered::Rendered>) {
        let Some(book) = rendered.book() else {
            return;
        };
        let (rendered, read) = (
            Rc::downgrade(rendered),
            self.book_read(&book.key(), &rendered.page),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let read = read.await;
            let (Some(read), Some(app), Some(rendered)) =
                (read, weak.upgrade(), rendered.upgrade())
            else {
                return;
            };
            match (read, rendered.book()) {
                (Ok(read), Some(book)) => {
                    *book.cached.borrow_mut() = read.cached;
                    *book.rows.borrow_mut() = read.rows;
                    app.render_rendered(&rendered, true);
                    if app.active_doc().is_some_and(|d| d.page() == &rendered.page) {
                        app.sync_outline();
                    }
                }
                (Err(e), Some(book)) => app.cannot(&format!("read {}", book.key()), e),
                (_, None) => {}
            }
        });
    }

    /// Convert to Note on the tab the menu acts on.
    pub(crate) fn convert_note(self: &Rc<Self>) {
        if let Some(doc) = self.menu_doc().filter(|doc| doc.rendered().is_some()) {
            self.convert_ebook(&doc.key());
        }
    }

    /// Convert to Note: the book `key` converted into a note beside it (user decision
    /// 2026-12-19), the status bar saying so meanwhile, and the note opened once it is written.
    pub(crate) fn convert_ebook(self: &Rc<Self>, key: &str) {
        let Some(vault) = self.vault().filter(|_| !doc::is_loose_key(key)).cloned() else {
            return self.needs_vault("convert a book to a note");
        };
        let name = doc::file_name(key).to_string();
        let (key, weak) = (key.to_string(), Rc::downgrade(self));
        let (busy, what) = (format!("Converting {name}…"), format!("convert {name}"));
        self.busy_with(busy, what, move |_| async move {
            let note = work::off_thread("book converter", move || vault.convert_ebook(&key))
                .await
                .unwrap_or_else(|| {
                    Err(accent_core::Error::Io("the converter stopped".into()).into())
                })
                .map_err(|e| e.to_string())?;
            // The note opens, which an export's toast would offer to do.
            if let Some(app) = weak.upgrade() {
                app.open_path(&note);
                app.toast(&format!("Converted {name}"));
            }
            Ok(None)
        });
    }

    /// The books open in the window's tabs.
    pub(crate) fn books(&self) -> Vec<Rc<Book>> {
        self.rendereds().iter().filter_map(|r| r.book()).collect()
    }
}
