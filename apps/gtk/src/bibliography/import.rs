use super::edit::{
    apply, edited, field, field_choices, form_dialog, form_view, form_window, review,
};
use super::*;
use crate::statusbar::Bytes;
use accent_api::Vault;
use accent_api::link::Stop;
use accent_core::bib::Attachment;
use accent_core::pdf::PdfDoc;
use accent_core::pdf_text;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A PDF to attach: its path relative to the bibliography, and the file of this machine's that is
/// copied there, `None` for one the vault holds already.
#[derive(Clone)]
struct Paper {
    relative: String,
    local: Option<PathBuf>,
}

impl Paper {
    /// The vault's file `rel`, for the bibliography `bib`.
    fn held(rel: &str, bib: &str) -> Result<Self, String> {
        let file = Attachment {
            description: String::new(),
            path: rel.into(),
            kind: "PDF".into(),
        };
        let mut files = bib::rebase_files("", bib, &[file]).map_err(|e| e.to_string())?;
        Ok(Self {
            relative: files.remove(0).path,
            local: None,
        })
    }

    /// What its first pages name it by and the page that does, and an entry to fill in where none
    /// does, begun with the title and author it says it has.
    fn read(&self, vault: &Vault, bib: &str, stop: &Stop) -> Result<Named, String> {
        let path = match &self.local {
            Some(path) => path.clone(),
            None => {
                let rel = bib::attachment_path(bib, &self.relative).map_err(|e| e.to_string())?;
                (vault.fetch_with(&rel, &|_, _| (), stop)).map_err(|e| e.to_string())?
            }
        };
        is_pdf(&path)?;
        // One whose text does not come says why as it is opened.
        let text = pdf_text::extractor().and_then(|with| {
            pdf_text::first_pages(&with, &path, Identifier::PAGES, &|| stop.stopped()).ok()
        });
        if let Some(found) = Identifier::find(&text.unwrap_or_default().body) {
            return Ok((Some(found), bib::draft("", "")));
        }
        let info = PdfDoc::open(&path).map_err(|e| e.to_string())?.info();
        let said = |what: Option<String>| what.unwrap_or_default();
        Ok((None, bib::draft(&said(info.title), &said(info.author))))
    }
}

/// What [`Paper::read`] answers.
type Named = (Option<(Identifier, usize)>, String);

/// The PDF a reference is added with.
enum Full {
    None,
    /// Downloaded, from this address where one is given.
    Download(String),
    Attach(Paper),
}

/// Add Reference's first page: an identifier or BibTeX, and the PDF the reference comes with.
struct Input {
    /// The bibliography it adds to.
    path: String,
    id: gtk::Entry,
    /// What `id` reads as and who is asked about it.
    hint: gtk::Label,
    raw: gtk::TextBuffer,
    /// From PDF….
    from: gtk::Button,
    /// Whether and where from to download a PDF, in whose place `attached` names the one taken.
    download: gtk::Box,
    attached: gtk::Box,
    name: gtk::Label,
    paper: RefCell<Option<Paper>>,
    /// The identifier the PDF taken last gave, which the next one's replaces.
    found: RefCell<String>,
    /// Review Reference.
    review: gtk::Button,
    error: gtk::Label,
    /// Ends the reading of a PDF as the dialog closes.
    stop: Stop,
}

impl Input {
    /// Take `paper` as the reference's PDF, and what it is known by as the identifier.
    fn take(self: &Rc<Self>, vault: Arc<Vault>, paper: Paper) {
        self.error.set_text("");
        wait(&self.from, true);
        self.review.set_sensitive(false);
        let this = self.clone();
        glib::spawn_future_local(async move {
            let name = accent_core::path::basename(&paper.relative).to_string();
            let (read, bib, stop) = (paper.clone(), this.path.clone(), this.stop.clone());
            let what = format!("read {name}");
            let named = work::attempt(&what, move || read.read(&vault, &bib, &stop)).await;
            wait(&this.from, false);
            this.review.set_sensitive(true);
            let (id, draft) = match named {
                Ok(named) => named,
                Err(_) if this.stop.stopped() => return,
                Err(why) => return this.error.set_text(&why),
            };
            if let Some((id, page)) = id {
                let id = id.to_string();
                this.id.set_text(&id);
                this.hint.set_label(&hint(&id, Some(page)));
                *this.found.borrow_mut() = id;
            } else if *this.found.borrow() == this.id.text().as_str() {
                this.id.set_text("");
                let none = format!("No DOI, arXiv number or ISBN found in {name}");
                this.hint.set_label(&none);
                this.found.borrow_mut().clear();
            }
            // BibTeX that was typed or pasted stays.
            if !this.raw.is_modified() {
                this.raw.set_text(&draft);
                this.raw.set_modified(false);
            }
            this.attach(Some(paper));
        });
    }

    /// Show `paper` as the one to attach, or with `None` the ways to download one.
    fn attach(&self, paper: Option<Paper>) {
        self.download.set_visible(paper.is_none());
        self.attached.set_visible(paper.is_some());
        if let Some(paper) = &paper {
            self.name
                .set_label(&format!("{} will be attached", paper.relative));
        }
        *self.paper.borrow_mut() = paper;
    }
}

/// Let `button` show a spinner in its label's room ([`wait`]).
fn spins(button: &gtk::Button) {
    let label = gtk::Stack::new();
    label.add_named(&gtk::Label::new(button.label().as_deref()), Some("idle"));
    label.add_named(&adw::Spinner::new(), Some("busy"));
    button.set_child(Some(&label));
}

/// Grey `button` and spin it while what it began is `on`.
fn wait(button: &gtk::Button, on: bool) {
    button.set_sensitive(!on);
    if let Some(label) = button.child().and_downcast::<gtk::Stack>() {
        label.set_visible_child_name(if on { "busy" } else { "idle" });
    }
}

/// Refuse a file that does not begin as a PDF does, such as a web page saved under its name.
fn is_pdf(path: &Path) -> Result<(), String> {
    use std::io::Read;
    let mut signature = [0; 1024];
    let count = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut signature))
        .map_err(|e| e.to_string())?;
    match signature[..count].windows(5).any(|s| s == b"%PDF-") {
        true => Ok(()),
        false => Err("The selected file is not a PDF".into()),
    }
}

/// Let the reader choose a PDF of this machine's.
async fn choose_pdf(parent: &adw::ApplicationWindow, title: &str) -> Option<PathBuf> {
    #[cfg(feature = "bench")]
    if let Some(file) = super::bench::CHOSEN.take() {
        return Some(file);
    }
    let dialog = gtk::FileDialog::builder().title(title).build();
    let filter = gtk::FileFilter::new();
    filter.add_mime_type("application/pdf");
    let filters = gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    dialog.set_filters(Some(&filters));
    dialog.open_future(Some(parent)).await.ok()?.path()
}

impl App {
    /// Add Reference into the bibliography `path`, its DOI and its PDF's address filled in with
    /// `doi` and `pdf`, or its PDF taken from the vault's `paper`.
    pub(crate) fn add_reference(
        self: &Rc<Self>,
        path: &str,
        doi: &str,
        pdf: &str,
        paper: Option<&str>,
    ) {
        let form = dialogs::form();
        let id = field(&form, "DOI, arXiv number, ISBN or PubMed ID", doi);
        let from = gtk::Button::with_label("From PDF…");
        spins(&from);
        form.remove(&id);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&id);
        row.append(&from);
        form.append(&row);
        let read = gtk::Label::builder().wrap(true).xalign(0.0).build();
        read.add_css_class("dimmed");
        read.add_css_class("caption");
        read.set_label(&hint(doi, None));
        id.connect_changed(glib::clone!(
            #[weak]
            read,
            move |id| read.set_label(&hint(&id.text(), None))
        ));
        form.append(&read);
        let raw = gtk::TextBuffer::new(None::<&gtk::TextTagTable>);
        let view = gtk::TextView::builder()
            .buffer(&raw)
            .monospace(true)
            .wrap_mode(gtk::WrapMode::WordChar)
            .height_request(120)
            .build();
        form.append(
            &gtk::Label::builder()
                .label("Paste BibTeX or create an entry")
                .xalign(0.0)
                .build(),
        );
        form.append(&view);
        raw.set_text(&bib::draft("", ""));
        raw.set_modified(false);
        let fetched = dialogs::form();
        let download = gtk::CheckButton::with_label("Download PDF after adding the reference");
        download.set_active(self.config.borrow().bibliography_download_pdf);
        fetched.append(&download);
        let direct = field(&fetched, "PDF URL (optional)", pdf);
        form.append(&fetched);
        let attached = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        attached.append(&gtk::Image::from_icon_name("mail-attachment-symbolic"));
        let name = gtk::Label::builder()
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .xalign(0.0)
            .hexpand(true)
            .build();
        attached.append(&name);
        let drop = crate::widgets::icon_button("window-close-symbolic", "Do Not Attach");
        attached.append(&drop);
        attached.set_visible(false);
        form.append(&attached);
        let note = gtk::Label::builder()
            .label(format!("Destination: {path}"))
            .wrap(true)
            .xalign(0.0)
            .build();
        form.append(&note);
        let dialog = form_window("Add Reference");
        let pages = adw::NavigationView::new();
        let (toolbar, button, error) = form_view("Review Reference", &form);
        spins(&button);
        pages.add(&adw::NavigationPage::new(&toolbar, "Add Reference"));
        dialog.set_child(Some(&pages));
        let input = Rc::new(Input {
            path: path.to_string(),
            id,
            hint: read,
            raw,
            from,
            download: fetched,
            attached,
            name,
            paper: RefCell::default(),
            found: RefCell::default(),
            review: button.clone(),
            error,
            stop: Stop::default(),
        });
        drop.connect_clicked(glib::clone!(
            #[weak]
            input,
            move |_| input.attach(None)
        ));
        let vault = self.vault().cloned();
        let (window, chosen) = (self.window.clone(), vault.clone());
        input.from.connect_clicked(glib::clone!(
            #[weak]
            input,
            move |_| {
                let (window, vault) = (window.clone(), chosen.clone());
                glib::spawn_future_local(async move {
                    let Some(file) = choose_pdf(&window, "Add Reference from PDF").await else {
                        return;
                    };
                    let (Some(vault), Some(name)) = (vault, file.file_name()) else {
                        return;
                    };
                    let paper = match crate::attach::in_vault(&vault, &file) {
                        Some(rel) => Paper::held(&rel, &input.path),
                        None => Ok(Paper {
                            relative: format!("papers/{}", name.to_string_lossy()),
                            local: Some(file),
                        }),
                    };
                    match paper {
                        Ok(paper) => input.take(vault, paper),
                        Err(why) => input.error.set_text(&why),
                    }
                });
            }
        ));
        let cancel = gio::Cancellable::new();
        let app = self.clone();
        button.connect_clicked(glib::clone!(
            #[weak]
            pages,
            #[weak]
            input,
            #[strong]
            cancel,
            move |button| {
                let error = input.error.clone();
                error.set_text("");
                let typed = input.id.text().to_string();
                let raw = (input.raw)
                    .text(&input.raw.start_iter(), &input.raw.end_iter(), false)
                    .to_string();
                let id = Identifier::parse(&typed);
                if id.is_none() && !typed.trim().is_empty() {
                    return error.set_text(&hint(&typed, None));
                }
                if id.is_none()
                    && let Err(e) = Library::parse(&raw)
                {
                    return error.set_text(&e.to_string());
                }
                let download = download.is_active();
                if app.config.borrow().bibliography_download_pdf != download {
                    app.config.borrow_mut().bibliography_download_pdf = download;
                    if let Some(shell) = app.shell.upgrade() {
                        shell.save_config_soon();
                    }
                }
                let pdf = match &*input.paper.borrow() {
                    Some(paper) => Full::Attach(paper.clone()),
                    None if download => Full::Download(direct.text().to_string()),
                    None => Full::None,
                };
                let Some(id) = id else {
                    return app.review_import(&pages, &error, &input.path, raw, pdf);
                };
                wait(button, true);
                input.from.set_sensitive(false);
                let (app, path, pages) = (app.clone(), input.path.clone(), pages.clone());
                let from = input.from.clone();
                let (button, cancel) = (button.clone(), cancel.clone());
                glib::spawn_future_local(async move {
                    let fetched = web::metadata(&id, &cancel).await;
                    wait(&button, false);
                    from.set_sensitive(true);
                    match fetched {
                        Ok(raw) => app.review_import(&pages, &error, &path, raw, pdf),
                        Err(_) if cancel.is_cancelled() => {}
                        Err(why) => error.set_text(&format!("Cannot retrieve reference: {why}")),
                    }
                });
            }
        ));
        if let (Some(vault), Some(rel)) = (vault, paper) {
            match Paper::held(rel, path) {
                Ok(paper) => input.take(vault, paper),
                Err(why) => input.error.set_text(&why),
            }
        }
        // The dialog holds the page's state, which its buttons only borrow.
        dialog.connect_closed(move |_| {
            cancel.cancel();
            input.stop.stop();
        });
        dialog.present(Some(&self.window));
    }

    /// Add Reference's second page: `raw`'s fields to review, then the entry put into `path` and
    /// `pdf` downloaded or attached. What keeps the page from coming is said in `said`, on
    /// the first page, whose input stays.
    fn review_import(
        self: &Rc<Self>,
        pages: &adw::NavigationView,
        said: &gtk::Label,
        path: &str,
        raw: String,
        pdf: Full,
    ) {
        let (pages, said) = (pages.clone(), said.clone());
        self.with_tab(path, Opened::Kept, "add reference", move |app, tab| {
            let imported = match Library::parse(&raw) {
                Ok(b) => b,
                Err(e) => return said.set_text(&format!("Cannot import reference: {e}")),
            };
            if imported.entries.len() != 1 {
                return said.set_text("Import one reference at a time");
            }
            let before = tab.text();
            let destination = match Library::parse(&before) {
                Ok(b) => b,
                Err(e) => return said.set_text(&format!("Cannot read bibliography: {e}")),
            };
            let new = &imported.entries[0];
            let same_doi = bib::doi(&imported.value(new, "doi")).and_then(|doi| {
                (destination.entries.iter())
                    .find(|e| bib::doi(&destination.value(e, "doi")).as_ref() == Some(&doi))
            });
            if let Some(existing) = same_doi.or_else(|| destination.holding(&imported, new)) {
                return said.set_text(&format!(
                    "{} is already in this bibliography. Use Refresh Metadata, Download PDF or Attach PDF.",
                    existing.key
                ));
            }
            let form = dialogs::form();
            let mut proposed = imported
                .generate_key(0, &app.config.borrow().bibliography_key_pattern)
                .unwrap_or_else(|_| imported.entries[0].key.clone());
            let base = proposed.clone();
            let mut n = 2;
            while destination.entries.iter().any(|e| e.key == proposed) {
                proposed = format!("{base}_{n}");
                n += 1;
            }
            let key = field(&form, "Citation Key", &proposed);
            let mut rows = Vec::new();
            for f in &imported.entries[0].fields {
                let old = imported.value(&imported.entries[0], &f.name);
                let entry = field(&form, &f.name, &old);
                rows.push((f.name.clone(), old, entry));
            }
            form.append(
                &gtk::Label::builder()
                    .label(format!("Destination: {}", tab.rel()))
                    .wrap(true)
                    .xalign(0.0)
                    .build(),
            );
            let (toolbar, button, error) = form_view("Add Reference", &form);
            pages.push(&adw::NavigationPage::new(&toolbar, "Review Reference"));
            let target = tab.clone();
            let parent = app.clone();
            let add = move || -> Result<(), String> {
                let mut text = imported.rename(0, &key.text()).map_err(|e| e.to_string())?;
                for (name, old, entry) in &rows {
                    if entry.text().as_str() != old {
                        text = edited(&text, |b| b.set_field(0, name, &entry.text()))?;
                    }
                }
                let incoming = Library::parse(&text).map_err(|e| e.to_string())?;
                let after = incoming
                    .copy_entries(&[0], &before)
                    .map_err(|e| e.to_string())?;
                apply(&target, &before, &after)?;
                let entry = &incoming.entries[0];
                let doi = bib::doi(&incoming.value(entry, "doi"));
                let arxiv = incoming.arxiv_pdf(entry);
                let key = key.text().to_string();
                // The reference is in already, so a failure is told, not kept in the dialog.
                match &pdf {
                    Full::Attach(paper) => {
                        if let Err(why) = parent.attach_pdf(&target, key, paper.clone()) {
                            parent.cannot("attach PDF (reference kept)", why);
                        }
                    }
                    Full::Download(direct) => {
                        let direct = direct.trim().to_string();
                        let rel = pdf_path(&key);
                        // Nothing to try without one, as for a manual entry; the switch stays quiet.
                        if (doi.is_some() || arxiv.is_some() || !direct.is_empty())
                            && let Err(why) =
                                parent.fetch_pdf(&target, key, doi, direct, arxiv, rel)
                        {
                            parent.cannot("download PDF (reference kept)", why);
                        }
                    }
                    Full::None => {}
                }
                Ok(())
            };
            button.connect_clicked(glib::clone!(
                #[weak]
                pages,
                move |_| match add() {
                    Ok(()) => {
                        let dialog = pages.ancestor(adw::Dialog::static_type());
                        if let Some(dialog) = dialog.and_downcast::<adw::Dialog>() {
                            dialog.close();
                        }
                    }
                    Err(why) => error.set_text(&why),
                }
            ));
        });
    }

    pub(super) fn refresh_reference(self: &Rc<Self>, tab: &Rc<Tab>, bib: Library, index: usize) {
        let doi = bib.value(&bib.entries[index], "doi");
        let Some(doi) = bib::doi(&doi) else {
            return self.toast("Add a valid DOI to this reference");
        };
        let app = self.clone();
        let tab = tab.clone();
        let line = format!("Retrieving metadata for {}…", bib.entries[index].key);
        glib::spawn_future_local(async move {
            let cancel = gio::Cancellable::new();
            let fetching = web::by_doi(&doi, &cancel);
            let result = web::on_bar(&app, move || line.clone(), &cancel, fetching).await;
            if cancel.is_cancelled() {
                return app.toast("Metadata refresh stopped");
            }
            let raw = match result {
                Ok(s) => s,
                Err(why) => return app.cannot("refresh metadata", why),
            };
            let incoming = match Library::parse(&raw) {
                Ok(b) => b,
                Err(e) => return app.cannot("read metadata", e),
            };
            let form = dialogs::form();
            // Each row takes the field's value: resolve provider macros rather than introducing
            // undefined strings locally.
            let rows = field_choices(
                &form,
                &incoming.entries[0].fields,
                |name| bib.value(&bib.entries[index], name),
                |name| incoming.value(&incoming.entries[0], name),
            );
            if rows.is_empty() {
                return app.toast("Reference metadata is up to date");
            }
            let target = tab.clone();
            let parent = app.clone();
            form_dialog(
                &app,
                "Review Metadata Changes",
                "Review Changes",
                &form,
                move || {
                    let mut after = bib.source.clone();
                    for (name, value, choice) in &rows {
                        if choice.is_active() {
                            after = edited(&after, |b| b.set_field(index, name, value))?;
                        }
                    }
                    if target.text() != bib.source {
                        return Err("Bibliography changed. Refresh again".into());
                    }
                    review(
                        &parent,
                        &target,
                        "Update Reference Metadata",
                        bib.source.clone(),
                        after,
                    );
                    Ok(())
                },
            );
        });
    }

    pub(super) fn download_reference(self: &Rc<Self>, tab: &Rc<Tab>, bib: Library, index: usize) {
        let form = dialogs::form();
        let url = field(
            &form,
            "PDF URL (optional, uses the DOI, then the arXiv ID, if empty)",
            "",
        );
        let email = field(
            &form,
            "Unpaywall Email (optional, shared for open-access lookup)",
            &self.config.borrow().bibliography_unpaywall_email,
        );
        let key = bib.entries[index].key.clone();
        let path = field(&form, "PDF Path Relative to Bibliography", &pdf_path(&key));
        let note = "The reference is kept if downloading fails. A login page is not saved as a PDF. Existing attachments are never overwritten.";
        form.append(
            &gtk::Label::builder()
                .label(note)
                .wrap(true)
                .xalign(0.0)
                .build(),
        );
        let parent = self.clone();
        let target = tab.clone();
        form_dialog(self, "Download PDF", "Download", &form, move || {
            let entry = &bib.entries[index];
            let doi = bib::doi(&bib.value(entry, "doi"));
            let email = email.text().trim().to_string();
            if parent.config.borrow().bibliography_unpaywall_email != email {
                parent.config.borrow_mut().bibliography_unpaywall_email = email;
                if let Some(shell) = parent.shell.upgrade() {
                    shell.save_config_soon();
                }
            }
            let url = url.text().trim().to_string();
            let arxiv = bib.arxiv_pdf(entry);
            parent.fetch_pdf(&target, key.clone(), doi, url, arxiv, path.text().into())
        });
    }
    /// Download `key`'s PDF to `rel` beside the bibliography and attach it: from `url` alone when
    /// there is one, else from the DOI's open-access and publisher copies, then from `arxiv`. The
    /// status bar says how far it has got, its Stop beside it; failing leaves the reference as it is.
    fn fetch_pdf(
        self: &Rc<Self>,
        tab: &Rc<Tab>,
        key: String,
        doi: Option<String>,
        url: String,
        arxiv: Option<String>,
        rel: String,
    ) -> Result<(), String> {
        let dest = bib::attachment_path(&tab.rel(), &rel).map_err(|e| e.to_string())?;
        if url.is_empty() && doi.is_none() && arxiv.is_none() {
            return Err("Enter a PDF URL or add a DOI or arXiv ID to the reference".into());
        }
        let Some(vault) = self.vault().cloned() else {
            return Err("Open a vault to download attachments".into());
        };
        let email = self.config.borrow().bibliography_unpaywall_email.clone();
        let name = accent_core::path::basename(&dest).to_string();
        let (app, tab) = (self.clone(), tab.clone());
        glib::spawn_future_local(async move {
            let cancel = gio::Cancellable::new();
            let counted = Rc::new(Bytes::default());
            let finding = Rc::new(Cell::new(url.is_empty() && doi.is_some()));
            let line = {
                let (counted, finding) = (counted.clone(), finding.clone());
                let (looking, what) = (
                    format!("Finding a PDF for {key}…"),
                    format!("Downloading {name}"),
                );
                move || match finding.get() {
                    true => looking.clone(),
                    false => counted.line(&what).unwrap_or_else(|| format!("{what}…")),
                }
            };
            let saved = dest.clone();
            let fetching = async {
                let urls = if url.is_empty() {
                    let mut urls = match &doi {
                        Some(doi) => web::pdf_urls(doi, &email, &cancel).await,
                        None => Vec::new(),
                    };
                    urls.extend(arxiv);
                    urls
                } else {
                    vec![url]
                };
                finding.set(false);
                let bytes = web::pdf(&urls, &cancel, &counted).await?;
                Ok::<_, String>(
                    work::attempt("save PDF", move || {
                        if let Some(dir) = std::path::Path::new(&saved).parent() {
                            vault.create_dir(&dir.to_string_lossy(), true)?;
                        }
                        vault.write_file(&saved, &bytes)
                    })
                    .await,
                )
            };
            let app = &app;
            match web::on_bar(app, line, &cancel, fetching).await {
                // A Stop during the save is too late: the save goes on, and so does this.
                Err(_) if cancel.is_cancelled() => app.toast("Download stopped (reference kept)"),
                Err(why) => {
                    let (weak, key) = (Rc::downgrade(app), key.clone());
                    let text = format!("Cannot download PDF (reference kept): {why}");
                    app.toast_with(&text, "Attach PDF…", move || {
                        if let Some(app) = weak.upgrade()
                            && let Ok(bib) = Library::parse(&tab.text())
                            && let Some(index) = bib.entries.iter().position(|e| e.key == key)
                        {
                            app.attach_reference(&tab, bib, index);
                        }
                    });
                }
                Ok(Err(why)) => app.toast(&why),
                Ok(Ok(())) => match attach(&tab, &key, &rel) {
                    Ok(()) => {
                        let weak = Rc::downgrade(app);
                        app.toast_with(&format!("Downloaded {name}"), "Open", move || {
                            if let Some(app) = weak.upgrade() {
                                app.open_path(&dest);
                            }
                        });
                    }
                    Err(why) => app.cannot(&format!("attach downloaded {dest} (file kept)"), why),
                },
            }
        });
        Ok(())
    }

    pub(super) fn attach_reference(self: &Rc<Self>, tab: &Rc<Tab>, bib: Library, index: usize) {
        let form = dialogs::form();
        let path = field(&form, "PDF Path Relative to Bibliography", "");
        let local = Rc::new(RefCell::new(None::<std::path::PathBuf>));
        let choose = gtk::Button::with_label("Choose PDF…");
        form.append(&choose);
        let selected = gtk::Label::builder().wrap(true).xalign(0.0).build();
        form.append(&selected);
        let parent = self.window.clone();
        choose.connect_clicked(glib::clone!(
            #[weak]
            path,
            #[strong]
            local,
            #[weak]
            selected,
            move |_| {
                let parent = parent.clone();
                let path = path.clone();
                let local = local.clone();
                let selected = selected.clone();
                glib::spawn_future_local(async move {
                    if let Some(file) = choose_pdf(&parent, "Attach PDF").await {
                        let Some(name) = file.file_name() else {
                            return;
                        };
                        path.set_text(&format!("papers/{}", name.to_string_lossy()));
                        selected.set_text(&format!("Copy {} into the vault", file.display()));
                        *local.borrow_mut() = Some(file);
                    }
                });
            }
        ));
        let key = bib.entries[index].key.clone();
        let tab = tab.clone();
        let app = self.clone();
        form_dialog(self, "Attach PDF", "Attach", &form, move || {
            let paper = Paper {
                relative: path.text().to_string(),
                local: local.borrow().clone(),
            };
            app.attach_pdf(&tab, key.clone(), paper)
        });
    }

    /// Attach `paper` to the reference `key`, copied into the vault first where it is not there.
    fn attach_pdf(self: &Rc<Self>, tab: &Rc<Tab>, key: String, paper: Paper) -> Result<(), String> {
        let Paper { relative, local } = paper;
        let dest = bib::attachment_path(&tab.rel(), &relative).map_err(|e| e.to_string())?;
        let vault = self
            .vault()
            .cloned()
            .ok_or("Open a vault to attach a PDF")?;
        let (app, tab) = (self.clone(), tab.clone());
        glib::spawn_future_local(async move {
            let result = work::attempt("attach PDF", move || {
                if let Some(local) = local {
                    is_pdf(&local)?;
                    if let Some(dir) = std::path::Path::new(&dest).parent() {
                        vault
                            .create_dir(&dir.to_string_lossy(), true)
                            .map_err(|e| e.to_string())?;
                    }
                    vault
                        .upload(&local, &dest, false)
                        .map_err(|e| e.to_string())?;
                } else if vault.stat(&dest).map_err(|e| e.to_string())?.is_none() {
                    return Err("That attachment does not exist".into());
                }
                Ok::<_, String>(())
            })
            .await;
            match result {
                Ok(()) => {
                    if let Err(why) = attach(&tab, &key, &relative) {
                        app.cannot("link PDF (file kept)", why);
                    }
                }
                Err(why) => app.toast(&why),
            }
        });
        Ok(())
    }
}

/// The line under the identifier field: what `input` reads as, the page of a PDF it was found on,
/// and who Review Reference asks.
fn hint(input: &str, page: Option<usize>) -> String {
    if input.trim().is_empty() {
        return String::new();
    }
    let Some(id) = Identifier::parse(input) else {
        return "Not a DOI, arXiv number, ISBN or PubMed ID".into();
    };
    let (what, host) = web::asked(&id);
    let found = page.map_or_else(String::new, |page| format!(", found on page {page}"));
    format!("{what}{found}. Review Reference asks {host}.")
}

/// Where a downloaded PDF goes by default, relative to its bibliography.
fn pdf_path(key: &str) -> String {
    let name = key
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "_-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!("papers/{name}.pdf")
}

fn attach(tab: &Rc<Tab>, key: &str, path: &str) -> Result<(), String> {
    let before = tab.text();
    let bib = Library::parse(&before).map_err(|e| e.to_string())?;
    let index = bib
        .entries
        .iter()
        .position(|e| e.key == key)
        .ok_or("The reference was removed or renamed")?;
    let mut files =
        Attachment::parse(&bib.value(&bib.entries[index], "file")).map_err(|e| e.to_string())?;
    if !files.iter().any(|f| f.path == path) {
        files.push(Attachment {
            description: String::new(),
            path: path.into(),
            kind: "PDF".into(),
        });
    }
    let after = bib
        .set_field(index, "file", &Attachment::format(&files))
        .map_err(|e| e.to_string())?;
    apply(tab, &before, &after)
}
