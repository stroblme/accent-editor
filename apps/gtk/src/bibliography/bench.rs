//! Exercise the real bibliography surfaces and save path in a scratch vault.
use super::*;
use crate::bench::opened_tab;
use accent_core::bib::Attachment;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

/// Rows the reference list built and bound, and reads of the pane's file.
pub static SETUPS: AtomicUsize = AtomicUsize::new(0);
pub static BINDS: AtomicUsize = AtomicUsize::new(0);
pub static READS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    /// What the next file chooser for a PDF answers, since none opens without a portal.
    pub static CHOSEN: RefCell<Option<std::path::PathBuf>> = const { RefCell::new(None) };
}

pub fn run(app: &Rc<App>) {
    assert!(
        app.root().starts_with("/tmp"),
        "bibliography drill needs a scratch vault"
    );
    let app = app.clone();
    glib::spawn_future_local(async move {
        let reconciled = || app.reconciled.get();
        crate::bench::until("bibliography", "reconciled", 60_000, reconciled).await;
        if let Some(rel) = std::env::var("ACCENT_BENCH_BIBLIOGRAPHY")
            .ok()
            .and_then(|v| v.strip_prefix("time:").map(str::to_string))
        {
            time(&app, &rel).await;
            return app.window.application().unwrap().quit();
        }
        let vault = app.vault().unwrap().clone();
        vault.create_dir("library", true).unwrap();
        vault.create_dir("project", true).unwrap();
        let original = "% Keep my layout and comments.\n@article{smith_quantum_2024,\n  title = {A {Quantum} Paper},\n  author = {Smith, Jane},\n  year = {2024},\n  journal = {Physical Review},\n  doi = {10.1234/paper},\n  file = {:paper.pdf:PDF},\n}\n@book{other,title={Another Work},author={Jones, Sam},year=2020,publisher={Example}}\n@article{lee_readout_2025,title={Fast high-fidelity readout of superconducting qubits},author={Lee, Morgan and Patel, Alex},year=2025,journal={Quantum},file={:paper.pdf:PDF}}\n@article{garcia_control_2023,title={Robust control in open quantum systems},author={García, Elena},year=2023,journal={Physical Review A}}\n";
        vault
            .write_file("library/a-long-bibliography-filename-that-must-fit-the-sidebar-without-widening-it-references.bib", original.as_bytes())
            .unwrap();
        vault
            .write_file(
                "library/paper.pdf",
                b"%PDF-1.4\nfixture used only for attachment copying\n",
            )
            .unwrap();
        vault
            .write_file(
                "project/references.bib",
                b"% Externally maintained bibliography\n",
            )
            .unwrap();
        app.show_pane("files");
        let tab = opened_tab(&app, "bibliography", "library/a-long-bibliography-filename-that-must-fit-the-sidebar-without-widening-it-references.bib", 15_000)
            .await
            .expect("bibliography did not open");
        assert!(
            app.sidebar.get().unwrap().is_showing("files"),
            "opening a bibliography must not switch sidebar panes"
        );
        glib::timeout_future(Duration::from_millis(100)).await;
        assert!(
            tab.view.is_drawable(),
            "bibliographies always open as source"
        );
        let panel = app.bibliography.get().unwrap();
        let bib = Library::parse(&tab.text()).unwrap();
        assert!(
            operations::transfer(
                &app,
                &tab,
                &bib,
                &[0],
                "project/../library/a-long-bibliography-filename-that-must-fit-the-sidebar-without-widening-it-references.bib",
                true,
                false
            )
            .await
            .is_err()
        );
        assert_eq!(tab.text(), original);
        let after = bib.set_field(0, "year", "2025").unwrap();
        let rows = || {
            (0..4)
                .map(|i| panel.entries.model.item(i))
                .collect::<Vec<_>>()
        };
        let kept = rows();
        edit::apply(&tab, original, &after).unwrap();
        glib::timeout_future(Duration::from_millis(250)).await;
        {
            let shown = panel.entries.library.borrow();
            let shown = shown.as_ref().unwrap();
            assert_eq!(shown.value(&shown.entries[0], "year"), "2025");
        }
        let now = rows();
        assert!(
            now[0] != kept[0] && now[1..] == kept[1..],
            "an edited reference replaces its own row alone"
        );
        panel.entries.view.grab_focus();
        panel
            .entries
            .view
            .activate_action("win.bib-undo", None)
            .unwrap();
        assert_eq!(tab.text(), original);
        // A refresh that finds the file as it was keeps the rows, whose widgets cost a large
        // bibliography a second of the main loop to build again.
        glib::timeout_future(Duration::from_millis(250)).await;
        let first = panel.entries.model.item(0);
        panel.refresh();
        assert_eq!(
            panel.entries.model.item(0),
            first,
            "an unchanged bibliography keeps its rows"
        );

        operations::transfer(
            &app,
            &tab,
            &bib,
            &[0],
            "project/references.bib",
            false,
            false,
        )
        .await
        .unwrap();
        let project = vault.read("project/references.bib").unwrap().0;
        assert!(project.starts_with("% Externally maintained bibliography"));
        assert!(project.contains("../library/paper.pdf"));
        assert!(!project.contains("@book{other"));
        assert_eq!(tab.text(), original);
        operations::transfer(&app, &tab, &bib, &[0], "project/copied.bib", false, true)
            .await
            .unwrap();
        assert!(
            vault
                .read("project/copied.bib")
                .unwrap()
                .0
                .contains(":papers/paper.pdf:PDF")
        );
        assert_eq!(
            vault.read("project/papers/paper.pdf").unwrap().0,
            vault.read("library/paper.pdf").unwrap().0
        );
        operations::transfer(
            &app,
            &tab,
            &bib,
            &[1],
            "project/references.bib",
            true,
            false,
        )
        .await
        .unwrap();
        assert!(!tab.text().contains("@book{other"));
        assert!(
            vault
                .read("project/references.bib")
                .unwrap()
                .0
                .contains("@book{other")
        );
        let before = tab.text();
        tab.buffer.insert_at_cursor("% external edit\n");
        assert!(edit::apply(&tab, &before, &before).is_err());
        tab.buffer.undo();
        app.show_pane("bibliography");
        panel.refresh();
        panel.entries.selection.select_item(0, true);
        panel.entries.view.emit_by_name::<()>("activate", &[&0u32]);
        let at = tab.buffer.iter_at_mark(&tab.buffer.get_insert());
        assert_eq!(at.line(), 1, "activating a reference reveals its source");
        assert!(tab.view.is_drawable());
        glib::timeout_future(Duration::from_millis(400)).await;
        // A filtered row must delete its own entry, not the source caret's reference.
        panel.entries.search.set_text("lee_readout");
        panel.entries.filter();
        glib::timeout_future(Duration::from_millis(250)).await;
        let remove = descendant::<gtk::Button>(&panel.entries.view.clone().upcast(), |b| {
            b.tooltip_text().as_deref() == Some("Remove Reference")
        })
        .expect("a delete button on the reference row");
        let actions = remove
            .ancestor(gtk::Revealer::static_type())
            .and_downcast::<gtk::Revealer>()
            .unwrap();
        let row = actions.parent().unwrap().parent().unwrap();
        row.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        assert!(actions.reveals_child(), "hover reveals the delete action");
        row.unset_state_flags(gtk::StateFlags::PRELIGHT);
        assert!(
            !actions.reveals_child(),
            "leaving the row hides the delete action"
        );
        // The row's copy button and menu act on its own reference; the header's menu on the file.
        let copy = descendant::<gtk::Button>(&row, |b| {
            b.tooltip_text().as_deref() == Some("Copy Citation Key")
        })
        .expect("a copy button on the reference row");
        copy.emit_clicked();
        let copied = app.window.clipboard().read_text_future().await.unwrap();
        assert_eq!(copied.as_deref(), Some("lee_readout_2025"));
        let has = |button: &gtk::MenuButton, action: &str| {
            let menu = button.menu_model().unwrap();
            (0..menu.n_items()).any(|i| {
                let section = menu.item_link(i, "section").unwrap();
                (0..section.n_items()).any(|j| {
                    section
                        .item_attribute_value(j, "action", None)
                        .and_then(|v| v.get::<String>())
                        .as_deref()
                        == Some(action)
                })
            })
        };
        // A menu is built as it opens: a large bibliography's rows each built one up front.
        let more = descendant::<gtk::MenuButton>(&row, |_| true).unwrap();
        assert!(more.menu_model().is_none(), "a row's menu waits to open");
        row.set_state_flags(gtk::StateFlags::PRELIGHT, false);
        more.popup();
        assert!(has(&more, "row.edit") && has(&more, "row.download"));
        more.popdown();
        row.unset_state_flags(gtk::StateFlags::PRELIGHT);
        let header = descendant::<gtk::MenuButton>(&panel.root.clone().upcast(), |b| {
            b.tooltip_text().as_deref() == Some("Bibliography Actions")
        })
        .unwrap();
        header.popup();
        assert!(has(&header, "win.bib-check") && !has(&header, "win.bib-edit"));
        header.popdown();
        remove.activate_action("row.edit", None).unwrap();
        glib::timeout_future(Duration::from_millis(100)).await;
        let dialog = app.window.visible_dialog().expect("edit reference");
        assert!(
            descendant::<gtk::Label>(&dialog.clone().upcast(), |l| l
                .text()
                .ends_with("· lee_readout_2025"))
            .is_some(),
            "the row menu edits its own reference"
        );
        dialog.close();
        remove.emit_clicked();
        glib::timeout_future(Duration::from_millis(100)).await;
        let dialog = app.window.visible_dialog().expect("removal review");
        let apply = descendant::<gtk::Button>(&dialog.clone().upcast(), |b| {
            b.label().as_deref() == Some("Apply Changes")
        })
        .unwrap();
        apply.emit_clicked();
        assert!(!tab.text().contains("@article{lee_readout_2025"));
        assert!(tab.text().contains("@article{smith_quantum_2024"));
        assert!(tab.text().contains("@article{garcia_control_2023"));
        assert!(vault.stat("library/paper.pdf").unwrap().is_some());
        tab.buffer.undo();
        panel.entries.search.set_text("");
        panel.refresh();
        glib::timeout_future(Duration::from_millis(350)).await;
        // Long paths must not become the sidebar's minimum width.
        assert!(panel.chooser.measure(gtk::Orientation::Horizontal, -1).0 < 280);
        // The file chooser's search filters its list by path.
        panel.chooser.emit_by_name::<()>("activate", &[]);
        glib::timeout_future(Duration::from_millis(200)).await;
        let chooser = panel.chooser.clone().upcast::<gtk::Widget>();
        let files = descendant::<gtk::ListView>(&chooser, |_| true).unwrap();
        let all = files.model().unwrap().n_items();
        assert!(all >= 3, "three bibliographies listed, got {all}");
        let find = descendant::<gtk::SearchEntry>(&chooser, |_| true).unwrap();
        find.set_text("copied");
        glib::timeout_future(Duration::from_millis(400)).await;
        let found = files.model().unwrap().n_items();
        find.set_text("");
        descendant::<gtk::Popover>(&chooser, |_| true)
            .unwrap()
            .popdown();
        assert_eq!(found, 1, "searching the chooser narrows its list");
        let remove = descendant::<gtk::Button>(&panel.entries.view.clone().upcast(), |b| {
            b.tooltip_text().as_deref() == Some("Remove Reference")
        })
        .unwrap();
        remove
            .ancestor(gtk::Revealer::static_type())
            .and_then(|r| r.parent())
            .and_then(|r| r.parent())
            .unwrap()
            .set_state_flags(gtk::StateFlags::PRELIGHT, false);
        app.toasts.dismiss_all();
        for (name, scheme) in [("light", "default"), ("dark", "prefer-dark")] {
            gio::Settings::new("org.gnome.desktop.interface")
                .set_string("color-scheme", scheme)
                .unwrap();
            glib::timeout_future(Duration::from_millis(300)).await;
            assert_eq!(adw::StyleManager::default().is_dark(), name == "dark");
            shot(
                &app.window.clone().upcast(),
                &format!("/tmp/accent-bibliography-{name}.png"),
            );
        }
        edit::edit(&app, &tab, 0);
        glib::timeout_future(Duration::from_millis(300)).await;
        shot(
            &app.window.clone().upcast(),
            "/tmp/accent-bibliography-edit.png",
        );
        if let Some(dialog) = app.window.visible_dialog() {
            dialog.close();
        }
        app.window.set_default_size(900, 700);
        app.restore_sidebar(true, 240);
        glib::timeout_future(Duration::from_millis(400)).await;
        shot(
            &app.window.clone().upcast(),
            "/tmp/accent-bibliography-narrow.png",
        );
        // Add Reference reviews on its second page, then downloads the new reference's PDF by
        // itself, the switch on by default, and a toast offers to open it.
        assert!(app.config.borrow().bibliography_download_pdf);
        let url = serve("%PDF-1.4\n% downloaded on add\n", false);
        app.add_reference(&tab.rel(), "", "", None);
        glib::timeout_future(Duration::from_millis(200)).await;
        let dialog = app.window.visible_dialog().expect("add reference");
        let pages = dialog
            .child()
            .and_downcast::<adw::NavigationView>()
            .unwrap();
        let page = || pages.visible_page().unwrap().upcast::<gtk::Widget>();
        let confirm = |page: &gtk::Widget| {
            descendant::<gtk::Button>(page, |b| b.has_css_class("suggested-action"))
                .unwrap()
                .emit_clicked()
        };
        let entry = |label: &str| {
            descendant::<gtk::Label>(&page(), |l| l.label() == label)
                .and_then(|l| l.mnemonic_widget())
                .and_downcast::<gtk::Entry>()
                .unwrap()
        };
        // The field says what it holds and who will be asked, and what it cannot read is refused.
        let said = |text: &str| descendant::<gtk::Label>(&page(), |l| l.label() == text).is_some();
        let input = entry("DOI, arXiv number, ISBN or PubMed ID");
        for (typed, hint) in [
            (
                "https://arxiv.org/abs/1706.03762v7",
                "arXiv number, version 7. Review Reference asks doi.org.",
            ),
            ("10.1234/paper", "DOI. Review Reference asks doi.org."),
            (
                "PMID 8668867",
                "PubMed ID. Review Reference asks pmc.ncbi.nlm.nih.gov, then doi.org for its DOI.",
            ),
            (
                "978-0-262-03384-8",
                "ISBN. Review Reference asks openlibrary.org.",
            ),
            ("a paper", "Not a DOI, arXiv number, ISBN or PubMed ID"),
        ] {
            input.set_text(typed);
            assert!(said(hint), "{typed}");
            if hint.starts_with("ISBN") {
                glib::timeout_future(Duration::from_millis(300)).await;
                shot(dialog.upcast_ref(), "/tmp/accent-bibliography-add.png");
            }
        }
        confirm(&page());
        assert_eq!(
            page().property::<String>("title"),
            "Add Reference",
            "no identifier, no review"
        );
        // A reference is known by its DOI, and one without by its title, author and year.
        input.set_text("");
        let raw = descendant::<gtk::TextView>(&page(), |_| true)
            .unwrap()
            .buffer();
        for (known, again) in [
            ("smith_quantum_2024", "@article{a,doi={10.1234/PAPER}}"),
            (
                "garcia_control_2023",
                "@article{a,title={Robust {C}ontrol in Open Quantum Systems},author={García, Elena},year=2023}",
            ),
        ] {
            raw.set_text(again);
            confirm(&page());
            let refused = format!(
                "{known} is already in this bibliography. Use Refresh Metadata, Download PDF or Attach PDF."
            );
            until(&refused, || said(&refused)).await;
            assert_eq!(page().property::<String>("title"), "Add Reference");
        }
        raw.set_text("@article{auto,title={Automatic Download},author={Doe, Ada},year=2026}");
        entry("PDF URL (optional)").set_text(&url);
        confirm(&page());
        until("review page", || {
            page().property::<String>("title") == "Review Reference"
        })
        .await;
        confirm(&page());
        let attached = crate::bench::until("bibliography", "attachment", 5000, || {
            let bib = Library::parse(&tab.text()).unwrap();
            bib.entries
                .iter()
                .find(|e| bib.value(e, "title") == "Automatic Download")
                .and_then(|e| Attachment::parse(&bib.value(e, "file")).ok())
                .and_then(|files| files.into_iter().next())
        })
        .await;
        let pdf = bib::attachment_path(&tab.rel(), &attached.expect("PDF attached").path).unwrap();
        assert!(vault.read(&pdf).unwrap().0.starts_with("%PDF-"));
        until("dialog closed", || app.window.visible_dialog().is_none()).await;
        let toasted = |said: &str| app.toasts.shown().iter().any(|t| t == said);
        let name = accent_core::path::basename(&pdf);
        until("downloaded", || toasted(&format!("Downloaded {name}"))).await;
        assert!(app.doc_for(&pdf).is_none(), "nothing opens unasked");
        add_from_pdf(&app, &tab).await;
        // Download PDF… counts its bytes on the status bar, whose Stop ends it with nothing kept.
        let bib = Library::parse(&tab.text()).unwrap();
        let bare = (bib.entries.iter())
            .position(|e| bib.value(e, "file").is_empty())
            .unwrap();
        let key = bib.entries[bare].key.clone();
        app.download_reference(&tab, bib, bare);
        glib::timeout_future(Duration::from_millis(200)).await;
        let dialog = app
            .window
            .visible_dialog()
            .expect("download PDF")
            .upcast::<gtk::Widget>();
        let url = serve("%PDF-1.4\n", true);
        descendant::<gtk::Entry>(&dialog, |_| true)
            .unwrap()
            .set_text(&url);
        descendant::<gtk::Button>(&dialog, |b| b.label().as_deref() == Some("Download"))
            .unwrap()
            .emit_clicked();
        let line = format!("Downloading {key}.pdf… 0.0/1.0 MB");
        until("progress", || app.statusbar.progress_text() == line).await;
        assert!(app.statusbar.transfer_stop().is_visible());
        app.statusbar.transfer_stop().emit_clicked();
        until("download stopped", || {
            toasted("Download stopped (reference kept)")
        })
        .await;
        let bib = Library::parse(&tab.text()).unwrap();
        assert!(bib.value(&bib.entries[bare], "file").is_empty());
        // The pane reads its file again for a change made elsewhere to it, and for no other file.
        panel.select("project/references.bib");
        vault.write_file("note.md", b"# Note\n").unwrap();
        let note = opened_tab(&app, "bibliography", "note.md", 15_000)
            .await
            .expect("bibliography did not open");
        glib::timeout_future(Duration::from_millis(500)).await;
        let reads = READS.load(Relaxed);
        std::fs::write(app.root().join("note.md"), "# Note\n\nEdited elsewhere.\n").unwrap();
        until("note reread", || note.text().contains("Edited elsewhere")).await;
        glib::timeout_future(Duration::from_millis(300)).await;
        assert_eq!(
            READS.load(Relaxed),
            reads,
            "another file's change reads nothing"
        );
        let path = app.root().join("project/references.bib");
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("@misc{elsewhere,title={Edited Elsewhere}}\n");
        std::fs::write(&path, text).unwrap();
        until("library reread", || {
            (panel.entries.library.borrow().as_ref())
                .is_some_and(|b| b.source.contains("Edited Elsewhere"))
        })
        .await;
        // A `.bib` made outside accent joins the chooser, though the vault tells of it only as
        // its folder having changed; deleted, or its folder moved out of the vault, it goes.
        let listed = |rel: &str| panel.paths().iter().any(|p| p == rel);
        let made = app.root().join("project/made.bib");
        std::fs::write(&made, "@misc{made,title={Made Elsewhere}}\n").unwrap();
        until("made listed", || listed("project/made.bib")).await;
        std::fs::remove_file(&made).unwrap();
        until("made gone", || !listed("project/made.bib")).await;
        std::fs::create_dir(app.root().join("refs")).unwrap();
        std::fs::write(app.root().join("refs/one.bib"), "@misc{one,title={One}}\n").unwrap();
        until("one listed", || listed("refs/one.bib")).await;
        std::fs::rename(app.root().join("refs"), app.root().with_file_name("refs")).unwrap();
        until("one gone", || !listed("refs/one.bib")).await;
        println!(
            "bench bibliography row_delete=true source_only=true source_preserved=true undo=true sidebar_unchanged=true copy=true move=true stale_review_refused=true chooser_search=true row_actions=true download_on_add=true from_pdf=true own_events=true outside_files=true duplicates_refused=true"
        );
        app.window.application().unwrap().quit();
    });
}

/// Add to Bibliography… on a PDF's row: the identifier on its first page stands in the field and
/// the file waits to be attached. One that names none is reviewed from what it says of itself,
/// and its file is linked where it is.
async fn add_from_pdf(app: &Rc<App>, tab: &Rc<Tab>) {
    let vault = app.vault().unwrap().clone();
    vault.create_dir("library/papers", true).unwrap();
    let add = async |name: &str, pdf: String| {
        let rel = format!("library/papers/{name}");
        vault.write_file(&rel, pdf.as_bytes()).unwrap();
        let target = rel.to_variant();
        let window = app.window.upcast_ref::<gtk::Widget>();
        window
            .activate_action("fileops.bib-add-pdf", Some(&target))
            .unwrap();
        let row = format!("papers/{name} will be attached");
        until("PDF read", || shown(app, &row)).await;
    };
    let id = || {
        let page = add_page(app).unwrap();
        descendant::<gtk::Entry>(&page, |_| true).unwrap()
    };
    let press = |what: &dyn Fn(&gtk::Button) -> bool| {
        let page = add_page(app).unwrap();
        descendant::<gtk::Button>(&page, what)
            .unwrap()
            .emit_clicked()
    };
    add(
        "attention.pdf",
        paper("arXiv:1706.03762v7 [cs.CL] 2 Aug 2023", "", ""),
    )
    .await;
    assert_eq!(id().text(), "1706.03762v7");
    let asks = "Review Reference asks doi.org.";
    assert!(shown(
        app,
        &format!("arXiv number, version 7, found on page 1. {asks}")
    ));
    assert!(!shown(app, "PDF URL (optional)"));
    let dialog = app.window.visible_dialog().unwrap();
    shot(dialog.upcast_ref(), "/tmp/accent-bibliography-add-pdf.png");
    id().set_text("1706.03762");
    assert!(shown(app, &format!("arXiv number. {asks}")));
    press(&|b| b.tooltip_text().as_deref() == Some("Do Not Attach"));
    assert!(shown(app, "PDF URL (optional)"));
    assert!(!shown(app, "papers/attention.pdf will be attached"));
    dialog.close();
    until("dialog closed", || app.window.visible_dialog().is_none()).await;

    add(
        "scan.pdf",
        paper("Nothing", "A Scanned Paper", "Ada Doe, Sam Jones"),
    )
    .await;
    assert_eq!(id().text(), "");
    assert!(shown(app, "No DOI, arXiv number or ISBN found in scan.pdf"));
    let suggested = |b: &gtk::Button| b.has_css_class("suggested-action");
    press(&suggested);
    until("review page", || shown(app, "Citation Key")).await;
    press(&suggested);
    let linked = |author: &str, file: &str| {
        let bib = Library::parse(&tab.text()).unwrap();
        (bib.entries.iter())
            .any(|e| bib.value(e, "author") == author && bib.value(e, "file") == file)
    };
    until("PDF linked", || {
        linked("Ada Doe and Sam Jones", ":papers/scan.pdf:PDF")
    })
    .await;
    until("dialog closed", || app.window.visible_dialog().is_none()).await;

    // From PDF… takes a file from outside the vault, which is copied in once it is added.
    let outside = std::env::temp_dir().join("outside.pdf");
    let from_pdf = |pdf: &str| {
        std::fs::write(&outside, pdf).unwrap();
        CHOSEN.set(Some(outside.clone()));
        let page = add_page(app).unwrap();
        let label = descendant::<gtk::Label>(&page, |l| l.label() == "From PDF…").unwrap();
        let button = label.ancestor(gtk::Button::static_type()).unwrap();
        button.downcast::<gtk::Button>().unwrap().emit_clicked();
    };
    app.add_reference(&tab.rel(), "", "", None);
    until("add page", || shown(app, "PDF URL (optional)")).await;
    from_pdf("<html>Login required</html>");
    let refused = "Cannot read outside.pdf: The selected file is not a PDF";
    until("web page refused", || shown(app, refused)).await;
    from_pdf(&paper("Nothing", "From Outside", "Kim Lee"));
    let row = "papers/outside.pdf will be attached";
    until("outside PDF read", || shown(app, row)).await;
    press(&suggested);
    until("review page", || shown(app, "Citation Key")).await;
    assert!(!vault.exists("library/papers/outside.pdf"));
    press(&suggested);
    until("PDF copied", || {
        linked("Kim Lee", ":papers/outside.pdf:PDF")
    })
    .await;
    assert!(vault.exists("library/papers/outside.pdf"));
    until("dialog closed", || app.window.visible_dialog().is_none()).await;
}

/// The page Add Reference shows.
fn add_page(app: &App) -> Option<gtk::Widget> {
    let pages = app.window.visible_dialog()?.child()?;
    Some(
        pages
            .downcast::<adw::NavigationView>()
            .ok()?
            .visible_page()?
            .upcast(),
    )
}

/// Whether Add Reference shows a label that reads `text`.
fn shown(app: &App, text: &str) -> bool {
    let label = |page| descendant::<gtk::Label>(&page, |l| l.is_mapped() && l.label() == text);
    add_page(app).and_then(label).is_some()
}

/// A PDF of one page that reads `text` and says who wrote what.
fn paper(text: &str, title: &str, author: &str) -> String {
    let line = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    let mut out = String::from("%PDF-1.4\n");
    for (n, object) in [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]\
         /Resources<</Font<</F1 4 0 R>>>>/Contents 5 0 R>>",
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        &format!("<</Length {}>>stream\n{line}\nendstream", line.len()),
        &format!("<</Title({title})/Author({author})>>"),
    ]
    .iter()
    .enumerate()
    {
        out.push_str(&format!("{} 0 obj\n{object}\nendobj\n", n + 1));
    }
    out.push_str("trailer\n<</Size 7/Root 1 0 R/Info 6 0 R>>\n%%EOF\n");
    out
}

/// A one-request PDF server on localhost: `body` under a 200, or under a header promising a
/// megabyte when `stall`, the rest never coming until the client hangs up.
fn serve(body: &'static str, stall: bool) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/paper.pdf", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let mut request = Vec::new();
        let mut byte = [0];
        while !request.ends_with(b"\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
            request.push(byte[0]);
        }
        let length = if stall { 1 << 20 } else { body.len() };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        );
        let _ = stream.flush();
        // Read until the client hangs up, as a stopped download does.
        while stall && stream.read(&mut byte).is_ok_and(|n| n > 0) {}
    });
    url
}

/// Wait up to five seconds for `done` ([`crate::bench::until`]), and fail loudly past them.
async fn until(what: &str, done: impl Fn() -> bool) {
    (crate::bench::until("bibliography", what, 5000, done).await).expect("timed out");
}

/// `time:<rel>`: what a real change of the bibliography `rel` costs the main loop with the pane
/// hidden, shown and hidden again: one reference edited, a search typed and cleared.
async fn time(app: &Rc<App>, rel: &str) {
    let panel = app.bibliography.get().unwrap();
    // The drill runs the search itself, rather than the entry a delay later.
    panel.entries.search.set_search_delay(u32::MAX);
    app.show_pane("files");
    let tab = opened_tab(app, "bibliography", rel, 15_000)
        .await
        .expect("bibliography did not open");
    glib::timeout_future(Duration::from_millis(500)).await;
    for (round, pane) in ["files", "bibliography", "files"].into_iter().enumerate() {
        app.show_pane(pane);
        glib::timeout_future(Duration::from_millis(500)).await;
        let before = tab.text();
        let year = (1990 + round).to_string();
        let after = Library::parse(&before)
            .unwrap()
            .set_field(1, "year", &year)
            .unwrap();
        edit::apply(&tab, &before, &after).unwrap();
        panel.changed.cancel();
        measure(&format!("edit pane={pane}"), || panel.refresh()).await;
        panel.entries.search.set_text("key1");
        measure(&format!("search pane={pane}"), || panel.entries.filter()).await;
        measure(&format!("clear pane={pane}"), || {
            panel.entries.search.set_text("")
        })
        .await;
    }
}

/// Print the rows `change` built and bound, its own time and the time until the main loop is
/// idle again, which includes dropping the rows it replaced.
async fn measure(what: &str, change: impl FnOnce()) {
    let (setups, binds) = (SETUPS.load(Relaxed), BINDS.load(Relaxed));
    let start = Instant::now();
    change();
    let ran = start.elapsed();
    let idle = Rc::new(Cell::new(None));
    let done = idle.clone();
    glib::idle_add_local_once(move || done.set(Some(start.elapsed())));
    until("idle", || idle.get().is_some()).await;
    println!(
        "bench bibliography time {what} setups={} binds={} ran_ms={} idle_ms={}",
        SETUPS.load(Relaxed) - setups,
        BINDS.load(Relaxed) - binds,
        ran.as_millis(),
        idle.get().unwrap().as_millis()
    );
    glib::timeout_future(Duration::from_millis(300)).await;
}
fn shot(widget: &gtk::Widget, path: &str) {
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(
        &snapshot,
        f64::from(widget.width()),
        f64::from(widget.height()),
    );
    if let Some(node) = snapshot.to_node()
        && let Some(renderer) = widget.native().and_then(|n| n.renderer())
    {
        let texture = renderer.render_texture(&node, None);
        texture.save_to_png(path).unwrap();
    }
}

fn descendant<T: IsA<gtk::Widget> + glib::object::IsClass>(
    widget: &gtk::Widget,
    matches: impl Fn(&T) -> bool + Copy,
) -> Option<T> {
    if let Ok(found) = widget.clone().downcast::<T>()
        && matches(&found)
    {
        return Some(found);
    }
    let mut child = widget.first_child();
    while let Some(next) = child {
        if let Some(found) = descendant(&next, matches) {
            return Some(found);
        }
        child = next.next_sibling();
    }
    None
}
