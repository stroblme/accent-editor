//! Books converted to read, kept outside the vault so opening one writes nothing there (user
//! decision 2026-12-19): each in a folder of its own under a root the platform gives
//! (`~/.cache/accent/books`, Android's `cacheDir/books`), named by the digest of what it was
//! converted from, which holds `<stem>.md` and its pictures in `<stem>/`.
//!
//! A folder is written under a hidden `.part` name and renamed once it is whole. The cache keeps
//! to [`CAP`], the folders used longest ago going first, and never one a reader holds ([`Held`]).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use super::{Epub, Options};
use crate::{Error, Result};

/// Changes whenever a conversion would write another note, so a book converted by an older
/// accent is converted again.
pub const CONVERTER_VERSION: u32 = 3;
/// What the cache keeps at most.
pub const CAP: u64 = 1 << 30;
/// How old a `.part` folder is before it counts as one a conversion left behind.
const STALE_PART: Duration = Duration::from_secs(3600);

/// A book in the cache: its note and the note's text, its folder held from pruning while this
/// is.
pub struct Cached {
    pub note: PathBuf,
    pub text: String,
    pub held: Held,
}

/// The cache folders readers hold, across every window of the process, a folder once a reader.
static HELD: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Keeps a cache folder from being pruned for as long as it lives.
pub struct Held(PathBuf);

impl Held {
    fn new(folder: &Path) -> Held {
        held().push(folder.to_path_buf());
        Held(folder.to_path_buf())
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut held = held();
        if let Some(at) = held.iter().position(|f| *f == self.0) {
            held.swap_remove(at);
        }
    }
}

fn held() -> std::sync::MutexGuard<'static, Vec<PathBuf>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The book `id` names, from the cache under `root`, or converted into it from the file `book`
/// gives, which is only asked for on a miss: a remote book is then downloaded only once. `id`
/// says what the book is: where it is and the stat it had, so a changed book is converted again.
pub fn cache(
    root: &Path,
    id: &str,
    stem: &str,
    book: impl FnOnce() -> Result<PathBuf>,
    stop: &dyn Fn() -> bool,
) -> Result<Cached> {
    cache_within(root, id, stem, book, stop, CAP)
}

fn cache_within(
    root: &Path,
    id: &str,
    stem: &str,
    book: impl FnOnce() -> Result<PathBuf>,
    stop: &dyn Fn() -> bool,
    cap: u64,
) -> Result<Cached> {
    if !root.is_absolute() {
        return Err(Error::Invalid(format!(
            "the book cache {} is no absolute path",
            root.display()
        )));
    }
    let digest = blake3::hash(format!("{CONVERTER_VERSION}\0{id}").as_bytes()).to_hex();
    let folder = root.join(digest.as_str());
    let note = folder.join(format!("{stem}.md"));
    let held = Held::new(&folder);
    if let Ok(text) = fs::read_to_string(&note) {
        // Used now, so it is the last to go.
        let _ = fs::File::open(&folder).and_then(|f| f.set_modified(SystemTime::now()));
        return Ok(Cached { note, text, held });
    }
    // Emptied in part, as Android empties a cache under pressure.
    let _ = fs::remove_dir_all(&folder);
    fn io(what: &Path) -> impl FnOnce(std::io::Error) -> Error + '_ {
        move |e| Error::io(what.display(), e)
    }
    fs::create_dir_all(root).map_err(io(root))?;
    let epub = Epub::open(&book()?)?;
    let options = Options {
        pictures: stem.to_string(),
        source: None,
    };
    let converted = epub.to_note(&options, stop)?;
    let part = tempfile::Builder::new()
        .prefix(&format!(".{digest}."))
        .suffix(".part")
        .tempdir_in(root)
        .map_err(io(root))?;
    let written = part.path().join(format!("{stem}.md"));
    fs::write(&written, &converted.text).map_err(io(&written))?;
    if !converted.pictures.is_empty() {
        let pictures = part.path().join(stem);
        fs::create_dir(&pictures).map_err(io(&pictures))?;
        for picture in &converted.pictures {
            if stop() {
                return Err(Error::Cancelled);
            }
            // A damaged picture is one picture missing, not a book that cannot be read.
            let name = &picture.name;
            match epub.picture(picture) {
                Ok(bytes) => fs::write(pictures.join(name), bytes).map_err(io(&pictures))?,
                Err(e) => tracing::debug!("cannot read {name} from the book: {e}"),
            }
        }
    }
    // Another process converting the same book got there first: its folder is the same.
    if fs::rename(part.path(), &folder).is_err() && folder.is_dir() {
        return Ok(Cached {
            text: fs::read_to_string(&note).map_err(io(&note))?,
            note,
            held,
        });
    }
    // Renamed away, so nothing is left to remove.
    let _ = part.keep();
    prune(root, cap);
    Ok(Cached {
        note,
        text: converted.text,
        held,
    })
}

/// Remove the folders used longest ago until the cache under `root` holds at most `cap`, never
/// one a reader holds, and every `.part` older than [`STALE_PART`]. Only names the cache gives
/// are touched.
fn prune(root: &Path, cap: u64) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let hex = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let mut books = Vec::new();
    for entry in entries.flatten() {
        let (path, name) = (
            entry.path(),
            entry.file_name().to_string_lossy().into_owned(),
        );
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        let part = (name.strip_prefix('.'))
            .and_then(|n| n.strip_suffix(".part"))
            .and_then(|n| n.split_once('.'))
            .is_some_and(|(digest, _)| hex(digest));
        if part && meta.is_dir() {
            if used.elapsed().is_ok_and(|age| age > STALE_PART) {
                let _ = fs::remove_dir_all(&path);
            }
        } else if hex(&name) && meta.is_dir() {
            books.push((used, size_of(&path), path));
        }
    }
    let mut total: u64 = books.iter().map(|(_, size, _)| size).sum();
    books.sort_by_key(|(used, ..)| *used);
    for (_, size, path) in books {
        if total <= cap {
            break;
        }
        if !held().contains(&path) && fs::remove_dir_all(&path).is_ok() {
            total -= size;
        }
    }
}

/// The bytes of the files under `dir`, links not followed.
fn size_of(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    (entries.flatten())
        .filter_map(|e| Some((e.path(), fs::symlink_metadata(e.path()).ok()?)))
        .map(|(path, meta)| match meta.is_dir() {
            true => size_of(&path),
            false => meta.len(),
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::super::fixture::book;
    use super::*;

    struct Scratch {
        dir: tempfile::TempDir,
        book: PathBuf,
    }

    fn scratch() -> Scratch {
        let dir = tempfile::tempdir().unwrap();
        let book_path = dir.path().join("book.epub");
        fs::write(&book_path, book()).unwrap();
        Scratch {
            book: book_path,
            dir,
        }
    }

    fn open(s: &Scratch, id: &str, cap: u64) -> Cached {
        let root = s.dir.path().join("books");
        cache_within(&root, id, "book", || Ok(s.book.clone()), &|| false, cap).unwrap()
    }

    #[test]
    fn a_book_is_converted_once_and_again_when_it_changes() {
        let s = scratch();
        let first = open(&s, "v@1", CAP);
        assert!(first.text.contains("# Interlude"));
        let folder = first.note.parent().unwrap().to_path_buf();
        assert!(folder.join("book/img 1.png").is_file());
        // A hit never asks for the book.
        let root = s.dir.path().join("books");
        let again = cache_within(&root, "v@1", "book", || panic!("a hit"), &|| false, CAP).unwrap();
        assert_eq!(again.note, first.note);
        assert_eq!(again.text, first.text);
        let changed = open(&s, "v@2", CAP);
        assert_ne!(changed.note.parent(), first.note.parent());
        assert!(
            fs::read_dir(&root)
                .unwrap()
                .all(|e| { !e.unwrap().file_name().to_string_lossy().ends_with(".part") })
        );
    }

    #[test]
    fn pruning_goes_oldest_first_keeps_held_books_and_takes_stale_parts() {
        let s = scratch();
        let root = s.dir.path().join("books");
        let kept = open(&s, "held", CAP);
        let dropped = open(&s, "dropped", CAP)
            .note
            .parent()
            .unwrap()
            .to_path_buf();
        let stale = root.join(format!(".{}.x.part", "0".repeat(64)));
        let fresh = root.join(format!(".{}.y.part", "1".repeat(64)));
        let mine = root.join("notes");
        for dir in [&stale, &fresh, &mine] {
            fs::create_dir(dir).unwrap();
        }
        let hours_ago = SystemTime::now() - Duration::from_secs(7200);
        fs::File::open(&stale)
            .unwrap()
            .set_modified(hours_ago)
            .unwrap();
        // Over a cap of one byte everything goes that is neither held nor just written.
        let last = open(&s, "last", 1);
        assert!(kept.note.is_file());
        assert!(last.note.is_file());
        assert!(!dropped.exists());
        assert!(!stale.exists());
        assert!(fresh.exists() && mine.exists());
        drop(kept);
    }
}
