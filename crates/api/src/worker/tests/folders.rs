//! Folders made, removed, linked and watched.

use super::*;

/// Go to File's ignored notes are walked for in the folders the walk found, and a folder git
/// ignores made since joins them. Depends on real inotify events.
#[test]
fn an_ignored_folder_made_since_the_walk_is_listed() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".gitignore"), "build/\nout/\n").unwrap();
    std::fs::create_dir(root.path().join("build")).unwrap();
    std::fs::write(root.path().join("build/a.md"), "a\n").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    assert_eq!(f.vault.ignored_notes(true).unwrap(), ["build/a.md"]);

    f.write("out/b.md", "b\n");
    assert!(poll_until(
        || f.vault.ignored_notes(true).unwrap() == ["build/a.md", "out/b.md"],
        BUDGET
    ));
}

/// Verify watches include subdirectories already present at vault open,
/// so external note edits reach the UI.
#[test]
fn an_edit_in_a_pre_existing_subdirectory_reaches_the_ui() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("Projects")).unwrap();
    std::fs::write(root.path().join("Projects/Plan.md"), "one").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    f.write("Projects/Plan.md", "two");

    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "Projects/Plan.md"))
            .is_some(),
        "an edit inside an indexed subdirectory must reach the UI"
    );
}

/// Verify recreating a folder renews its inode watch, even at the same path.
#[test]
fn a_folder_removed_and_made_again_is_watched_again() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    std::fs::write(root.path().join("sub/a.md"), "a").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    let sub = f.vault.root().join("sub");

    // Each step waits for the batch before it to end, so the three land in three batches.
    std::fs::remove_dir_all(&sub).unwrap();
    assert!(
        f.wait(|e| matches!(e, Event::FileRemoved(p) if p == "sub"))
            .is_some()
    );
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());
    std::fs::create_dir(&sub).unwrap();
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());
    f.write("sub/b.md", "b");

    assert!(
        f.wait(|e| matches!(e, Event::DirsChanged(d) if d.iter().any(|d| d == "sub")))
            .is_some(),
        "a file written into the folder made again was not seen"
    );
}

/// Verify remove/recreate in one debounce batch drops old indexed contents
/// and watches the new folder despite no child events.
#[test]
fn a_folder_removed_and_made_again_in_one_batch_drops_what_it_held() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    std::fs::write(root.path().join("sub/a.md"), "a").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    let sub = f.vault.root().join("sub");

    std::fs::remove_dir_all(&sub).unwrap();
    std::fs::create_dir(&sub).unwrap();

    assert!(
        f.wait(|e| matches!(e, Event::FileRemoved(p) if p == "sub"))
            .is_some(),
        "the old folder's removal never reached the tabs"
    );
    let paths = f.vault.file_paths(true).unwrap();
    assert!(
        !paths.contains(&"sub/a.md".to_string()),
        "the old folder's note is still indexed: {paths:?}"
    );
    // The end of the batch, by when the new folder is watched. Under load the debouncer can
    // hand the removal and the making to two batches, and a write landing between them is
    // walked in rather than reported, so the index is what is asked, not the event.
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());
    f.write("sub/b.md", "b");
    let seen = || {
        f.vault
            .file_paths(true)
            .unwrap()
            .contains(&"sub/b.md".to_string())
    };
    assert!(
        poll_until(seen, BUDGET),
        "a file written into the folder made again was not seen"
    );
}

/// And made again with files in it already, which are walked in.
#[test]
fn a_folder_made_again_in_one_batch_brings_back_what_it_holds() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    std::fs::write(root.path().join("sub/a.md"), "a").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    let sub = f.vault.root().join("sub");

    std::fs::remove_dir_all(&sub).unwrap();
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("a.md"), "again").unwrap();
    std::fs::write(sub.join("c.md"), "c").unwrap();

    let back = || {
        let paths = f.vault.file_paths(true).unwrap();
        paths.contains(&"sub/a.md".to_string()) && paths.contains(&"sub/c.md".to_string())
    };
    assert!(
        poll_until(back, BUDGET),
        "what the new folder holds is not indexed"
    );
}

/// A tab asks for the folder of whatever file it opens to be watched, not knowing whether the
/// walk holds it: asked for the vault root, the worker must go on indexing the notes there.
#[test]
fn a_walked_folder_asked_to_be_watched_as_unindexed_stays_the_index_s() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("a.md"), "one").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    f.vault.watch_unindexed(&[String::new()]).unwrap();
    f.write("a.md", "two");

    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "a.md"))
            .is_some(),
        "an edit of a note at the root was taken for news of an unindexed folder"
    );
}

/// The tree lists what the index leaves out, so a gitignored folder made empty beside the
/// notes changes its parent's listing although nothing reaches the index.
#[test]
fn an_empty_ignored_folder_made_in_an_indexed_one_reports_its_parent() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".gitignore"), "out/\n").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    std::fs::create_dir(f.vault.root().join("out")).unwrap();

    assert!(
        f.wait(|e| matches!(e, Event::DirsChanged(d) if d.iter().any(|d| d.is_empty())))
            .is_some(),
        "the root's listing was not reported changed"
    );
    assert!(
        !f.vault
            .file_paths(true)
            .unwrap()
            .contains(&"out".to_string())
    );
}

/// Verify linked folders are watched through vault paths; inotify follows
/// the symlink when installing directory watches.
#[test]
fn an_edit_inside_a_symlinked_directory_reaches_the_ui() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("Ext.md"), "one").unwrap();
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join("linked")).unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    std::fs::write(outside.path().join("Ext.md"), "two").unwrap();

    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "linked/Ext.md"))
            .is_some(),
        "an edit in a linked-in folder must reach the UI"
    );
}

/// Verify unindexed-folder watches refresh direct-child listings without
/// indexing or recursive scans, and renew after folder recreation.
#[test]
fn a_watched_unindexed_folder_is_relisted_and_never_indexed() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    std::fs::write(root_path.join(".gitignore"), "build/\n").unwrap();
    std::fs::create_dir_all(root_path.join("build/sub")).unwrap();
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
        true,
        Arc::new(AtomicU8::new(RUN)),
        Arc::new(Ignored::new(PathBuf::new())),
        None,
        Files::default(),
    )
    .unwrap();
    assert!(wait_for(&event_rx, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
    let dirs = vec!["build".to_string(), "build/sub".to_string()];
    tx.send(Msg::WatchUnindexed(dirs, true)).unwrap();
    let (reply, armed) = channel();
    tx.send(Msg::Settled(reply)).unwrap();
    armed.recv().unwrap();
    let relisted = |dir: &str| {
        wait_for(
            &event_rx,
            |e| matches!(e, Event::UnindexedChanged(d) if d.iter().any(|d| d == dir)),
            BUDGET,
        )
        .is_some()
    };

    std::fs::write(root_path.join("build/new.md"), "new\n").unwrap();
    assert!(
        relisted("build"),
        "a file made in the folder was not reported"
    );
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("x.md"), "x\n").unwrap();
    std::fs::rename(outside.path(), root_path.join("build/moved")).unwrap();
    let next = wait_for(
        &event_rx,
        |e| matches!(e, Event::UnindexedChanged(_) | Event::Reconciled(_)),
        BUDGET,
    );
    assert!(
        matches!(next, Some(Event::UnindexedChanged(_))),
        "a directory moved into the folder walked the vault: {next:?}"
    );
    let paths = Index::open(&db).unwrap().file_paths(true).unwrap();
    assert!(
        !paths.iter().any(|p| p.starts_with("build")),
        "the folder reached the index: {paths:?}"
    );

    std::fs::remove_dir(root_path.join("build/sub")).unwrap();
    std::fs::create_dir(root_path.join("build/sub")).unwrap();
    assert!(
        relisted("build/sub"),
        "the folder made anew was not reported"
    );
    std::fs::write(root_path.join("build/sub/again.md"), "again\n").unwrap();
    assert!(relisted("build/sub"), "the folder made anew is not watched");

    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}

/// The index keeps an opened file the walk leaves out once its tab is closed, and has no row for its
/// folder, where it reads as a symlink: that must not keep the folder watched.
#[test]
fn an_opened_file_s_folder_is_watched_only_while_it_is_asked_for() {
    let vault = tempfile::tempdir().unwrap();
    let root = vault.path().canonicalize().unwrap();
    std::fs::write(root.join(".gitignore"), "build/\n").unwrap();
    std::fs::create_dir(root.join("build")).unwrap();
    std::fs::write(root.join("build/out.md"), "out\n").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let mut index = Index::open(&cache.path().join("index.db")).unwrap();
    index.keep_opened(&root, "build/out.md").unwrap();

    let (tx, _rx) = channel();
    let (mut watcher, mut links) = (None, Default::default());
    let mut watched = |unindexed: &[&str]| {
        let asked = unindexed.iter().map(|dir| dir.to_string()).collect();
        super::watch(&mut watcher, &index, &root, &[], &asked, &mut links, &tx).unwrap();
        let dirs = watcher.as_ref().unwrap().dirs();
        dirs.contains(&root.join("build"))
    };
    assert!(watched(&["build"]));
    assert!(!watched(&[]), "the closed file's folder is still watched");
}
