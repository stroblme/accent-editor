//! Android vault handle retained for the vault lifetime. Wrap the façade
//! without git, language servers or remote access; add a blocking event drain.

use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use accent_core::config::VaultConfig;
use accent_core::fs::Etag;
use accent_core::index::{Backlink, FileRow, OutLink};
use accent_core::markdown::LinkKind;
use accent_core::order::Order;
use accent_core::path::{self, FileType};
use accent_core::pdf::{self, PdfDoc};

use crate::ffi::convert::{
    self, Ebook, Elsewhere, Landing, LinkedFile, Note, PdfLink, SearchHit, TagCount,
};
use crate::ffi::error::{AccentError, Answer};
use crate::ffi::event::{self, Event};
use crate::ffi::fuzzy::Names;
use crate::local::Local;
use crate::vault::Backend;

#[derive(uniffi::Object)]
pub struct Vault {
    inner: crate::Vault,
    /// The receiver is `Send` but not `Sync`, and one caller drains it. See [`Vault::next_events`].
    events: Mutex<Receiver<crate::Event>>,
    /// The cache folders of the books read since the vault opened, kept from pruning while it is
    /// open: a tab may show any of them again.
    books: Mutex<Vec<accent_core::epub::Held>>,
    /// The vault's `preamble.sty`, which a page's formulas are read after.
    preamble: crate::preamble::Preamble,
}

#[uniffi::export]
impl Vault {
    /// Open `root` without a filesystem watcher, returning once the index opens.
    /// The worker scans asynchronously and emits [`Event::Progress`] and
    /// [`Event::Reconciled`]. Call [`Vault::rescan`] on foregrounding because
    /// inotify on emulated Android storage drops events.
    #[uniffi::constructor]
    pub fn open(root: String) -> Answer<Self> {
        let (inner, events) =
            crate::Vault::open_unwatched(Path::new(&root), VaultConfig::default())?;
        Ok(Vault {
            inner,
            events: Mutex::new(events),
            books: Mutex::default(),
            preamble: Default::default(),
        })
    }

    /// Render the desktop-compatible HTML fragment of the note `text` at `rel`: `accent://open/…`
    /// links, `accent://tag/…` tags, `accent://file/…` embeds, MathML read after the vault's
    /// `preamble.sty`, block `data-line` markers and heading slugs. A note's path picks its
    /// syntax, an `.org` file's org.
    pub fn to_html(&self, text: String, rel: String) -> String {
        let preamble = self.preamble.macros(&self.inner.root());
        accent_core::note::Syntax::of(&rel).to_html(&text, &rel, &preamble)
    }

    /// The vault root, as the walk canonicalised it.
    pub fn root(&self) -> String {
        self.inner.root().to_string_lossy().into_owned()
    }

    /// Walk the files again and bring the index level with them.
    pub fn rescan(&self) -> Answer<()> {
        Ok(self.inner.rescan()?)
    }

    /// Stop the walk that is running, keeping every file it has already indexed.
    ///
    /// The [`Event::Reconciled`] that ends it says `stopped`, and the vault then ignores
    /// [`Vault::rescan`] until [`Vault::resume_indexing`]. Opening it again resumes too.
    pub fn stop_indexing(&self) -> Answer<()> {
        Ok(self.inner.stop_indexing()?)
    }

    /// Walk again after [`Vault::stop_indexing`], indexing what the stopped walk had not reached.
    pub fn resume_indexing(&self) -> Answer<()> {
        Ok(self.inner.resume_indexing()?)
    }

    /// Drain events, waiting up to `timeout_ms` for the first. Blocks: call
    /// off the main thread. An empty result means the timeout expired.
    pub fn next_events(&self, timeout_ms: u64) -> Vec<Event> {
        let events = self.events.lock().unwrap_or_else(|e| e.into_inner());
        let first = match events.recv_timeout(Duration::from_millis(timeout_ms)) {
            Ok(e) => e,
            Err(_) => return Vec::new(),
        };
        std::iter::once(first)
            .chain(events.try_iter())
            .filter_map(event::narrow)
            .collect()
    }

    // ------------------------------------------------------------------------------- one file

    /// A note's text and the stamp a save has to be made against.
    pub fn read(&self, rel: String) -> Answer<Note> {
        let (text, etag) = self.inner.read(&rel)?;
        Ok(Note { text, etag })
    }

    /// Save `text` at `rel`, requiring the `expected` etag. Use `None` only
    /// when creating a file. [`crate::ffi::AccentError::ChangedOnDisk`] carries the
    /// current disk etag after refusal.
    pub fn save(&self, rel: String, text: String, expected: Option<Etag>) -> Answer<Etag> {
        Ok(self.inner.save(&rel, &text, expected)?)
    }

    /// [`Vault::save`] where nothing is, a note deleted on disk written back: a file put there
    /// meanwhile refuses it with [`crate::ffi::AccentError::ChangedOnDisk`] and is kept.
    pub fn save_new(&self, rel: String, text: String) -> Answer<Etag> {
        Ok(self.inner.save_new(&rel, &text)?)
    }

    /// Files a share wrote on the disk, for search to find without a walk. Answers at once, and a
    /// walk running takes them in as it ends.
    pub fn heard(&self, rels: Vec<String>) -> Answer<()> {
        rels.iter().try_for_each(|rel| self.inner.heard(rel))?;
        Ok(())
    }

    pub fn exists(&self, rel: String) -> bool {
        self.inner.exists(&rel)
    }

    /// The file's stamp, or `None` if it is not there.
    pub fn stat(&self, rel: String) -> Answer<Option<Etag>> {
        Ok(self.inner.stat(&rel)?)
    }

    /// Create a note, optionally from a template.
    pub fn create_note(&self, rel: String, template: Option<String>) -> Answer<()> {
        self.inner.create_note(&rel, template.as_deref())?;
        Ok(())
    }

    /// Delete a file. There is no trash here: Android has none to put it in.
    pub fn delete(&self, rel: String) -> Answer<()> {
        Ok(self.inner.delete(&rel)?)
    }

    pub fn create_dir(&self, rel: String) -> Answer<()> {
        Ok(self.inner.create_dir(&rel, true)?)
    }

    /// The vault-relative path an embed names, resolved through the index when it is written as
    /// a bare file name.
    pub fn asset(&self, rel: String) -> Option<String> {
        self.inner.asset(&rel)
    }

    /// The ebook `rel` as a note to read, from the cache under `cache` (the app's
    /// `cacheDir/books`) or converted into it, never written into the vault. Blocking.
    pub fn read_ebook(&self, rel: String, cache: String) -> Answer<Ebook> {
        let stop = crate::link::Stop::default();
        let read = self
            .inner
            .read_ebook(&rel, Path::new(&cache), &|_, _| (), &stop)?;
        let folder = read.note.parent().map(|f| f.to_string_lossy().into_owned());
        self.books
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(read.held);
        Ok(Ebook {
            text: read.text,
            folder: folder.unwrap_or_default(),
        })
    }

    /// Convert the ebook `rel` into a note beside it, its pictures in a folder of the note's name:
    /// the note's path. Blocking.
    pub fn convert_ebook(&self, rel: String) -> Answer<String> {
        Ok(self.inner.convert_ebook(&rel)?)
    }

    /// Return an absolute device path for PDF or image byte readers,
    /// resolved within the local vault.
    pub fn path_of(&self, rel: String) -> Answer<String> {
        Ok(self.inner.fetch(&rel)?.to_string_lossy().into_owned())
    }

    /// Where a link or a bookmark of the PDF at `from` into another file leads, as the desktop
    /// follows one. A file outside the vault, one that is not there and one that is no PDF are
    /// refused, and a page or a destination that file has not is said. Blocking.
    pub fn follow_pdf(&self, from: String, to: Elsewhere) -> Answer<Landing> {
        let refused = |why: &str| AccentError::Failed {
            reason: why.to_string(),
        };
        let root = self.inner.root();
        let dir = root.join(path::parent_dir(&from));
        let rel = path::linked(Some((&root, true)), &dir, &to.file)
            .ok_or_else(|| refused("not in this vault"))?;
        if path::file_type(&rel) != FileType::Pdf {
            return Err(refused("not a PDF"));
        }
        if !self.inner.exists(&rel) {
            return Err(refused("not in this vault"));
        }
        let dest = pdf::Remote::from(to.dest);
        let doc = PdfDoc::open(self.inner.fetch(&rel)?).map_err(AccentError::opening)?;
        let found = doc.destination(&dest)?;
        let (page, top) = found.unwrap_or_default();
        Ok(Landing {
            page: page as u32,
            top,
            missing: (found.is_none()).then(|| format!("No {dest} in {}", path::basename(&rel))),
            rel,
        })
    }

    // ------------------------------------------------------------------------------- the index

    /// Keep an opened file in search even when its folder is not walked.
    pub fn keep_opened(&self, rel: String) -> Answer<()> {
        Ok(self.inner.keep_opened(&rel)?)
    }

    /// The direct children of a vault-relative directory (`""` is the root) in the tree's
    /// `order`, a time order reading each row's time off the disk.
    pub fn list_dir_sorted(&self, rel: String, order: Order) -> Answer<Vec<FileRow>> {
        Ok(self.inner.list_dir_sorted(&rel, order)?)
    }

    /// Full-text search over the indexed notes, best first.
    pub fn search(
        &self,
        query: String,
        limit: u32,
        include_ignored: bool,
    ) -> Answer<Vec<SearchHit>> {
        let hits = self.inner.search(&query, limit as usize, include_ignored)?;
        Ok(convert::all(hits))
    }

    /// Every tag in the vault with how many files carry it, most used first.
    pub fn tags(&self) -> Answer<Vec<TagCount>> {
        Ok(self
            .local()
            .browse_tags()?
            .into_iter()
            .map(|(name, count)| TagCount { name, count })
            .collect())
    }

    pub fn files_with_tag(&self, tag: String) -> Answer<Vec<FileRow>> {
        Ok(self.inner.files_with_tag(&tag)?)
    }

    /// The notes that link to this one, with where in each the link sits.
    pub fn backlinks(&self, rel: String) -> Answer<Vec<Backlink>> {
        Ok(self.inner.backlinks(&rel)?)
    }

    /// The files the note at `rel` links to, as the index last read it ([`linked_files`]).
    pub fn links_from(&self, rel: String) -> Answer<Vec<LinkedFile>> {
        Ok(linked_files(self.inner.links_from(&rel)?))
    }

    /// Every note link that points into a page of this PDF: what paints as a highlight over it.
    pub fn pdf_links(&self, rel: String) -> Answer<Vec<PdfLink>> {
        Ok(convert::all(self.inner.pdf_links(&rel)?))
    }

    /// The files the filesystem touched most recently, which is what an empty switcher shows.
    pub fn recent_files(&self, limit: u32) -> Answer<Vec<String>> {
        Ok(self.inner.recent_files(limit as usize)?)
    }

    /// The switcher's names as the index has them, with the ignored and the missing notes `last`
    /// held, which [`Vault::names_on_disk`] reads anew.
    pub fn names(&self, last: Option<Arc<Names>>) -> Answer<Arc<Names>> {
        let local = self.local();
        let (files, aliases) = (local.switcher_files()?, local.switcher_aliases()?);
        let (ignored, missing) = last.map(|l| l.rest()).unwrap_or_default();
        Ok(Arc::new(Names::new(files, ignored, missing, aliases)))
    }

    /// `names` with the notes in the folders git ignores, walked again when `fresh`, and the ones
    /// linked to and not created yet; `None` when it holds them already. Reads the disk, and
    /// during the opening walk waits for that to find the ignored folders. Blocking.
    pub fn names_on_disk(&self, names: Arc<Names>, fresh: bool) -> Answer<Option<Arc<Names>>> {
        let (ignored, missing) = self.local().switcher_rest(fresh)?;
        let now = names.with(ignored, missing);
        Ok((now != *names).then(|| Arc::new(now)))
    }

    /// What a link target resolves to, or `None` when nothing in the vault answers to it.
    pub fn resolve_link(&self, target: String) -> Answer<Option<String>> {
        Ok(self.inner.resolve_link(&target)?)
    }

    /// Resolve `target`, falling back from [`Vault::resolve_link`] to its
    /// creation path on disk in unindexed trees, such as ignored `build/` or
    /// `node_modules`. `None` means the file is absent. A path climbing out of the vault, one
    /// from home and an absolute one that is no file from the vault's root are refused as outside
    /// it, the phone reading nothing there.
    pub fn follow(&self, target: String) -> Answer<Option<String>> {
        let absolute = target.starts_with('/');
        // Never the vault's file its `..` would fold to.
        let climbs = !absolute && !path::stays_inside("", &target);
        let found = match climbs {
            true => None,
            false => self.inner.follow(&target)?,
        };
        if found.is_none() && (climbs || absolute || target.starts_with("~/")) {
            return Err(crate::paths::outside(&target).into());
        }
        Ok(found)
    }

    // --------------------------------------------------------------------------- sync conflicts

    /// The conflict copies Syncthing left beside this note.
    pub fn conflicts_of(&self, rel: String) -> Answer<Vec<String>> {
        Ok(self.inner.conflicts_of(&rel)?)
    }

    /// Take the conflict copy as the note: its text replaces the original's, whose own text is
    /// kept beside it as a `*.sync-conflict-…-accent.md` copy. The incoming copy stays: removing
    /// it is the caller's job, through `delete`.
    pub fn adopt_conflict(&self, original: String, conflict: String) -> Answer<Etag> {
        let cap = Some(accent_core::fs::MAX_TEXT);
        Ok(self.inner.adopt_conflict(&original, &conflict, cap)?)
    }

    // ------------------------------------------------------------------------------- templates

    pub fn templates(&self) -> Answer<Vec<String>> {
        Ok(self.inner.templates()?)
    }

    /// The templates that name their own destination, which is what a daily note is.
    pub fn template_targets(&self) -> Answer<Vec<String>> {
        Ok(self.inner.template_targets()?)
    }

    /// Create or find a template's `accent-target:` and return its path.
    /// `None` means the template has no destination.
    pub fn note_from_template(&self, template: String) -> Answer<Option<String>> {
        Ok(self
            .inner
            .note_from_template(&template)?
            .map(|(rel, _)| rel))
    }

    /// The folder the templates are read from, which is where a reader is told to look.
    pub fn templates_dir(&self) -> String {
        self.inner.config().templates_dir
    }

    /// Where the note a template would make goes, without making it.
    pub fn template_target(&self, template: String) -> Answer<Option<String>> {
        Ok(self.inner.template_target(&template)?)
    }

    /// Read unexpanded `accent-target:` (for example, `Daily/{{date}}.md`)
    /// to distinguish dated from fixed destinations. `None` if absent.
    pub fn template_raw_target(&self, template: String) -> Answer<Option<String>> {
        let (text, _) = self.inner.read(&template)?;
        Ok(accent_core::template::parse(&text).target)
    }
}

impl Vault {
    fn local(&self) -> &Local {
        match &self.inner.backend {
            Backend::Local(local) => local,
            Backend::Remote(_) => unreachable!("a phone opens no remote vault"),
        }
    }
}

/// A note's links as the files they lead to, once each in the order the note first names them,
/// as the desktop's Links section lists them going out. Web links and links to the note's own
/// headings name no file.
fn linked_files(links: Vec<OutLink>) -> Vec<LinkedFile> {
    let mut files: Vec<LinkedFile> = Vec::new();
    for link in links {
        if link.kind == LinkKind::External || link.target.is_empty() {
            continue;
        }
        let missing = link.path.is_none();
        let rel_path = link
            .path
            .unwrap_or_else(|| accent_core::path::linked_path(&link.target));
        if !files.iter().any(|f| f.rel_path == rel_path) {
            files.push(LinkedFile { rel_path, missing });
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The phone's vault on `root`, unwatched as it opens one, its index in the folder `index`.
    fn opened(root: &Path, index: &Path) -> Vault {
        let (inner, events) =
            crate::Vault::open_unwatched_at(root, &index.join("index.db"), VaultConfig::default())
                .unwrap();
        Vault {
            inner,
            events: Mutex::new(events),
            books: Mutex::default(),
            preamble: Default::default(),
        }
    }

    /// A note's page reads its formulas after the vault's `preamble.sty`, once it is there.
    #[test]
    fn a_page_reads_the_vault_preamble() {
        let (root, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let v = opened(root.path(), index.path());
        let page = || v.to_html("$\\R$\n".into(), "n.md".into());
        assert!(page().contains("class=\"math math-inline\""));
        std::fs::write(root.path().join("preamble.sty"), "\\def\\R{\\mathbb{R}}").unwrap();
        assert!(page().contains("<math"), "{}", page());
    }

    /// The switcher has the index's names first and the ones the disk tells behind them, which it
    /// keeps when the index is read again, and says when the disk tells nothing new.
    #[test]
    fn the_switcher_lists_the_index_and_then_the_disk() {
        let (root, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::fs::create_dir(root.path().join("build")).unwrap();
        for (rel, text) in [
            (".gitignore", "build/\n"),
            ("build/Deep.md", ""),
            ("a.md", "[[Deep]] [[Ghost]]\n"),
        ] {
            std::fs::write(root.path().join(rel), text).unwrap();
        }
        let v = opened(root.path(), index.path());
        while !(v.next_events(5000).iter()).any(|e| matches!(e, Event::Reconciled { .. })) {}
        let rels = |names: &Names| {
            let rows = names.rank("md".into(), vec![]).into_iter();
            rows.map(|r| (r.rel, r.ignored, r.unwritten))
                .collect::<Vec<_>>()
        };
        let row = |rel: &str, ignored, unwritten| (rel.to_string(), ignored, unwritten);
        let names = v.names(None).unwrap();
        assert_eq!(rels(&names), [row("a.md", false, false)]);
        let whole = v.names_on_disk(names, true).unwrap().unwrap();
        let mut all = rels(&whole);
        all.sort();
        let ghost = row("Ghost.md", false, true);
        assert_eq!(
            all,
            [
                ghost,
                row("a.md", false, false),
                row("build/Deep.md", true, false)
            ]
        );
        let again = v.names(Some(whole.clone())).unwrap();
        assert!(*again == *whole);
        assert!(v.names_on_disk(again, false).unwrap().is_none());
    }

    /// A book reads from the cache, its pictures in the folder it names, and converts beside
    /// itself.
    #[test]
    fn an_ebook_reads_from_the_cache_and_converts_beside_itself() {
        let (root, index, cache) = (
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
            tempfile::tempdir().unwrap(),
        );
        std::fs::write(
            root.path().join("book.epub"),
            accent_core::epub::fixture::book(),
        )
        .unwrap();
        let v = opened(root.path(), index.path());
        let cache_root = cache.path().to_string_lossy().into_owned();
        let book = v.read_ebook("book.epub".into(), cache_root).unwrap();
        assert!(book.text.contains("# Interlude"));
        assert!(Path::new(&book.folder).join("book/img 1.png").is_file());
        assert!(!root.path().join("book.md").exists());
        assert_eq!(v.convert_ebook("book.epub".into()).unwrap(), "book.md");
        assert!(root.path().join("book/cover.png").is_file());
    }

    /// Keep mine over a note deleted on disk writes it back with its folder, and a file a sync put
    /// there meanwhile is kept, its etag answered for the banner to ask about.
    #[test]
    fn a_note_written_back_keeps_a_file_put_there_meanwhile() {
        let (root, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let v = opened(root.path(), index.path());
        let (rel, path) = ("Sub/n.md".to_string(), root.path().join("Sub/n.md"));
        v.save_new(rel.clone(), "mine".into()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "mine");
        std::fs::write(&path, "theirs").unwrap();
        let refused = v.save_new(rel, "mine".into());
        assert!(matches!(
            refused,
            Err(crate::ffi::AccentError::ChangedOnDisk { current })
                if current == Etag::of(&path).unwrap()
        ));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "theirs");
    }

    /// A PDF's link into another file finds the page or the destination it names there, and says
    /// what is not there: that place in it, or the file itself, in the vault.
    #[test]
    fn a_link_into_another_pdf_leads_to_its_place() {
        if !pdf::available() {
            eprintln!("skipping: no libpdfium");
            return;
        }
        use crate::ffi::convert::{LinkTarget, Remote};
        let (base, index) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let root = base.path().join("vault");
        std::fs::create_dir_all(root.join("a")).unwrap();
        let page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 200]";
        let paper = crate::tests::pdf_of(&[
            "<</Type/Catalog/Pages 2 0 R/Outlines 4 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
            format!(
                "{page}/Annots[<</Subtype/Link/Rect[0 0 9 9]/A<</S/GoToR/F(../b.pdf)/D[1/XYZ 0 150 0]>>>>]>>"
            ),
            "<</Type/Outlines/First 5 0 R/Last 5 0 R/Count 1>>".to_string(),
            "<</Title(There)/Parent 4 0 R/A<</S/GoToR/F(../b.pdf)/D(end)>>>>".to_string(),
        ]);
        std::fs::write(root.join("a/paper.pdf"), &paper).unwrap();
        std::fs::write(base.path().join("out.pdf"), &paper).unwrap();
        std::fs::write(root.join("n.md"), "").unwrap();
        let other = crate::tests::pdf_of(&[
            "<</Type/Catalog/Pages 2 0 R/Dests<</end[4 0 R/XYZ 0 50 0]>>>>".to_string(),
            "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>".to_string(),
            format!("{page}>>"),
            format!("{page}>>"),
        ]);
        std::fs::write(root.join("b.pdf"), other).unwrap();
        let v = opened(&root, index.path());
        let session =
            crate::ffi::PdfSession::open(v.path_of("a/paper.pdf".into()).unwrap()).unwrap();
        let follow = |to| v.follow_pdf("a/paper.pdf".into(), to);

        let LinkTarget::File { to } = session.links(0).unwrap().remove(0).target else {
            panic!("no link into another file")
        };
        let led = follow(to).unwrap();
        assert_eq!(
            (led.rel.as_str(), led.page, led.top),
            ("b.pdf", 1, Some(50.0))
        );
        assert_eq!(led.missing, None);
        let marked = session.outline().unwrap().remove(0).file.unwrap();
        let led = follow(marked).unwrap();
        assert_eq!((led.page, led.top), (1, Some(150.0)));

        let to = |file: &str, dest| Elsewhere {
            file: file.into(),
            dest,
        };
        let page = |page| Remote::Page { page, y: None };
        assert_eq!(
            follow(to("../b.pdf", page(8))).unwrap().missing.as_deref(),
            Some("No page 9 in b.pdf")
        );
        let name = Remote::Named {
            name: b"gone".to_vec(),
        };
        assert_eq!(
            follow(to("../b.pdf", name)).unwrap().missing.as_deref(),
            Some("No destination gone in b.pdf")
        );
        for (file, why) in [
            ("../../out.pdf", "not in this vault"),
            ("gone.pdf", "not in this vault"),
            ("../n.md", "not a PDF"),
        ] {
            let refused = follow(to(file, page(0)));
            assert!(
                matches!(&refused, Err(AccentError::Failed { reason }) if reason == why),
                "{file}"
            );
        }
    }

    /// A link out of the vault is refused as one, and an absolute path is the vault's own first.
    #[test]
    fn a_link_out_of_the_vault_is_said_to_be_one() {
        let root = tempfile::tempdir().unwrap();
        let index = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("x.md"), "").unwrap();
        let v = opened(root.path(), index.path());
        for out in ["notes/../../x.md", "~/x.md", "/etc/hosts"] {
            let refused = v.follow(out.to_string()).unwrap_err().to_string();
            assert_eq!(refused, format!("{out} is outside the vault"));
        }
        assert_eq!(v.follow("/x.md".into()).unwrap().as_deref(), Some("x.md"));
        assert_eq!(v.follow("gone.md".into()).unwrap(), None);
    }

    #[test]
    fn opened_ignored_note_is_searchable_through_android_vault() {
        let root = tempfile::tempdir().unwrap();
        let index = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(".gitignore"), "build/\n").unwrap();
        std::fs::create_dir(root.path().join("build")).unwrap();
        std::fs::write(root.path().join("build/out.md"), "zorblat\n").unwrap();
        let v = opened(root.path(), index.path());
        assert!(
            v.search("zorblat".to_string(), 10, false)
                .unwrap()
                .is_empty()
        );
        v.keep_opened("build/out.md".to_string()).unwrap();
        assert!(crate::tests::poll_until(
            || !v
                .search("zorblat".to_string(), 10, false)
                .unwrap()
                .is_empty(),
            crate::tests::BUDGET,
        ));
    }

    /// A file a resume's rescan finds, synced while the app was away, counts as used once the
    /// burst of files it added has ended, a phone having no watcher to hear of it sooner.
    #[test]
    fn a_file_a_rescan_finds_counts_as_used() {
        let root = tempfile::tempdir().unwrap();
        let index = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("old.md"), "a").unwrap();
        let v = opened(root.path(), index.path());
        let heard = |wanted: &dyn Fn(&Event) -> bool| {
            let end = std::time::Instant::now() + crate::tests::BUDGET;
            while std::time::Instant::now() < end {
                if v.next_events(100).iter().any(wanted) {
                    return true;
                }
            }
            false
        };
        assert!(heard(&|e| matches!(e, Event::Reconciled { .. })));
        std::fs::write(root.path().join("synced.md"), "b").unwrap();
        v.rescan().unwrap();
        assert!(heard(
            &|e| matches!(e, Event::FilesUsed { rels } if rels == &["synced.md"])
        ));
    }

    /// Browse's tree comes in the order picked, the times read off the disk.
    #[test]
    fn a_folder_lists_in_the_order_picked() {
        use accent_core::order::Sort;
        let root = tempfile::tempdir().unwrap();
        let index = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("old.md"), "a").unwrap();
        std::fs::write(root.path().join("new.md"), "b").unwrap();
        std::fs::create_dir(root.path().join("Folder")).unwrap();
        for (rel, secs) in [("old.md", 1_000), ("Folder", 2_000), ("new.md", 3_000)] {
            let at = std::time::UNIX_EPOCH + Duration::from_secs(secs);
            let file = std::fs::File::open(root.path().join(rel)).unwrap();
            file.set_modified(at).unwrap();
        }
        let v = opened(root.path(), index.path());
        let listed = |sort, folders_among_files| {
            let order = Order {
                sort,
                folders_among_files,
            };
            let rows = v.list_dir_sorted(String::new(), order).unwrap();
            rows.into_iter().map(|r| r.rel_path).collect::<Vec<_>>()
        };
        // The index lists them once the walk has written them.
        assert!(crate::tests::poll_until(
            || listed(Sort::NameAsc, false).len() == 3,
            crate::tests::BUDGET,
        ));
        assert_eq!(listed(Sort::NameAsc, false), ["Folder", "new.md", "old.md"]);
        assert_eq!(
            listed(Sort::ModifiedOld, false),
            ["Folder", "old.md", "new.md"]
        );
        assert_eq!(
            listed(Sort::ModifiedNew, true),
            ["new.md", "Folder", "old.md"]
        );
    }

    /// Verify template creation returns the same path on repeated requests,
    /// preserving daily-note behavior.
    #[test]
    fn a_template_hands_back_the_note_it_made() {
        let root = tempfile::tempdir().unwrap();
        let index = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("Templates")).unwrap();
        std::fs::write(
            root.path().join("Templates/Log.md"),
            "---\naccent-target: Logs/{{title}}.md\n---\n# Log\n",
        )
        .unwrap();
        let v = opened(root.path(), index.path());
        let made = || {
            v.note_from_template("Templates/Log.md".to_string())
                .unwrap()
        };
        assert_eq!(made().as_deref(), Some("Logs/Log.md"));
        assert_eq!(
            std::fs::read_to_string(root.path().join("Logs/Log.md")).unwrap(),
            "# Log\n"
        );
        assert_eq!(made().as_deref(), Some("Logs/Log.md"));
        assert_eq!(v.templates_dir(), "Templates");
        // The target as written, which is what tells a dated one, the daily note's, apart.
        let raw = v
            .template_raw_target("Templates/Log.md".to_string())
            .unwrap();
        assert_eq!(raw.as_deref(), Some("Logs/{{title}}.md"));
    }

    /// Browse's Links going out lists each file once, in the order the note first names it, a
    /// link nothing answers to as the file New File would write; web links and the note's own
    /// headings name no file.
    #[test]
    fn a_notes_way_out_is_one_row_per_file() {
        let link = |target: &str, path: Option<&str>, kind| OutLink {
            target: target.to_string(),
            path: path.map(str::to_string),
            kind,
            anchor: None,
            byte_start: 0,
        };
        let rows = linked_files(vec![
            link("Beta", Some("Beta.md"), LinkKind::Wiki),
            link("https://example.org", None, LinkKind::External),
            link("", None, LinkKind::Wiki),
            link("Missing idea", None, LinkKind::Wiki),
            link("Beta", Some("Beta.md"), LinkKind::Wiki),
            link("diagram.png", Some("diagram.png"), LinkKind::Embed),
        ]);
        let rows: Vec<(&str, bool)> = rows
            .iter()
            .map(|f| (f.rel_path.as_str(), f.missing))
            .collect();
        assert_eq!(
            rows,
            [
                ("Beta.md", false),
                ("Missing idea.md", true),
                ("diagram.png", false)
            ]
        );
    }
}
