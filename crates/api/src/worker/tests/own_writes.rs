//! The news of a vault's own writes, which its own tabs hear nothing of and others do.

use super::*;

#[test]
fn own_save_updates_the_index_without_a_file_changed_event() {
    let f = Fixture::open(VaultConfig::default());
    f.write("Note.md", "hello");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    let (_, etag) = f.vault.read("Note.md").unwrap();
    let saved = f
        .vault
        .save("Note.md", "quokka census", Some(etag))
        .unwrap();
    assert_eq!(saved, Etag::of(&f.vault.root().join("Note.md")).unwrap());

    assert!(poll_until(
        || !f.vault.search("quokka", 10, false).unwrap().is_empty(),
        BUDGET
    ));
    // Well past the watcher's 300 ms debounce, so the echo of our own save has been and gone.
    assert!(
        wait_for(
            &f.events,
            |e| matches!(e, Event::FileChanged(p) if p == "Note.md"),
            Duration::from_secs(2),
        )
        .is_none(),
        "our own save came back as someone else's edit"
    );
}

/// A file the window wrote itself outside `save`, as a PDF's render thread writes one, told to
/// the vault with the etag it left: the watcher's echo of it is no edit from outside either.
#[test]
fn a_write_told_as_saved_does_not_come_back_as_changed() {
    let f = Fixture::open(VaultConfig::default());
    f.write("paper.pdf", "%PDF-1.4 before");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    let path = f.vault.root().join("paper.pdf");
    let etag = fs::write_bytes(&path, b"%PDF-1.4 after", None).unwrap();
    f.vault.saved("paper.pdf", etag, false).unwrap();
    assert!(
        wait_for(
            &f.events,
            |e| matches!(e, Event::FileChanged(p) if p == "paper.pdf"),
            Duration::from_secs(2),
        )
        .is_none(),
        "our own write came back as someone else's edit"
    );
}

/// Ink saved through one path to a PDF is news for its other paths, which other tabs show, and
/// for none other: the row's save tells its alias, the alias's save tells the row, and neither
/// hears of its own. Depends on real inotify events.
#[test]
fn a_save_through_one_path_is_news_for_the_others() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("paper.pdf"), "%PDF-1.4 before").unwrap();
    std::fs::create_dir(root.path().join("d")).unwrap();
    std::os::unix::fs::symlink("../paper.pdf", root.path().join("d/link.pdf")).unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    // Every path heard changed over a second and a half, well past the watcher's 300 ms
    // debounce, so the echo of the write has come and gone.
    let told = || {
        let deadline = Instant::now() + Duration::from_millis(1500);
        let mut told = BTreeSet::new();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match f.events.recv_timeout(left) {
                Ok(Event::FileChanged(p)) => {
                    told.insert(p);
                }
                Ok(_) => {}
                Err(_) => break,
            }
        }
        told
    };
    for (written, other) in [("paper.pdf", "d/link.pdf"), ("d/link.pdf", "paper.pdf")] {
        let path = f.vault.root().join(written);
        let etag = fs::write_bytes(&path, format!("%PDF-1.4 {written}").as_bytes(), None).unwrap();
        f.vault.saved(written, etag, true).unwrap();
        assert_eq!(
            told(),
            BTreeSet::from([other.to_string()]),
            "{written} saved"
        );
    }
}

/// The vault's own rewrites of a file, a Replace All and a move's link rewrite, are news for its
/// alias, whose tab did not write it, as a save through one path is. Each in a vault of its own,
/// so no news of one is taken for the other's. Depends on real inotify events.
#[test]
fn a_rewrite_of_the_vaults_own_is_news_for_an_alias() {
    /// A rewrite of `note.md`, answering what it rewrote.
    type Rewrite = fn(&crate::Vault) -> Vec<String>;
    let rewrites: [(&str, Rewrite); 2] = [
        ("Replace All", |vault| {
            let options = crate::Options::default();
            let report = vault.replace_all("colour", options, "color", true, false);
            report.unwrap().rewritten
        }),
        ("a move's link rewrite", |vault| {
            let moves = [("target.md".to_string(), "moved.md".to_string())];
            let plan = vault.plan_moves(&moves).unwrap();
            vault.rename(&plan, true).unwrap().rewritten
        }),
    ];
    let unheard: Vec<&str> = (rewrites.into_iter())
        .filter(|(_, rewrite)| {
            let root = tempfile::tempdir().unwrap();
            std::fs::write(root.path().join("note.md"), "colour of [[target]]\n").unwrap();
            std::fs::write(root.path().join("target.md"), "t\n").unwrap();
            std::fs::create_dir(root.path().join("d")).unwrap();
            std::os::unix::fs::symlink("../note.md", root.path().join("d/link.md")).unwrap();
            let f = Fixture::open_dir(root, VaultConfig::default());
            assert_eq!(rewrite(&f.vault), ["note.md"]);
            let alias = |e: &Event| matches!(e, Event::FileChanged(p) if p == "d/link.md");
            wait_for(&f.events, alias, Duration::from_secs(2)).is_none()
        })
        .map(|(what, _)| what)
        .collect();
    assert!(unheard.is_empty(), "the alias heard nothing of {unheard:?}");
}

/// Verify two workers sharing an index still report each other's writes
/// when rows are already current, while own saves stay quiet. Save different
/// notes to avoid late echoes being mistaken for own writes. Requires inotify.
#[test]
fn a_write_through_another_vault_on_the_same_index_reaches_this_one() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("Note.md"), "old\n").unwrap();
    std::fs::write(root.path().join("Other.md"), "old\n").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let db = cache.path().join("index.db");
    let open = || {
        let (vault, events) =
            crate::Vault::open_at(root.path(), &db, VaultConfig::default()).unwrap();
        assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
        (vault, events)
    };
    let (app, events) = open();
    let (mcp, mcp_events) = open();

    let (_, etag) = mcp.read("Note.md").unwrap();
    mcp.save("Note.md", "new\n", Some(etag)).unwrap();
    mcp.create_note("New.md", None).unwrap();
    assert!(
        wait_for(
            &events,
            |e| matches!(e, Event::FileChanged(p) if p == "Note.md"),
            BUDGET
        )
        .is_some(),
        "the edit never reached the other vault"
    );
    assert!(
        wait_for(
            &events,
            |e| matches!(e, Event::DirsChanged(d) if d.iter().any(|d| d.is_empty())),
            BUDGET
        )
        .is_some(),
        "the new note never reached the other vault's tree"
    );
    assert!(
        wait_for(
            &events,
            |e| matches!(e, Event::FilesUsed(rels) if rels == &["New.md"]),
            BUDGET
        )
        .is_some(),
        "the new note did not count as new in the other vault"
    );
    let changed =
        |rel: &'static str| move |e: &Event| matches!(e, Event::FileChanged(p) if p == rel);
    assert!(
        wait_for(&mcp_events, changed("Note.md"), Duration::from_secs(1)).is_none(),
        "a save came back to the vault that made it"
    );

    let (_, etag) = app.read("Other.md").unwrap();
    app.save("Other.md", "newer\n", Some(etag)).unwrap();
    assert!(wait_for(&mcp_events, changed("Other.md"), BUDGET).is_some());
    assert!(
        wait_for(&events, changed("Other.md"), Duration::from_secs(1)).is_none(),
        "a save came back to the vault that made it"
    );
}

/// Verify an own save suppresses a late external echo in the same batch
/// without hiding subsequent external edits. An unwatched `sub` scan
/// holds the worker while test messages queue together.
#[test]
fn an_own_save_stays_quiet_behind_a_late_echo_of_another_change() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let note = root_path.join("Note.md");
    std::fs::write(&note, "old\n").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let db = cache.path().join("index.db");
    let (tx, rx) = channel();
    let (events, event_rx) = channel();
    let worker = spawn(
        root_path.clone(),
        Index::open(&db).unwrap(),
        rx,
        tx.clone(),
        events,
        false,
        Arc::new(AtomicU8::new(RUN)),
        Arc::new(Ignored::new(PathBuf::new())),
        None,
        Files::default(),
    )
    .unwrap();
    assert!(wait_for(&event_rx, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
    std::fs::create_dir(root_path.join("sub")).unwrap();
    for i in 0..600 {
        std::fs::write(root_path.join(format!("sub/n{i}.md")), "body").unwrap();
    }
    // The other process writes the note and takes it into the index first.
    let mut other = Index::open(&db).unwrap();
    let mut theirs = |text: &str| {
        fs::write_note(&note, text, None).unwrap();
        other.update_file(&root_path, "Note.md").unwrap();
    };
    let changed = || {
        let (reply, done) = channel();
        tx.send(Msg::Settled(reply)).unwrap();
        done.recv().unwrap();
        event_rx
            .try_iter()
            .any(|e| matches!(e, Event::FileChanged(p) if p == "Note.md"))
    };
    theirs("theirs\n");
    let etag = fs::write_note(&note, "mine\n", None).unwrap();
    tx.send(Msg::Rescan("sub".to_string())).unwrap();
    tx.send(Msg::Fs(VaultEvent::Changed(note.clone()))).unwrap();
    tx.send(Msg::Saved {
        rel: "Note.md".to_string(),
        etag,
        same_text: false,
    })
    .unwrap();
    assert!(!changed(), "an own save came back behind another's echo");

    theirs("theirs again\n");
    tx.send(Msg::Fs(VaultEvent::Changed(note.clone()))).unwrap();
    assert!(changed(), "another's change after it was lost");
    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}
