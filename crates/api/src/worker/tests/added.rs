//! Files new to the vault, reported as added ([`Event::FilesAdded`]).

use super::*;

/// A file that appears in the vault is reported as added once the opening walk has ended, which
/// reports none: written straight, through a temporary renamed into place (a hidden one indexed
/// before the rename too), by this vault, or in a folder moved in. An edit, or a move within the
/// vault, brings no new file. Real watcher events.
#[test]
fn a_new_file_is_reported_as_added_and_an_edit_or_a_move_is_not() {
    let root = tempfile::tempdir().unwrap();
    for rel in ["Old.md", "Folder/In.md"] {
        let path = root.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "old\n").unwrap();
    }
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    // Every `FilesUsed` until `last` arrives, and for a moment after it.
    let added_until = |last: &dyn Fn(&Event) -> bool| {
        let mut added = Vec::new();
        let mut deadline = Instant::now() + BUDGET;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match events.recv_timeout(left) {
                Ok(Event::FilesUsed(rels)) => added.extend(rels),
                Ok(e) if last(&e) => deadline = Instant::now() + Duration::from_millis(800),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        added
    };
    let walked =
        |dir: &'static str| move |e: &Event| matches!(e, Event::Reconciled(s) if s.dir == dir);
    assert_eq!(added_until(&walked("")), Vec::<String>::new());
    let path = |rel: &str| root.path().join(rel);

    std::fs::write(path("Old.md"), "edited\n").unwrap();
    let changed = |e: &Event| matches!(e, Event::FileChanged(p) if p == "Old.md");
    assert_eq!(added_until(&changed), Vec::<String>::new(), "an edit");
    // FSEvents tells a rename as a removal and a creation, which reads as a new file.
    if cfg!(target_os = "linux") {
        std::fs::rename(path("Old.md"), path("Renamed.md")).unwrap();
        let renamed = |e: &Event| matches!(e, Event::FileRenamed { .. });
        assert_eq!(added_until(&renamed), Vec::<String>::new(), "a move");
    }
    let moves = [("Folder".to_string(), "Moved".to_string())];
    vault
        .rename(&vault.plan_moves(&moves).unwrap(), false)
        .unwrap();
    assert_eq!(
        added_until(&walked("Moved")),
        Vec::<String>::new(),
        "a move of ours"
    );

    // A hidden temporary the index took in on its own counts as nothing, and its rename as a write.
    std::fs::write(path(".Big.pdf.tmp"), "pdf\n").unwrap();
    let listed = |e: &Event| matches!(e, Event::DirsChanged(_));
    assert_eq!(added_until(&listed), Vec::<String>::new(), "a hidden file");
    std::fs::rename(path(".Big.pdf.tmp"), path("Big.pdf")).unwrap();
    std::fs::write(path("New.md"), "new\n").unwrap();
    std::fs::write(path("Atomic.md.tmp"), "new\n").unwrap();
    std::fs::rename(path("Atomic.md.tmp"), path("Atomic.md")).unwrap();
    vault.write_file("Pasted.png", b"png").unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir(outside.path().join("Box")).unwrap();
    std::fs::write(outside.path().join("Box/In.md"), "in\n").unwrap();
    std::fs::rename(outside.path().join("Box"), path("Box")).unwrap();
    let mut added = added_until(&walked("Box"));
    added.sort();
    assert_eq!(
        added,
        ["Atomic.md", "Big.pdf", "Box/In.md", "New.md", "Pasted.png"]
    );
}

/// More than `BULK_ADDED` files added at once, a checkout's, count as used none of them, so the
/// files the reader used stay; and of a few, a hidden file or a non-note git ignores never does.
#[test]
fn a_bulk_or_a_hidden_or_an_ignored_file_is_not_reported_as_added() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join(".gitignore"), "*.log\ndraft-*\n").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    // A folder moved in is one walk, whatever the debouncer makes of its files.
    let outside = tempfile::tempdir().unwrap();
    let bulk = outside.path().join("bulk");
    std::fs::create_dir(&bulk).unwrap();
    for i in 0..=super::BULK_ADDED {
        std::fs::write(bulk.join(format!("{i}.md")), "x\n").unwrap();
    }
    std::fs::rename(&bulk, f.vault.root().join("bulk")).unwrap();
    let walked = |e: &Event| matches!(e, Event::Reconciled(s) if s.dir == "bulk");
    assert!(f.wait(walked).is_some());
    let used = |e: &Event| matches!(e, Event::FilesUsed(_));
    let counted = wait_for(&f.events, used, Duration::from_millis(800));
    assert!(counted.is_none(), "a bulk: {counted:?}");

    let few = outside.path().join("few");
    std::fs::create_dir(&few).unwrap();
    for rel in [
        ".note.md.swp",
        "build.log",
        "draft-1.md",
        "draft-2.png",
        "kept.png",
    ] {
        std::fs::write(few.join(rel), "x\n").unwrap();
    }
    std::fs::rename(&few, f.vault.root().join("few")).unwrap();
    let Some(Event::FilesUsed(mut rels)) = f.wait(used) else {
        panic!("nothing counted");
    };
    rels.sort();
    assert_eq!(rels, ["few/draft-1.md", "few/kept.png"]);
}

/// Hand-overs less than a debounce apart are one burst, counted once it ends: a folder of three
/// and twenty new files handed over apart, either first, count as used none of them, while a file
/// handed over after each burst does. The hand-overs are the test's own, so the split is too.
#[test]
fn a_burst_handed_over_in_parts_is_counted_whole() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (tx, rx) = channel();
    let (events, event_rx) = channel();
    let worker = spawn(
        root_path.clone(),
        Index::open(&cache.path().join("index.db")).unwrap(),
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
    let write = |rels: &[String]| {
        for rel in rels {
            let path = root_path.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "x\n").unwrap();
        }
    };
    // The news of `rels` at once, as the debouncer would give it.
    let hand_over = |rels: &[String]| {
        let top = |rel: &String| root_path.join(rel.split('/').next().unwrap());
        let news: BTreeSet<PathBuf> = rels.iter().map(top).collect();
        let news = news.into_iter().map(VaultEvent::Changed).collect();
        tx.send(Msg::Watched(news)).unwrap();
    };
    // Waits for an event, keeping what counts as used on the way.
    let used = std::cell::RefCell::new(Vec::new());
    let wait = |until: fn(&Event) -> bool, budget| {
        let seen = |e: &Event| {
            if let Event::FilesUsed(rels) = e {
                used.borrow_mut().extend(rels.iter().cloned());
            }
            until(e)
        };
        wait_for(&event_rx, seen, budget).is_some()
    };
    let added = |e: &Event| matches!(e, Event::FilesAdded(_));
    let ended = |e: &Event| matches!(e, Event::FilesUsed(_));

    for folder_first in [true, false] {
        // Again where a loaded machine let a debounce pass between the two, which are two bursts.
        let counted = (0..20).find_map(|n| {
            let at = format!("{folder_first}-{n}");
            let folder: Vec<_> = (0..3).map(|i| format!("box-{at}/{i}.md")).collect();
            let files: Vec<_> = (0..20).map(|i| format!("new-{at}-{i}.md")).collect();
            let parts = match folder_first {
                true => [folder, files],
                false => [files, folder],
            };
            parts.iter().for_each(|part| write(part));
            let begun = Instant::now();
            hand_over(&parts[0]);
            assert!(wait(added, BUDGET), "the first part added nothing");
            hand_over(&parts[1]);
            let one_burst = begun.elapsed() < DEBOUNCE;
            assert!(wait(added, BUDGET), "the second part added nothing");
            // A burst that counts for nothing ends without a word, so single files follow until
            // one is counted: one that comes before the end is part of the burst.
            let ends = (0..20).any(|i| {
                wait(ended, 3 * DEBOUNCE) || {
                    let single = [format!("single-{at}-{i}.md")];
                    write(&single);
                    hand_over(&single);
                    false
                }
            });
            assert!(ends, "no file counted after the burst");
            let counted = std::mem::take(&mut *used.borrow_mut());
            one_burst.then_some(counted)
        });
        let counted = counted.expect("the parts were never less than a debounce apart");
        assert!(
            counted.iter().all(|rel| rel.starts_with("single-")),
            "folder first {folder_first}: {counted:?}"
        );
    }
    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}

/// A file another process sharing the index took in first is as new here as one this worker takes
/// in: added on the first news of it, written since or not, on its own or in a folder the news
/// asks to walk. An edit it took in first, or a move, of a file or of a folder, brings no new
/// file, while a temporary's rename does. The other process is a second connection the test
/// writes through before it hands the news over.
#[test]
fn a_file_another_process_indexed_first_is_added() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let path = |rel: &str| root_path.join(rel);
    let write = |rel: &str, text: &str| {
        std::fs::create_dir_all(path(rel).parent().unwrap()).unwrap();
        std::fs::write(path(rel), text).unwrap();
    };
    write("Old.md", "old\n");
    write("Folder/In.md", "in\n");
    // Neither was written moments ago, as a temporary is.
    for rel in ["Old.md", "Folder"] {
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        let file = std::fs::File::open(path(rel)).unwrap();
        file.set_modified(long_ago).unwrap();
    }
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
    let mut other = Index::open(&db).unwrap();
    // The files added and those changed by news of `news`, the inbox empty again.
    let heard = |news: Vec<VaultEvent>| {
        tx.send(Msg::Watched(news)).unwrap();
        // Behind the news and the walk it may ask for.
        for _ in 0..2 {
            let (reply, settled) = channel();
            tx.send(Msg::Settled(reply)).unwrap();
            settled.recv().unwrap();
        }
        let (mut added, mut changed) = (Vec::new(), Vec::new());
        for e in event_rx.try_iter() {
            match e {
                Event::FilesAdded(rels) => added.extend(rels),
                Event::FileChanged(rel) => changed.push(rel),
                _ => {}
            }
        }
        (added, changed)
    };
    let changed = |rel: &str| VaultEvent::Changed(path(rel));
    let renamed = |from: &str, to: &str| VaultEvent::Renamed {
        from: path(from),
        to: path(to),
    };
    let none = Vec::<String>::new();

    write("New.md", "new\n");
    other.update_file(&root_path, "New.md").unwrap();
    assert_eq!(heard(vec![changed("New.md")]).0, ["New.md"], "a new file");
    for rel in ["New.md", "Old.md"] {
        write(rel, "edited since\n");
        other.update_file(&root_path, rel).unwrap();
        let (added, news) = heard(vec![changed(rel)]);
        assert_eq!(
            (added, news),
            (none.clone(), vec![rel.to_string()]),
            "an edit"
        );
    }
    write("Twice.md", "one\n");
    other.update_file(&root_path, "Twice.md").unwrap();
    write("Twice.md", "one and two\n");
    assert_eq!(
        heard(vec![changed("Twice.md"), changed("Twice.md")]).0,
        ["Twice.md"],
        "a new file written again before its news came"
    );
    write("Fresh/In.md", "in\n");
    for rel in ["Fresh", "Fresh/In.md"] {
        other.update_file(&root_path, rel).unwrap();
    }
    assert_eq!(heard(vec![changed("Fresh")]).0, ["Fresh/In.md"], "a folder");

    let file = std::fs::File::open(path("Old.md")).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    for (from, to) in [("Old.md", "Moved.md"), ("Folder", "Box")] {
        std::fs::rename(path(from), path(to)).unwrap();
        other.remove_file_batched(from).unwrap();
        other.update_file(&root_path, to).unwrap();
        if to == "Box" {
            other.update_file(&root_path, "Box/In.md").unwrap();
        }
        assert_eq!(heard(vec![renamed(from, to)]).0, none, "a move to {to}");
    }
    write("Report.md.tmp", "report\n");
    std::fs::rename(path("Report.md.tmp"), path("Report.md")).unwrap();
    other.update_file(&root_path, "Report.md").unwrap();
    assert_eq!(
        heard(vec![renamed("Report.md.tmp", "Report.md")]).0,
        ["Report.md"],
        "a temporary renamed into place"
    );
    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}
