//! The files open in a tab, heard of the moment a program is done writing them.
//!
//! The vault's watcher waits out a burst ([`DEBOUNCE`](super::DEBOUNCE)) and its news then goes
//! through the index, neither of which a tab needs. So the folders of the opened files have a
//! watch of their own as well, which tells of a file closed after a write or replaced by a rename
//! at once. The kernel telling of the close also says when a file is only half written, and news
//! of one waits ([`Files::holds`]).
//!
//! Linux alone: FSEvents tells of no close, so macOS keeps to the vault's watcher.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use notify::event::{AccessKind, AccessMode, EventKind, ModifyKind, RenameMode};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// How long a file still being written is waited for. News of one kept open for longer, as a log
/// is, goes out with each write from then on, until it is closed.
const PATIENCE: Duration = Duration::from_secs(2);

/// What [`Opened`] tells.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum News {
    /// The file opened as this was closed after a write, or another was renamed over it.
    Written(String),
    /// The news of a change to this path that [`Files::holds`] kept back is due.
    Due(PathBuf),
}

/// The watch on the opened files' folders. Dropping it ends its thread, and with it the last
/// use of `tell`.
pub struct Opened {
    files: Files,
    watcher: Arc<Folders>,
    tell: Arc<dyn Fn(News) + Send + Sync>,
    patience: Duration,
}

/// The watch itself, made with the first file, so a vault nobody opens a tab in takes no inotify
/// instance.
type Folders = Mutex<Option<RecommendedWatcher>>;

impl Opened {
    /// `tell` runs on a thread of the watch's own and must return promptly.
    pub fn new(tell: impl Fn(News) + Send + Sync + 'static) -> Opened {
        let watcher = Arc::default();
        Opened {
            files: Files {
                watcher: Arc::downgrade(&watcher),
                ..Files::default()
            },
            watcher,
            tell: Arc::new(tell),
            patience: PATIENCE,
        }
    }

    /// What is being written, for whoever else tells of these files.
    pub fn files(&self) -> Files {
        self.files.clone()
    }

    /// Tell of the file at `path` from now on, as `rel`. A symlink is told of under its target
    /// too, where a write through it lands. A folder that cannot be watched leaves its files to
    /// the vault's watcher.
    pub fn add(&self, rel: &str, path: &Path) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let mut watcher = self.watcher.lock().unwrap_or_else(PoisonError::into_inner);
        let spelled = BTreeSet::from_iter([named(path), path.canonicalize().ok()]);
        for at in spelled.into_iter().flatten() {
            let Some(dir) = at.parent().map(Path::to_path_buf) else {
                continue;
            };
            let mut files = self.files.lock();
            files.entry(at).or_default().rels.insert(rel.to_string());
            drop(files);
            let watched = match &mut *watcher {
                Some(watcher) => watcher.watch(&dir, RecursiveMode::NonRecursive),
                none => self.start().and_then(|started| {
                    none.insert(started)
                        .watch(&dir, RecursiveMode::NonRecursive)
                }),
            };
            if let Err(e) = watched {
                tracing::debug!(dir = %dir.display(), error = %e, "not watching an opened file");
            }
        }
    }

    /// Tell of the file opened as `rel` no more, and let go of a folder with no other opened file
    /// in it.
    pub fn remove(&self, rel: &str) {
        let mut watcher = self.watcher.lock().unwrap_or_else(PoisonError::into_inner);
        let mut files = self.files.lock();
        let closed: Vec<_> = files
            .extract_if(|_, file| file.rels.remove(rel) && file.rels.is_empty())
            .collect();
        for dir in closed.iter().filter_map(|(at, _)| at.parent()) {
            if let Some(watcher) = &mut *watcher
                && !files.keys().any(|at| at.parent() == Some(dir))
            {
                // One removed meanwhile took its watch with it.
                let _ = watcher.unwatch(dir);
            }
        }
        drop((files, watcher));
        for (_, file) in closed {
            if let Write::Going { owed, .. } = file.write {
                owed.into_iter().map(News::Due).for_each(&*self.tell);
            }
        }
    }

    fn start(&self) -> notify::Result<RecommendedWatcher> {
        let (tx, rx) = channel();
        let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            // The watch hears every read in these folders too, a walk's of all their files.
            if let Ok(event) = event
                && step(event.kind).is_some()
            {
                let _ = tx.send(event);
            }
        })?;
        let (files, tell, patience) = (self.files.clone(), self.tell.clone(), self.patience);
        std::thread::Builder::new()
            .name("accent-opened".to_string())
            .spawn(move || files.listen(&rx, &*tell, patience))
            .map_err(notify::Error::io)?;
        Ok(watcher)
    }
}

/// The opened files, by the path the kernel's events name them with: their folder's one real path
/// and their name.
#[derive(Clone, Default)]
pub struct Files {
    files: Arc<Mutex<HashMap<PathBuf, File>>>,
    /// The watch on their folders, which goes with its [`Opened`].
    watcher: Weak<Folders>,
}

#[derive(Default)]
struct File {
    /// What the file is opened as.
    rels: BTreeSet<String>,
    write: Write,
}

/// How far a program is with writing a file.
#[derive(Default)]
enum Write {
    #[default]
    Done,
    /// Written to and not closed yet, `owed` the paths whose news waits for that.
    Going {
        since: Instant,
        owed: BTreeSet<PathBuf>,
    },
    /// Not closed for [`PATIENCE`] either.
    Long,
}

/// What an event means for the file it names.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Wrote,
    Finished,
    /// The file is no longer there under its name, which the vault's watcher tells of.
    Gone,
}

fn step(kind: EventKind) -> Option<Step> {
    match kind {
        EventKind::Modify(ModifyKind::Data(_)) => Some(Step::Wrote),
        // A rename reports its target twice, the second time as `RenameMode::Both`.
        EventKind::Access(AccessKind::Close(AccessMode::Write))
        | EventKind::Modify(ModifyKind::Name(RenameMode::To)) => Some(Step::Finished),
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            Some(Step::Gone)
        }
        _ => None,
    }
}

impl Files {
    fn lock(&self) -> MutexGuard<'_, HashMap<PathBuf, File>> {
        self.files.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Watch the files' folders again, for one that was removed, which took its watch with it, and
    /// is back.
    pub fn watch_again(&self) {
        let Some(watcher) = self.watcher.upgrade() else {
            return;
        };
        let mut watcher = watcher.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(watcher) = &mut *watcher else {
            return;
        };
        let folder = |at: &PathBuf| at.parent().map(Path::to_path_buf);
        let folders: BTreeSet<PathBuf> = self.lock().keys().filter_map(folder).collect();
        for dir in folders {
            // One still gone is watched as it comes back.
            let _ = watcher.watch(&dir, RecursiveMode::NonRecursive);
        }
    }

    /// Whether news of a change at `path` is to be dropped, the file being written still:
    /// [`News::Due`] tells of it once it is closed, or once it has stayed open too long.
    pub fn holds(&self, path: &Path) -> bool {
        let mut files = self.lock();
        let going = |file: &File| matches!(file.write, Write::Going { .. });
        if !files.values().any(going) {
            return false;
        }
        let file = named(path).and_then(|at| files.get_mut(&at));
        let Some(Write::Going { owed, .. }) = file.map(|file| &mut file.write) else {
            return false;
        };
        owed.insert(path.to_path_buf());
        true
    }

    /// Tell of `events` until the watch sending them is dropped.
    fn listen(&self, events: &Receiver<Event>, tell: &dyn Fn(News), patience: Duration) {
        loop {
            let next = self.overdue(patience, tell);
            let event = match next {
                Some(left) => events.recv_timeout(left),
                None => events.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(event) => {
                    for path in &event.paths {
                        // Told of outside the lock, which `holds` takes on another thread.
                        self.heard(event.kind, path).into_iter().for_each(tell);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn heard(&self, kind: EventKind, path: &Path) -> Vec<News> {
        let mut files = self.lock();
        let (Some(step), Some(file)) = (step(kind), files.get_mut(path)) else {
            return Vec::new();
        };
        if step == Step::Wrote {
            if matches!(file.write, Write::Done) {
                file.write = Write::Going {
                    since: Instant::now(),
                    owed: BTreeSet::new(),
                };
            }
            return Vec::new();
        }
        let mut news = Vec::new();
        if step == Step::Finished {
            news.extend(file.rels.iter().cloned().map(News::Written));
        }
        if let Write::Going { owed, .. } = std::mem::take(&mut file.write) {
            news.extend(owed.into_iter().map(News::Due));
        }
        news
    }

    /// Tell what is owed of the files written to for longer than `patience`, and answer how long
    /// the next one has left.
    fn overdue(&self, patience: Duration, tell: &dyn Fn(News)) -> Option<Duration> {
        let (mut due, mut next) = (Vec::new(), None::<Duration>);
        for file in self.lock().values_mut() {
            let Write::Going { since, owed } = &mut file.write else {
                continue;
            };
            match patience.checked_sub(since.elapsed()) {
                Some(left) if !left.is_zero() => {
                    next = Some(next.map_or(left, |next| next.min(left)));
                }
                _ => {
                    due.extend(std::mem::take(owed));
                    file.write = Write::Long;
                }
            }
        }
        due.into_iter().map(News::Due).for_each(tell);
        next
    }
}

/// `path` with its folder by its one real path, so two spellings of a folder, a symlinked one
/// say, are one.
fn named(path: &Path) -> Option<PathBuf> {
    Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::io::Write as _;
    use std::process::{Child, Command, Stdio};

    const BUDGET: Duration = Duration::from_secs(20);

    /// A file held open by a program of its own: one this process has open, a `git` another test
    /// starts just then holds as well until it runs, and with it the news of its close.
    struct Writer(PathBuf, Child);

    impl Writer {
        fn open(path: &Path) -> Writer {
            let script = r#"exec > "$1"; while read -r line; do printf %s "$line"; done"#;
            let mut sh = Command::new("sh");
            let sh = sh
                .args(["-c", script, "sh"])
                .arg(path)
                .stdin(Stdio::piped());
            Writer(path.into(), sh.spawn().unwrap())
        }

        fn write(&mut self, text: &str) {
            writeln!(self.1.stdin.as_ref().unwrap(), "{text}").unwrap();
            until(|| std::fs::read_to_string(&self.0).is_ok_and(|held| held.ends_with(text)));
        }

        fn close(mut self) {
            assert!(self.1.wait().unwrap().success());
        }
    }

    fn write(path: &Path, text: &str) {
        let mut writer = Writer::open(path);
        writer.write(text);
        writer.close();
    }

    /// `a.md` and `b.md`, both opened, in a folder of their own.
    fn opened(patience: Duration) -> (tempfile::TempDir, Opened, Receiver<News>) {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = channel();
        let opened = Opened {
            patience,
            ..Opened::new(move |news| drop(tx.send(news)))
        };
        let both = ["a.md", "b.md"].map(|rel| (rel, dir.path().join(rel)));
        for (_, path) in &both {
            write(path, "old");
        }
        for (rel, path) in &both {
            opened.add(rel, path);
        }
        (dir, opened, rx)
    }

    /// Everything told until `b.md`, written now, is.
    fn told(dir: &tempfile::TempDir, rx: &Receiver<News>) -> Vec<News> {
        write(&dir.path().join("b.md"), "last");
        std::iter::from_fn(|| Some(rx.recv_timeout(BUDGET).expect("b.md was not told of")))
            .take_while(|news| *news != News::Written("b.md".into()))
            .collect()
    }

    fn until(mut f: impl FnMut() -> bool) {
        let deadline = Instant::now() + BUDGET;
        while !f() {
            assert!(Instant::now() < deadline, "it never came");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A write in place and a rename over the file are each told of once, a read not at all, and
    /// what tells is gone with the watch: a `serve` waits for that to end.
    #[test]
    fn a_finished_write_is_told_of_once_until_the_watch_goes() {
        let (dir, opened, rx) = opened(BUDGET);
        let (a, new) = (dir.path().join("a.md"), dir.path().join(".new"));
        let written = [News::Written("a.md".into())];

        write(&a, "in place");
        assert_eq!(told(&dir, &rx), written);
        write(&new, "renamed");
        std::fs::rename(&new, &a).unwrap();
        assert_eq!(told(&dir, &rx), written);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "renamed");
        assert_eq!(told(&dir, &rx), []);

        drop(opened);
        assert_eq!(rx.recv_timeout(BUDGET), Err(RecvTimeoutError::Disconnected));
    }

    /// News of a file a program has written half of waits for its close.
    #[test]
    fn a_file_being_written_is_held_until_it_is_closed() {
        let (dir, opened, rx) = opened(BUDGET);
        let (a, files) = (dir.path().join("a.md"), opened.files());
        assert!(!files.holds(&a));

        let mut writer = Writer::open(&a);
        writer.write("half");
        until(|| files.holds(&a));
        assert!(!files.holds(&dir.path().join("b.md")));
        assert_eq!(told(&dir, &rx), []);

        writer.write("and half");
        writer.close();
        let (written, due) = (News::Written("a.md".into()), News::Due(a.clone()));
        assert_eq!(told(&dir, &rx), [written, due]);
        assert!(!files.holds(&a));
    }

    /// One kept open for longer is held no more, whatever is written to it, until it is closed.
    #[test]
    fn a_file_kept_open_is_held_for_a_while_alone() {
        let (dir, opened, rx) = opened(PATIENCE);
        let (a, files) = (dir.path().join("a.md"), opened.files());
        let mut log = Writer::open(&a);
        log.write("one");
        until(|| files.holds(&a));
        assert_eq!(rx.recv_timeout(BUDGET), Ok(News::Due(a.clone())));

        log.write("two");
        assert_eq!(told(&dir, &rx), []);
        assert!(!files.holds(&a));

        log.close();
        assert_eq!(told(&dir, &rx), [News::Written("a.md".into())]);
    }

    /// A folder is let go of with the last file opened in it, once the news kept back is out, and
    /// watched again with the next.
    #[test]
    fn a_folder_is_watched_until_its_last_file_is_closed() {
        let (dir, opened, rx) = opened(BUDGET);
        let (a, b) = (dir.path().join("a.md"), dir.path().join("b.md"));
        // Letting go of a folder fails where nothing watches it.
        let watched = || {
            let folder = dir.path().canonicalize().unwrap();
            let mut watcher = opened.watcher.lock().unwrap();
            watcher.as_mut().unwrap().unwatch(&folder).is_ok()
        };
        opened.remove("a.md");
        write(&a, "closed");
        assert_eq!(told(&dir, &rx), []);

        let mut writer = Writer::open(&b);
        writer.write("half");
        until(|| opened.files().holds(&b));
        opened.remove("b.md");
        assert_eq!(rx.recv_timeout(BUDGET), Ok(News::Due(b.clone())));
        assert!(!watched());

        writer.close();
        opened.add("b.md", &b);
        assert_eq!(told(&dir, &rx), []);
        assert!(watched());
    }

    /// A write through a symlink lands in the target's folder, and one to the target is news of
    /// the link.
    #[test]
    fn a_symlink_is_told_of_as_its_target_is_written() {
        let (dir, opened, rx) = opened(BUDGET);
        let link = dir.path().join("sub/link.md");
        std::fs::create_dir(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink("../a.md", &link).unwrap();
        opened.add("sub/link.md", &link);
        write(&link, "through");
        let both = ["a.md", "sub/link.md"].map(|rel| News::Written(rel.into()));
        assert_eq!(told(&dir, &rx), both);
    }
}
