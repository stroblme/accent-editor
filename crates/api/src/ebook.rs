//! An ebook read as a note from the cache outside the vault, or converted into a note beside it.
//! Both run through `Vault`'s own reads and writes, so a remote vault's book works as a local
//! one's: its bytes cross once to be converted here, and the files a conversion writes go back
//! over the master as a pasted picture does.

use std::path::Path;

use accent_core::attachment::free_path;
use accent_core::epub::{self, Cached, Epub, Options};
use accent_core::path::{basename, parent_dir, stem};

use crate::link::Stop;
use crate::{Result, Vault};

impl Vault {
    /// The ebook `rel` as a note to read, from the cache under `cache` (outside the vault) or
    /// converted into it: a hit costs one stat, and a remote book is downloaded only on a miss,
    /// `progress` told its bytes until `stop`. Nothing is written into the vault.
    pub fn read_ebook(
        &self,
        rel: &str,
        cache: &Path,
        progress: &dyn Fn(u64, u64),
        stop: &Stop,
    ) -> Result<Cached> {
        let etag = (self.stat(rel)?).ok_or_else(|| accent_core::Error::NotFound(rel.into()))?;
        let id = format!(
            "{}\0{rel}\0{}:{}:{}",
            self.key().display(),
            etag.mtime_ns,
            etag.size,
            etag.ino
        );
        let book = || self.fetch_with(rel, progress, stop).map_err(core);
        Ok(epub::cache(cache, &id, &stem(rel), book, &|| {
            stop.stopped()
        })?)
    }

    /// Convert the ebook `rel` into a note beside it, `<stem>.md` with front matter and its
    /// pictures in `<stem>/`, each under the first free name: the note's path.
    pub fn convert_ebook(&self, rel: &str) -> Result<String> {
        let book = Epub::open(&self.fetch(rel)?)?;
        let dir = parent_dir(rel);
        let taken = |at: &str| matches!(self.stat(at), Ok(Some(_)));
        let note = free_path(dir, &format!("{}.md", stem(rel)), taken);
        let folder = free_path(dir, &stem(rel), taken);
        let options = Options {
            pictures: basename(&folder).to_string(),
            source: Some(format!("[[{}]]", basename(rel))),
        };
        let converted = book.to_note(&options, &|| false)?;
        if !converted.pictures.is_empty() {
            self.create_dir(&folder, false)?;
        }
        // One picture in memory at a time.
        for picture in &converted.pictures {
            let name = &picture.name;
            match book.picture(picture) {
                Ok(bytes) => self.write_file(&format!("{folder}/{name}"), &bytes)?,
                Err(e) => tracing::debug!("cannot read {name} from {rel}: {e}"),
            }
        }
        self.save_new(&note, &converted.text)?;
        Ok(note)
    }
}

/// A façade error as the core error a cache's reader gives back.
fn core(e: crate::Error) -> accent_core::Error {
    match e {
        crate::Error::Core(e) => e,
        e => accent_core::Error::Io(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use crate::VaultConfig;
    use crate::tests::Fixture;
    use accent_core::epub::fixture::book;

    #[test]
    fn opening_writes_nothing_into_the_vault_and_converting_writes_beside_the_book() {
        let f = Fixture::open(VaultConfig::default());
        std::fs::create_dir(f.root.path().join("Books")).unwrap();
        std::fs::write(f.root.path().join("Books/book.epub"), book()).unwrap();
        let listed = || {
            let mut names: Vec<String> = walk(f.root.path());
            names.sort();
            names
        };
        let before = listed();
        let cache = tempfile::tempdir().unwrap();
        let stop = crate::link::Stop::default();
        let read = (f.vault)
            .read_ebook("Books/book.epub", cache.path(), &|_, _| (), &stop)
            .unwrap();
        assert!(read.text.contains("# Interlude"));
        assert!(read.note.starts_with(cache.path()));
        assert_eq!(listed(), before);
        assert_eq!(
            f.vault.convert_ebook("Books/book.epub").unwrap(),
            "Books/book.md"
        );
        assert!(
            f.read("Books/book.md")
                .contains("source: \"[[book.epub]]\"")
        );
        assert!(f.root.path().join("Books/book/img 1.png").is_file());
        assert_eq!(
            f.vault.convert_ebook("Books/book.epub").unwrap(),
            "Books/book 1.md"
        );
        assert!(
            f.read("Books/book 1.md")
                .contains("![first](<book 1/img.png>)")
        );
        assert!(f.root.path().join("Books/book 1/cover.png").is_file());
    }

    /// Every path under `dir`, relative to it.
    fn walk(dir: &std::path::Path) -> Vec<String> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            out.push(name.clone());
            if entry.path().is_dir() {
                out.extend(
                    walk(&entry.path())
                        .into_iter()
                        .map(|n| format!("{name}/{n}")),
                );
            }
        }
        out
    }

    /// Opt-in timing over real books: `ACCENT_TEST_EPUBS=a.epub:b.epub cargo test --release -p
    /// accent-api real_books -- --nocapture`, which prints each one's conversion and outline.
    #[test]
    fn real_books() {
        let Ok(list) = std::env::var("ACCENT_TEST_EPUBS") else {
            return;
        };
        for path in list.split(':') {
            let started = std::time::Instant::now();
            let book = accent_core::epub::Epub::open(path.as_ref()).unwrap();
            let opened = started.elapsed();
            let options = accent_core::epub::Options {
                pictures: "book".into(),
                source: None,
            };
            let note = book.to_note(&options, &|| false).unwrap();
            let converted = started.elapsed() - opened;
            let started = std::time::Instant::now();
            let (symbols, _) = crate::language::note_outline("book.md", &note.text);
            let outline = started.elapsed();
            let headings = accent_core::markdown::analyze(&note.text).headings.len();
            let links = note.text.matches("](#").count();
            // Each footnote has a mark, and leads back to its first.
            let page = accent_core::markdown::page(&note.text, &Default::default());
            let notes = accent_core::markdown::footnotes(&page).concat();
            let footnotes = notes.iter().map(|n| n.number).max().unwrap_or(0);
            assert_eq!(notes.iter().filter(|n| n.paired).count(), 2 * footnotes);
            println!(
                "{path}: open {opened:.1?} convert {converted:.1?} outline {outline:.1?} \
                 note {} KB spine {} toc {} headings {headings} top-level symbols {} \
                 pictures {} heading links {links} footnotes {footnotes} placeholders {}",
                note.text.len() / 1024,
                book.spine.len(),
                book.toc.len(),
                symbols.len(),
                note.pictures.len(),
                note.text.matches("](epub:").count(),
            );
            if let Ok(out) = std::env::var("ACCENT_TEST_EPUB_OUT") {
                let name = format!("{}.md", path.replace('/', "_"));
                std::fs::write(std::path::Path::new(&out).join(name), &note.text).unwrap();
            }
        }
    }
}
