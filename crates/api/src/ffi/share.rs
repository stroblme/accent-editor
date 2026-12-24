//! What another app shares, added to a vault on the disk without opening it, so a share waits for
//! no index: [`accent_core::share`] says what is written, and the vault open on it is told
//! ([`Added::wrote`]) or finds it on its next walk.

use std::fs::File;
use std::path::{Path, PathBuf};

use accent_core::Error as Core;
use accent_core::clip::{self, Page};
use accent_core::path::stem;
use accent_core::{attachment, share, template};

use crate::clip::{save_free, write};
use crate::ffi::error::Answer;
use crate::local::Local;
use crate::local::templates::{read_template, rendered, target, templates_on_disk};
use crate::{Error, Result, VaultConfig, fs};

/// A dated note a share can be added to: today's, which `template` makes where it is not there.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Place {
    pub template: String,
    pub note: String,
}

/// Where a share goes.
#[derive(uniffi::Enum)]
pub enum To {
    /// The end of the note `template` makes today.
    Day { template: String },
    /// A note of its own, called by its first words.
    Note,
    /// A note of its own for an address, through the vault's clip template.
    Clip,
    /// The vault's folder alone, in no note.
    Files,
}

/// A shared file, copied where Accent reads it, under what its app calls it and says it is.
#[derive(uniffi::Record)]
pub struct SharedFile {
    pub path: String,
    pub name: String,
    pub mime: String,
}

#[derive(uniffi::Record)]
pub struct Shared {
    pub text: String,
    /// The page's title where `text` is its address.
    pub title: String,
    pub files: Vec<SharedFile>,
    /// The vault's folder the files go to.
    pub folder: String,
}

/// Where a share went: its note, or the first of its files.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct Added {
    pub rel: String,
    /// All of it was there before.
    pub already: bool,
    /// The note and the files written, for the vault to be told of ([`crate::ffi::Vault::heard`]).
    pub wrote: Vec<String>,
}

/// The address `text` is, where it is one and nothing else.
#[uniffi::export]
pub fn share_link(text: String) -> Option<String> {
    share::link(&text)
}

/// The vault's folder that files shared into `note` go to under the attachment folder `setting`.
#[uniffi::export]
pub fn share_folder(setting: String, note: String) -> String {
    attachment::folder(&setting, &note)
}

/// The dated notes of the vault at `root`, by their templates' names.
#[uniffi::export]
pub fn share_places(root: String) -> Answer<Vec<Place>> {
    Ok(places(Path::new(&root))?)
}

/// Add `shared` to the vault at `root`. A share that cannot be added leaves none of its files.
#[uniffi::export]
pub fn share_add(root: String, to: To, shared: Shared) -> Answer<Added> {
    Ok(add(Path::new(&root), &to, &shared)?)
}

/// `root` where it is a folder: a write would make a missing one again.
fn folder(root: &Path) -> Result<PathBuf> {
    let found = root.canonicalize().ok().filter(|root| root.is_dir());
    found.ok_or_else(|| Core::Invalid(format!("{} is not a folder", root.display())).into())
}

fn places(root: &Path) -> Result<Vec<Place>> {
    let (root, dir) = (folder(root)?, VaultConfig::default().templates_dir);
    let dated = |text: &str| {
        let target = template::parse(text).target;
        target.is_some_and(|target| target.contains("{{date")) && !clip::is_template(text)
    };
    let mut places = Vec::new();
    for template in templates_on_disk(&root, &dir, dated)? {
        let text = read_template(&root, &dir, &template)?;
        if let Some(note) = target(&template, &text) {
            places.push(Place { template, note });
        }
    }
    Ok(places)
}

fn add(root: &Path, to: &To, shared: &Shared) -> Result<Added> {
    let root = &folder(root)?;
    let mut made = Vec::new();
    let added = add_files(root, shared, &mut made).and_then(|rels| {
        let entry = share::entry(&shared.text, &shared.title, &rels);
        if entry.is_empty() {
            return Err(Core::Invalid("the share is empty".into()).into());
        }
        match to {
            To::Day { template } => add_to_day(root, template, &entry),
            To::Note => {
                let name = share::note_name(&shared.text, now());
                add_note(root, &name, &format!("{entry}\n"))
            }
            To::Clip => add_clip(root, shared),
            To::Files => match rels.into_iter().next() {
                Some(rel) => Ok(Added {
                    rel,
                    already: made.is_empty(),
                    wrote: Vec::new(),
                }),
                None => Err(Core::Invalid("the share holds no file".into()).into()),
            },
        }
    });
    match added {
        Ok(added) => {
            let copies = made.iter().filter_map(|path| path.strip_prefix(root).ok());
            let copies = copies.map(|rel| rel.to_string_lossy().into_owned());
            let note = (!added.already).then(|| added.rel.clone());
            Ok(Added {
                wrote: copies.chain(note).collect(),
                ..added
            })
        }
        Err(e) => {
            for path in made {
                let _ = std::fs::remove_file(path);
            }
            Err(e)
        }
    }
}

fn now() -> chrono::NaiveDateTime {
    chrono::Local::now().naive_local()
}

/// Copy the shared files into their folder, each under a name free or held by the same bytes,
/// as a share added again finds its own. `made` gets the copies.
fn add_files(root: &Path, shared: &Shared, made: &mut Vec<PathBuf>) -> Result<Vec<String>> {
    let mut rels = Vec::new();
    for file in &shared.files {
        let from = Path::new(&file.path);
        let name = share::file_name(&file.name, &file.mime, now());
        let rel = match shared.folder.as_str() {
            "" => name,
            folder => format!("{folder}/{name}"),
        };
        rels.push(save_free(
            &rel,
            |rel| holds(root, rel, |path| same_bytes(from, path)) == Some(false),
            |rel| {
                let path = Local::join(root, rel)?;
                if !path.exists() {
                    fs::copy_new(from, &path)?;
                    made.push(path);
                }
                Ok(())
            },
        )?);
    }
    Ok(rels)
}

/// Whether the file at `rel` `is` what is to be there, `None` with none there.
fn holds(root: &Path, rel: &str, is: impl Fn(&Path) -> bool) -> Option<bool> {
    let path = Local::join(root, rel).ok()?;
    path.symlink_metadata().is_ok().then(|| is(&path))
}

fn same_bytes(a: &Path, b: &Path) -> bool {
    let size = |path: &Path| path.metadata().map(|m| m.len()).ok();
    let hash = |path: &Path| {
        let mut hasher = blake3::Hasher::new();
        hasher.update_reader(File::open(path).ok()?).ok()?;
        Some(hasher.finalize())
    };
    size(a) == size(b) && hash(a).is_some_and(|a| Some(a) == hash(b))
}

/// Put `entry` at the end of the note `template` makes today, made in the same write where it is
/// not there, and read again where it changed meanwhile.
fn add_to_day(root: &Path, template: &str, entry: &str) -> Result<Added> {
    let text = read_template(root, &VaultConfig::default().templates_dir, template)?;
    let Some(rel) = target(template, &text) else {
        return Err(Core::Invalid(format!("{template} no longer has an accent-target:")).into());
    };
    let path = Local::join(root, &rel)?;
    for _ in 0..4 {
        let (note, etag) = match path.exists() {
            true => fs::read_note(&path).map(|(note, etag)| (note, Some(etag)))?,
            false => (rendered(&text, &stem(&rel)).0, None),
        };
        let Some(note) = share::append(&note, entry) else {
            return Ok(Added {
                rel,
                already: true,
                wrote: Vec::new(),
            });
        };
        let saved = match etag {
            Some(etag) => fs::write_note(&path, &note, Some(etag)),
            None => fs::write_new(&path, &note),
        };
        match saved {
            Err(Core::ChangedOnDisk { .. }) => {}
            saved => {
                return Ok(saved.map(|_| Added {
                    rel,
                    already: false,
                    wrote: Vec::new(),
                })?);
            }
        }
    }
    Err(Core::Invalid(format!("{rel} keeps changing on disk")).into())
}

/// Write `text` as the note `name` where new notes go, or find it there.
fn add_note(root: &Path, name: &str, text: &str) -> Result<Added> {
    let dir = VaultConfig::default().new_file_dir;
    let rel = match dir.as_str() {
        "" => name.to_string(),
        dir => format!("{dir}/{name}"),
    };
    let mut already = false;
    let is = |path: &Path| fs::read_note(path).is_ok_and(|(there, _)| there == text);
    let rel = save_free(
        &rel,
        |rel| holds(root, rel, is) == Some(false),
        |rel| {
            already = holds(root, rel, is) == Some(true);
            match already {
                true => Ok(()),
                false => save_new(root, rel, text),
            }
        },
    )?;
    Ok(Added {
        rel,
        already,
        wrote: Vec::new(),
    })
}

fn save_new(root: &Path, rel: &str, text: &str) -> Result<()> {
    Ok(fs::write_new(&Local::join(root, rel)?, text).map(drop)?)
}

/// The shared address as a clip of its title alone: nothing is fetched.
fn add_clip(root: &Path, shared: &Shared) -> Result<Added> {
    let url = (share::link(&shared.text).and_then(|url| clip::address(&url)))
        .ok_or_else(|| Error::from(Core::Invalid("the share is not an address".into())))?;
    let config = VaultConfig::default();
    let first = templates_on_disk(root, &config.templates_dir, clip::is_template)?;
    let template = match first.into_iter().next() {
        Some(name) => Some((read_template(root, &config.templates_dir, &name)?, name)),
        None => None,
    };
    let page = Page {
        title: shared.title.clone(),
        ..Page::default()
    };
    let clipped = write(&config, template, &url, &page, |rel, text| {
        save_free(
            rel,
            |rel| holds(root, rel, |_| false).is_some(),
            |rel| save_new(root, rel, text),
        )
    })?;
    Ok(Added {
        rel: clipped.note,
        already: false,
        wrote: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const DAILY: &str = "---\naccent-target: Daily/{{date}}\n---\n# {{title}}\n\n{{cursor}}\n";
    const URL: &str = "https://example.org/a?utm_source=x";

    fn vault() -> TempDir {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("Templates")).unwrap();
        std::fs::write(root.path().join("Templates/Daily.md"), DAILY).unwrap();
        root
    }

    fn day() -> To {
        To::Day {
            template: "Templates/Daily.md".into(),
        }
    }

    fn text(text: &str, title: &str) -> Shared {
        Shared {
            text: text.into(),
            title: title.into(),
            files: Vec::new(),
            folder: String::new(),
        }
    }

    /// Files as a sender names them, their bytes in `from`.
    fn files(from: &TempDir, files: &[(&str, &str, &str)]) -> Shared {
        let file = |(i, (name, mime, bytes)): (usize, &(&str, &str, &str))| {
            let path = from.path().join(i.to_string());
            std::fs::write(&path, bytes).unwrap();
            SharedFile {
                path: path.to_string_lossy().into_owned(),
                name: name.to_string(),
                mime: mime.to_string(),
            }
        };
        Shared {
            files: files.iter().enumerate().map(file).collect(),
            folder: "Daily".into(),
            ..text("", "")
        }
    }

    fn read(root: &TempDir, rel: &str) -> String {
        std::fs::read_to_string(root.path().join(rel)).unwrap()
    }

    /// Every file under `dir`, relative to it.
    fn all(dir: &Path) -> Vec<String> {
        let mut found: Vec<String> = (walkdir(dir).into_iter())
            .map(|p| p.strip_prefix(dir).unwrap().to_string_lossy().into_owned())
            .collect();
        found.sort();
        found
    }

    fn walkdir(dir: &Path) -> Vec<PathBuf> {
        (std::fs::read_dir(dir).unwrap().flatten())
            .flat_map(|e| match e.path() {
                path if path.is_dir() => walkdir(&path),
                path => vec![path],
            })
            .collect()
    }

    #[test]
    fn a_share_makes_the_day_and_then_adds_to_it_once() {
        let root = vault();
        std::fs::write(
            root.path().join("Templates/Clip.md"),
            "---\naccent-target: {{date}} {{title}}\n---\n{{url}}\n",
        )
        .unwrap();
        std::fs::write(root.path().join("Templates/Plain.md"), "# {{title}}\n").unwrap();
        let places = places(root.path()).unwrap();
        let [place] = places.as_slice() else {
            panic!("{places:?}")
        };
        assert_eq!(place.template, "Templates/Daily.md");
        let title = stem(&place.note);
        let entry = "- [A page](https://example.org/a)\n";
        for already in [false, true] {
            let added = add(root.path(), &day(), &text(URL, "A page")).unwrap();
            assert_eq!((&added.rel, added.already), (&place.note, already));
            assert_eq!(read(&root, &place.note), format!("# {title}\n\n{entry}"));
        }
        add(root.path(), &day(), &text("one\n[[two]]", "Subject")).unwrap();
        assert_eq!(
            read(&root, &place.note),
            format!("# {title}\n\n{entry}\none\n\\[\\[two\\]\\]\n")
        );
    }

    /// Four at once each find the note changed under them at most three times.
    #[test]
    fn shares_at_the_same_time_all_arrive() {
        let root = vault();
        std::thread::scope(|scope| {
            for i in 0..4 {
                let root = root.path();
                scope.spawn(move || add(root, &day(), &text(&format!("word{i}"), "")).unwrap());
            }
        });
        let note = read(&root, &places(root.path()).unwrap()[0].note);
        for i in 0..4 {
            assert_eq!(note.matches(&format!("word{i}")).count(), 1, "{note}");
        }
    }

    #[test]
    fn files_land_under_free_names_and_the_same_ones_once() {
        let (root, from) = (vault(), tempfile::tempdir().unwrap());
        std::fs::create_dir(root.path().join("Daily")).unwrap();
        std::fs::write(root.path().join("Daily/a.jpg"), "another").unwrap();
        let shared = files(
            &from,
            &[
                ("a.jpg", "image/jpeg", "a picture"),
                ("../b [1].pdf", "application/pdf", "a paper"),
            ],
        );
        for already in [false, true] {
            let added = add(root.path(), &day(), &shared).unwrap();
            assert_eq!(added.already, already);
            let wrote = ["Daily/a 1.jpg", "Daily/b 1.pdf", &added.rel];
            assert_eq!(added.wrote, wrote[if already { 3 } else { 0 }..]);
            let note = read(&root, &added.rel);
            let entry = "![[Daily/a 1.jpg]]\n[[Daily/b 1.pdf]]\n";
            assert!(note.ends_with(&format!("\n\n{entry}")), "{note}");
            assert_eq!(all(&root.path().join("Daily")).len(), 4);
        }
        assert_eq!(read(&root, "Daily/a.jpg"), "another");
        assert_eq!(read(&root, "Daily/a 1.jpg"), "a picture");
        let alone = add(root.path(), &To::Files, &shared).unwrap();
        assert_eq!((alone.rel.as_str(), alone.already), ("Daily/a 1.jpg", true));
        assert_eq!(alone.wrote, [""; 0], "nothing written");
    }

    #[test]
    fn a_share_that_fails_leaves_nothing() {
        let (root, from) = (vault(), tempfile::tempdir().unwrap());
        let shared = files(&from, &[("a.jpg", "image/jpeg", "a picture")]);
        // A day's note that is no text is left as it is, and the picture goes again.
        let note = places(root.path()).unwrap().remove(0).note;
        std::fs::create_dir(root.path().join("Daily")).unwrap();
        std::fs::write(root.path().join(&note), [0xff, 0xfe]).unwrap();
        let before = all(root.path());
        assert!(add(root.path(), &day(), &shared).is_err());
        assert!(add(root.path(), &To::Note, &text(" \n", "")).is_err());
        assert!(add(root.path(), &To::Clip, &text("no address", "")).is_err());
        assert!(add(root.path(), &To::Files, &text("words", "")).is_err());
        let gone = To::Day {
            template: "Templates/Gone.md".into(),
        };
        assert!(add(root.path(), &gone, &shared).is_err());
        assert_eq!(all(root.path()), before);

        // A vault that is not there is not made.
        let missing = root.path().join("Vault");
        for to in [day(), To::Note, To::Files] {
            assert!(add(&missing, &to, &shared).is_err());
        }
        assert!(places(&missing).is_err() && !missing.exists());
    }

    #[test]
    fn a_text_and_an_address_get_notes_of_their_own() {
        let root = vault();
        let words = text("Hello [[you]]\n# more", "Subject");
        for already in [false, true] {
            let added = add(root.path(), &To::Note, &words).unwrap();
            assert_eq!(
                (added.rel.as_str(), added.already),
                ("Hello you.md", already)
            );
        }
        assert_eq!(
            read(&root, "Hello you.md"),
            "Hello \\[\\[you\\]\\]\n\\# more\n"
        );
        std::fs::write(root.path().join("Hello you.md"), "Mine\n").unwrap();
        let added = add(root.path(), &To::Note, &words).unwrap();
        assert_eq!(added.rel, "Hello you 1.md");

        // The first clip makes the template, which the next goes through.
        let first = add(
            root.path(),
            &To::Clip,
            &text(&format!("{URL}#b"), "A page: \"x\""),
        )
        .unwrap();
        let note = read(&root, &first.rel);
        assert_eq!(
            clip::source(&note).as_deref(),
            Some("https://example.org/a")
        );
        assert!(clip::is_template(&read(&root, "Templates/Clip.md")));
        let next = add(root.path(), &To::Clip, &text(URL, "A page: \"x\"")).unwrap();
        assert_ne!(first.rel, next.rel);
        assert_eq!(all(&root.path().join("Templates")).len(), 2);
    }
}
