//! A file open in a tab, told of as it is written ([`Event::FileWritten`]).

use super::*;

fn written(e: &Event) -> bool {
    matches!(e, Event::FileWritten { rel, .. } if rel == "Note.md")
}

fn changed(e: &Event) -> bool {
    matches!(e, Event::FileChanged(rel) if rel == "Note.md")
}

/// A write to an opened file is told of while a walk still holds the index up, and once more
/// when the index has it. Depends on real inotify events.
#[test]
fn a_write_to_an_opened_file_is_told_of_past_a_walk() {
    let root = tempfile::tempdir().unwrap();
    for i in 0..1000 {
        std::fs::write(root.path().join(format!("n{i}.md")), "body").unwrap();
    }
    std::fs::write(root.path().join("Note.md"), "before").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let db = cache.path().join("index.db");
    let (vault, events) = crate::Vault::open_at(root.path(), &db, VaultConfig::default()).unwrap();
    vault.keep_opened("Note.md").unwrap();
    std::fs::write(vault.root().join("Note.md"), "quokka").unwrap();
    let etag = Etag::of(&vault.root().join("Note.md")).unwrap();

    let first = |e: &Event| written(e) || changed(e) || matches!(e, Event::Reconciled(_));
    let told = wait_for(&events, first, BUDGET);
    assert!(
        matches!(&told, Some(Event::FileWritten { etag: at, .. }) if *at == etag),
        "{told:?}"
    );
    assert!(wait_for(&events, changed, BUDGET).is_some());
    let found = || vault.search("quokka", 10, false).unwrap().len() == 1;
    assert!(poll_until(found, BUDGET));
}

/// A save of ours to an opened file is told of at the etag it answered, by which its tab knows
/// it, and never as a change from outside. Depends on real inotify events.
#[test]
fn our_own_save_of_an_opened_file_is_told_of_at_its_etag_alone() {
    let f = Fixture::open(VaultConfig::default());
    f.write("Note.md", "one\n");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());
    f.vault.keep_opened("Note.md").unwrap();
    let (_, etag) = f.vault.read("Note.md").unwrap();
    let saved = f.vault.save("Note.md", "two\n", Some(etag)).unwrap();
    let told = f.wait(written);
    assert!(
        matches!(told, Some(Event::FileWritten { etag, .. }) if etag == saved),
        "{told:?}, saved {saved:?}"
    );
    let again = |e: &Event| written(e) || changed(e);
    let told = wait_for(&f.events, again, Duration::from_secs(2));
    assert!(told.is_none(), "our own save came back: {told:?}");
}

/// Half a file is news to nobody until its writer closes it, nor taken into the index. Depends on
/// real inotify events.
#[test]
fn a_half_written_opened_file_waits_for_its_writer() {
    use std::io::Write as _;
    let f = Fixture::open(VaultConfig::default());
    f.write("Note.md", "one\n");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());
    f.vault.keep_opened("Note.md").unwrap();

    let started = Instant::now();
    let mut writer = std::fs::File::create(f.vault.root().join("Note.md")).unwrap();
    writer.write_all(b"quokka ").unwrap();
    // Past the watcher's debounce, and short of the two seconds a file kept open is waited for.
    let told = wait_for(
        &f.events,
        |e| written(e) || changed(e),
        Duration::from_millis(1200),
    );
    let half = f.vault.search("quokka", 10, false).unwrap();
    if started.elapsed() < Duration::from_secs(2) {
        assert!(told.is_none(), "half a file was told of: {told:?}");
        assert!(half.is_empty(), "half a file was indexed");
    }

    writer.write_all(b"census\n").unwrap();
    drop(writer);
    assert!(f.wait(written).is_some());
    assert!(f.wait(changed).is_some());
    assert_eq!(f.vault.search("census", 10, false).unwrap().len(), 1);
}

/// An opened file's folder removed and made again is watched again. Depends on real inotify
/// events.
#[test]
fn a_folder_made_again_has_its_opened_file_told_of() {
    let f = Fixture::open(VaultConfig::default());
    f.write("sub/Note.md", "one\n");
    f.vault.keep_opened("sub/Note.md").unwrap();
    let written = |e: &Event| matches!(e, Event::FileWritten { rel, .. } if rel == "sub/Note.md");
    f.write("sub/Note.md", "two\n");
    assert!(f.wait(written).is_some());

    std::fs::remove_dir_all(f.vault.root().join("sub")).unwrap();
    let gone = |e: &Event| matches!(e, Event::FileRemoved(rel) if rel == "sub");
    assert!(f.wait(gone).is_some());
    let mut n = 0;
    let told = || {
        n += 1;
        f.write("sub/Note.md", &format!("again {n}\n"));
        wait_for(&f.events, written, Duration::from_millis(500)).is_some()
    };
    assert!(poll_until(told, BUDGET), "never told of again");
}
