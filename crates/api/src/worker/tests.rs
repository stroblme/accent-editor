//! The `worker` module's tests.

use super::{BULK_ADDED, Msg, RUN, spawn, watch};
use crate::local::Ignored;
use crate::tests::*;
use crate::{Etag, Event, VaultConfig, fs};
use accent_core::index::{Index, Phase};
use accent_core::watch::opened::Files;
use accent_core::watch::{DEBOUNCE, VaultEvent};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicU8;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::{Duration, Instant};

mod added;
mod aliases;
mod cold;
mod folders;
// No other kernel tells of a close (`accent_core::watch::opened`).
#[cfg(target_os = "linux")]
mod opened;
mod own_writes;

/// Verify pause retains rows and ignores other scan triggers until resume
/// finishes indexing. Enough files keep the walk active when `open` returns.
#[test]
fn a_stopped_vault_keeps_its_index_and_waits_to_be_resumed() {
    let root = tempfile::tempdir().unwrap();
    let notes = 1000;
    for i in 0..notes {
        std::fs::write(root.path().join(format!("n{i}.md")), "body").unwrap();
    }
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    vault.stop_indexing().unwrap();

    let first = wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET);
    let Some(Event::Reconciled(stats)) = first else {
        panic!("no reconcile: {first:?}");
    };
    assert!(stats.stopped, "the first walk was stopped: {stats:?}");
    let partial = vault.file_paths(false).unwrap().len();
    assert!(partial < notes, "a partial index, {partial} of {notes}");

    // A rescan is what a folder moved in, an Android resume and a reconnect all come down to.
    // None of them may restart the walk the user has just stopped.
    vault.rescan().unwrap();
    assert!(
        wait_for(
            &events,
            |e| matches!(e, Event::Reconciled(_)),
            Duration::from_millis(500),
        )
        .is_none(),
        "a paused vault walked again on a rescan"
    );

    vault.resume_indexing().unwrap();
    let done = wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET);
    let Some(Event::Reconciled(stats)) = done else {
        panic!("no reconcile after resume: {done:?}");
    };
    assert!(!stats.stopped);
    assert_eq!(vault.file_paths(false).unwrap().len(), notes);
}

/// Closing a vault mid-walk stops the walk rather than waiting for it, and the next open
/// carries on by itself: a close is no pause.
#[test]
fn closing_a_vault_mid_walk_stops_the_walk_and_the_next_open_finishes_it() {
    let root = tempfile::tempdir().unwrap();
    let notes = 1000;
    for i in 0..notes {
        std::fs::write(root.path().join(format!("n{i}.md")), "body").unwrap();
    }
    let cache = tempfile::tempdir().unwrap();
    let db = cache.path().join("index.db");
    let open = || crate::Vault::open_at(root.path(), &db, VaultConfig::default()).unwrap();

    drop(open());
    let partial = Index::open(&db).unwrap().file_paths(false).unwrap().len();
    assert!(partial < notes, "the close waited for the walk");

    let (vault, events) = open();
    let done = wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET);
    let Some(Event::Reconciled(stats)) = done else {
        panic!("no reconcile after the reopen: {done:?}");
    };
    assert!(!stats.stopped);
    assert_eq!(vault.file_paths(false).unwrap().len(), notes);
}

/// Verify scans report edits before watcher echoes. Without watching,
/// only the scan can notify the open tab.
#[test]
fn a_file_a_walk_finds_changed_is_reported_as_changed() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("Note.md"), "old\n").unwrap();
    std::fs::write(root.path().join("Other.md"), "same\n").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_unwatched_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());

    std::fs::write(root.path().join("Note.md"), "new text\n").unwrap();
    vault.rescan().unwrap();
    let mut changed = Vec::new();
    loop {
        match events.recv_timeout(BUDGET).expect("no reconcile") {
            Event::FileChanged(rel) => changed.push(rel),
            Event::Reconciled(_) => break,
            _ => {}
        }
    }
    assert_eq!(changed, ["Note.md"]);
}

/// A walk that runs while a save is under way leaves the save's temporary out: taken in, it would
/// stay as a second file with the note's text once it has the note's name.
#[test]
fn a_walk_during_a_save_leaves_its_temporary_out() {
    let f = Fixture::open(VaultConfig::default());
    f.write(".accent-Ls2bq3", "zebra\n");
    f.vault.rescan().unwrap();
    assert!(f.wait(|e| matches!(e, Event::Reconciled(_))).is_some());
    let at = |rel: &str| f.vault.root().join(rel);
    std::fs::rename(at(".accent-Ls2bq3"), at("a.md")).unwrap();
    f.vault.wrote("a.md").unwrap();
    assert_eq!(f.vault.search_files("zebra", None).unwrap(), ["a.md"]);
}

/// Depends on real inotify events.
#[test]
fn external_write_emits_file_changed_and_becomes_searchable() {
    let f = Fixture::open(VaultConfig::default());
    f.write("Note.md", "hello");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    f.write("Note.md", "kumquat harvest");

    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "Note.md"))
            .is_some(),
        "an external edit must reach the UI"
    );
    assert!(poll_until(
        || !f.vault.search("kumquat", 10, false).unwrap().is_empty(),
        BUDGET
    ));
}

/// Non-markdown files are stat-only rows in the index, but an external edit still has to
/// reach whoever has the file open. Depends on real inotify events.
#[test]
fn external_write_to_a_code_file_emits_file_changed() {
    let f = Fixture::open(VaultConfig::default());
    f.write("tool.py", "print(1)\n");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    f.write("tool.py", "print(2)\n");

    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "tool.py"))
            .is_some(),
        "an external edit to a source file must reach the UI"
    );
}

/// A note that is a symlink to a file in no watched folder hears of its target being rewritten,
/// in place or by a rename over it: its target's folder is watched for it. Depends on real
/// inotify events.
#[test]
fn a_symlinked_note_hears_of_its_target() {
    let outside = tempfile::tempdir().unwrap();
    let target = outside.path().join("real.md");
    std::fs::write(&target, "old\n").unwrap();
    let root = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(&target, root.path().join("linked.md")).unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    let linked = |e: &Event| matches!(e, Event::FileChanged(p) if p == "linked.md");

    std::fs::write(&target, "in place\n").unwrap();
    assert!(
        f.wait(linked).is_some(),
        "a write to the target went unheard"
    );

    let temp = outside.path().join(".real.md.tmp");
    std::fs::write(&temp, "renamed over\n").unwrap();
    std::fs::rename(&temp, &target).unwrap();
    assert!(
        f.wait(linked).is_some(),
        "a rename over the target went unheard"
    );
}

/// A second path to a note, an alias the walk keeps rather than a row, hears of the note being
/// written: the watcher's news names the row alone. Depends on real inotify events.
#[test]
fn an_alias_hears_of_its_file() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("note.md"), "old\n").unwrap();
    std::fs::create_dir(root.path().join("d")).unwrap();
    std::os::unix::fs::symlink("../note.md", root.path().join("d/link.md")).unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    f.write("note.md", "new\n");
    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "d/link.md"))
            .is_some(),
        "the alias heard nothing"
    );
    assert!(
        f.vault
            .file_paths(false)
            .unwrap()
            .iter()
            .all(|p| p != "d/link.md"),
        "the alias became a row"
    );
}

/// News naming an alias is its row's: a hard link written through its own name and a save
/// through a symlinked alias update the row, which hears of it, and neither alias becomes a row.
/// Depends on real inotify events.
#[test]
fn news_naming_an_alias_is_its_rows() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("note.md"), "old\n").unwrap();
    std::fs::create_dir(root.path().join("d")).unwrap();
    std::fs::hard_link(root.path().join("note.md"), root.path().join("d/hard.md")).unwrap();
    std::os::unix::fs::symlink("../note.md", root.path().join("d/link.md")).unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    f.write("d/hard.md", "quokka census\n");
    assert!(
        f.wait(|e| matches!(e, Event::FileChanged(p) if p == "note.md"))
            .is_some(),
        "the row heard nothing"
    );
    let (_, etag) = f.vault.read("d/link.md").unwrap();
    f.vault
        .save("d/link.md", "wombat census\n", Some(etag))
        .unwrap();
    assert!(poll_until(
        || !f.vault.search("wombat", 10, false).unwrap().is_empty(),
        BUDGET
    ));
    let rows = f.vault.file_paths(false).unwrap();
    assert!(
        !rows.iter().any(|p| p.starts_with("d/")),
        "an alias became a row: {rows:?}"
    );
}

/// A worker that panics says so on its way out, though the event channel stays open.
#[test]
fn a_worker_that_panics_says_it_is_gone() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (tx, rx) = channel();
    let (events, event_rx) = channel();
    // The language providers' sender, which keeps the channel open past the worker.
    let _providers = events.clone();
    let worker = spawn(
        root.path().canonicalize().unwrap(),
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

    tx.send(Msg::Panic).unwrap();
    let said = |e: &Event| matches!(e, Event::Error(why) if why.contains("the test's own panic"));
    assert!(
        wait_for(&event_rx, said, BUDGET).is_some(),
        "no reason given"
    );
    assert!(
        wait_for(&event_rx, |e| matches!(e, Event::WorkerGone), BUDGET).is_some(),
        "nothing heard of the worker's end"
    );
    assert!(worker.join().is_ok(), "the panic left the thread");
}

/// Depends on real inotify events.
#[test]
fn a_new_file_in_a_subdirectory_reports_its_parent_dir() {
    let f = Fixture::open(VaultConfig::default());
    std::fs::create_dir(f.vault.root().join("sub")).unwrap();
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    f.write("sub/New.md", "fresh");

    match f
        .wait(|e| matches!(e, Event::DirsChanged(d) if d.contains(&"sub".to_string())))
        .expect("no DirsChanged for the parent directory")
    {
        Event::DirsChanged(dirs) => assert_eq!(dirs, ["sub"]),
        other => panic!("expected DirsChanged, got {other:?}"),
    }
}

/// Depends on real inotify events.
#[test]
fn a_conflict_copy_emits_conflict_and_stays_out_of_search() {
    let f = Fixture::open(VaultConfig::default());
    f.write("Note.md", "mine");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    f.write(CONFLICT, "wombat census");

    match f
        .wait(|e| matches!(e, Event::Conflict { .. }))
        .expect("no Conflict event")
    {
        Event::Conflict { original, conflict } => {
            assert_eq!(original, "Note.md");
            assert_eq!(conflict, CONFLICT);
        }
        other => panic!("expected Conflict, got {other:?}"),
    }
    assert!(poll_until(
        || f.vault.conflicts().unwrap() == [("Note.md".to_string(), CONFLICT.to_string())],
        BUDGET
    ));
    assert_eq!(f.vault.conflicts_of("Note.md").unwrap(), [CONFLICT]);
    assert!(f.vault.conflicts_of("Other.md").unwrap().is_empty());
    assert!(
        f.vault.search("wombat", 10, false).unwrap().is_empty(),
        "a conflict copy is never a note"
    );
}

/// A note's conflict copies go along with a rename outside accent, and back, never over a file
/// that is there. Depends on real inotify events.
#[test]
fn a_conflict_copy_follows_its_note_through_a_rename_outside() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("Note.md"), "mine").unwrap();
    std::fs::write(root.path().join(CONFLICT), "theirs").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    let rename = |from: &str, to: &str| {
        let at = |rel: &str| f.vault.root().join(rel);
        std::fs::rename(at(from), at(to)).unwrap();
    };
    let copies = |rel: &str, copy: &str| {
        let found = || f.vault.conflicts_of(rel).unwrap() == [copy];
        assert!(poll_until(found, BUDGET), "{:?}", f.vault.file_paths(true));
    };
    let moved = CONFLICT.replace("Note", "Moved");

    std::fs::create_dir(f.vault.root().join("Sub")).unwrap();
    rename("Note.md", "Sub/Moved.md");
    copies("Sub/Moved.md", &format!("Sub/{moved}"));
    let told =
        |e: &Event| matches!(e, Event::Conflict { original, .. } if original == "Sub/Moved.md");
    assert!(f.wait(told).is_some());
    assert_eq!(f.read(&format!("Sub/{moved}")), "theirs");
    rename("Sub/Moved.md", "Note.md");
    copies("Note.md", CONFLICT);

    f.write(&moved, "another's");
    rename("Note.md", "Moved.md");
    copies("Moved.md", &moved);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(
        (f.read(CONFLICT), f.read(&moved)),
        ("theirs".into(), "another's".into())
    );
}

/// A checkout, and any rename on macOS or in a polled vault, is told as a removal and a new file:
/// the copies go along to one of the note's own text, and back to a name they had, whatever was
/// edited meanwhile, but not to another file.
#[test]
fn a_conflict_copy_follows_its_note_through_a_checkout() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("Note.md"), "mine").unwrap();
    std::fs::write(root.path().join(CONFLICT), "theirs").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());
    let checkout = |from: &str, to: &str, text: &str| {
        std::fs::remove_file(f.vault.root().join(from)).unwrap();
        f.write(to, text);
        assert!(
            f.wait(|e| matches!(e, Event::FileRemoved(rel) if rel == from))
                .is_some()
        );
        assert!(f.wait(|e| matches!(e, Event::FilesAdded(_))).is_some());
    };
    let copies = |rel: &str, copy: &str| {
        let found = || f.vault.conflicts_of(rel).unwrap() == [copy];
        assert!(poll_until(found, BUDGET), "{:?}", f.vault.file_paths(true));
    };

    checkout("Note.md", "Sub/Moved.md", "mine");
    copies(
        "Sub/Moved.md",
        &format!("Sub/{}", CONFLICT.replace("Note", "Moved")),
    );
    f.write("Sub/Moved.md", "mine, edited");
    assert!(f.wait(|e| matches!(e, Event::FileChanged(_))).is_some());
    checkout("Sub/Moved.md", "Note.md", "mine");
    copies("Note.md", CONFLICT);

    checkout("Note.md", "Other.md", "unrelated");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(f.read(CONFLICT), "theirs");
}

/// A note renamed away and written anew is still the note, its tab staying with it: Emacs makes
/// its backup so, and Syncthing its conflict copy of what it is about to replace, which is told
/// as any other. Depends on real inotify events.
#[test]
fn a_note_renamed_to_make_room_for_its_new_version_stays_the_note() {
    for aside in ["Note.md~", CONFLICT] {
        let f = Fixture::open(VaultConfig::default());
        f.write("Note.md", "one");
        assert!(f.wait(|e| matches!(e, Event::FilesUsed(_))).is_some());

        let at = |rel: &str| f.vault.root().join(rel);
        std::fs::rename(at("Note.md"), at(aside)).unwrap();
        f.write(".syncthing.Note.md.tmp", "two");
        std::fs::rename(at(".syncthing.Note.md.tmp"), at("Note.md")).unwrap();

        let mut told = Vec::new();
        let ended = |e: &Event| matches!(e, Event::DirsChanged(_));
        while !told.last().is_some_and(ended) {
            told.push(f.events.recv_timeout(BUDGET).unwrap());
        }
        let told = |pred: fn(&Event) -> bool| told.iter().any(pred);
        assert!(told(
            |e| matches!(e, Event::FileChanged(rel) if rel == "Note.md")
        ));
        assert!(!told(|e| matches!(e, Event::FileRenamed { .. })), "{aside}");
        let conflict =
            |e: &Event| matches!(e, Event::Conflict { original, .. } if original == "Note.md");
        assert_eq!(told(conflict), aside == CONFLICT);
        let used = |e: &Event| matches!(e, Event::FilesUsed(_));
        assert!(wait_for(&f.events, used, Duration::from_secs(1)).is_none());
    }
}

/// Verify temp-plus-rename `Remove`/`Create` events do not report a note
/// removed while it remains on disk, which would close its tab.
#[test]
fn an_external_atomic_rewrite_is_a_change_not_a_removal() {
    let f = Fixture::open(VaultConfig::default());
    f.write("Note.md", "one\n");
    assert!(f.wait(|e| matches!(e, Event::DirsChanged(_))).is_some());

    let path = f.vault.root().join("Note.md");
    let _ = std::fs::read_to_string(&path).unwrap();
    fs::write_note(&path, "someone else wrote this\n", None).unwrap();

    let (mut removed, mut changed) = (false, false);
    let deadline = Instant::now() + BUDGET;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        match f.events.recv_timeout(left) {
            Ok(Event::FileRemoved(p)) if p == "Note.md" => removed = true,
            Ok(Event::FileChanged(p)) if p == "Note.md" => {
                changed = true;
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert!(
        !removed,
        "a note that is still on disk was reported removed"
    );
    assert!(changed, "the external rewrite never reached the UI");
}

/// A Syncthing pull is one batch of files; the links in all of them still have to resolve.
#[test]
fn a_burst_of_writes_resolves_the_links_in_all_of_them() {
    let f = Fixture::open(VaultConfig::default());
    for i in 0..10 {
        f.write(&format!("n{i}.md"), "see [[Target]]\n");
    }
    f.write("Target.md", "here\n");

    assert!(poll_until(
        || f.vault.backlinks("Target.md").unwrap().len() == 10,
        BUDGET
    ));
}

/// A vault opened on `files`, each `(rel, text)`.
fn open_with(files: &[(&str, &str)]) -> Fixture {
    let root = tempfile::tempdir().unwrap();
    for (rel, text) in files {
        std::fs::write(root.path().join(rel), text).unwrap();
    }
    Fixture::open_dir(root, VaultConfig::default())
}

/// A batch resolves only what its files can have changed, so each kind of change is pinned
/// here: an edit moves the note's own links.
#[test]
fn an_edit_points_its_links_at_their_new_targets() {
    let f = open_with(&[("A.md", "a\n"), ("B.md", "b\n"), ("n.md", "see [[A]]\n")]);
    assert_eq!(f.vault.backlinks("A.md").unwrap().len(), 1);

    f.vault.save("n.md", "see [[B]]\n", None).unwrap();

    assert!(poll_until(
        || f.vault.backlinks("B.md").unwrap().len() == 1,
        BUDGET
    ));
    assert!(f.vault.backlinks("A.md").unwrap().is_empty());
}

/// A new note takes the links other notes wrote to it before it existed.
#[test]
fn a_new_note_takes_the_links_that_were_waiting_for_it() {
    let f = open_with(&[("n.md", "see [[Later]]\n")]);
    assert_eq!(f.vault.missing_notes().unwrap(), ["Later.md"]);

    f.vault.save("Later.md", "here\n", None).unwrap();

    assert!(poll_until(
        || f.vault.backlinks("Later.md").unwrap().len() == 1,
        BUDGET
    ));
    assert!(f.vault.missing_notes().unwrap().is_empty());
}

/// A deleted note leaves the links to it dangling, offered again as a note to write.
#[test]
fn a_deleted_note_leaves_the_links_to_it_dangling() {
    let f = open_with(&[("Gone.md", "soon\n"), ("n.md", "see [[Gone]]\n")]);
    assert!(f.vault.missing_notes().unwrap().is_empty());

    f.vault.delete("Gone.md").unwrap();

    assert!(poll_until(
        || f.vault.missing_notes().unwrap() == ["Gone.md"],
        BUDGET
    ));
}

/// The usual case: Syncthing left the conflict while accent was closed, so no watcher event
/// will ever announce it.
#[test]
fn conflicts_already_in_the_vault_reach_the_ui_once() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("Note.md"), "mine\n").unwrap();
    std::fs::write(root.path().join(CONFLICT), "theirs\n").unwrap();

    let f = Fixture::open_dir(root, VaultConfig::default());

    match f
        .wait(|e| matches!(e, Event::Conflict { .. }))
        .expect("no Conflict event for a conflict that was already there")
    {
        Event::Conflict { original, conflict } => {
            assert_eq!(
                (original.as_str(), conflict.as_str()),
                ("Note.md", CONFLICT)
            );
        }
        other => panic!("expected Conflict, got {other:?}"),
    }

    // A rescan finds the same pair; the UI must not be offered it twice.
    f.vault.rescan().unwrap();
    assert!(f.wait(|e| matches!(e, Event::Reconciled(_))).is_some());
    assert!(
        wait_for(
            &f.events,
            |e| matches!(e, Event::Conflict { .. }),
            Duration::from_secs(1)
        )
        .is_none(),
        "the same conflict was offered twice"
    );
}

#[test]
fn dropping_the_vault_stops_the_worker() {
    let f = Fixture::open(VaultConfig::default());
    let Fixture {
        vault,
        events,
        root: _root,
        _cache,
    } = f;
    drop(vault);

    // The worker holds the only sender: a disconnect proves the thread is gone.
    let deadline = Instant::now() + BUDGET;
    loop {
        match events.recv_timeout(Duration::from_millis(200)) {
            Ok(_) => {}
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                assert!(Instant::now() < deadline, "the worker outlived the vault")
            }
        }
    }
}

/// Verify external commits emit git events from explicitly watched repo
/// paths, without indexing `.git` or reporting its files as vault changes.
#[test]
fn a_commit_outside_the_app_reports_as_a_git_change() {
    if std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_err()
    {
        return;
    }
    let f = Fixture::open(VaultConfig::default());
    let root = f.vault.root().to_path_buf();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(&root)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@t")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    f.write("a.md", "one\n");
    f.vault.rescan().unwrap();
    assert!(f.wait(|e| matches!(e, Event::Reconciled(_))).is_some());

    // Asking for the repositories is what puts `.git` in the watch set.
    let git_dir = f.vault.repos().unwrap().remove(0).git_dir;
    git(&["add", "a.md"]);
    git(&["commit", "-qm", "one"]);

    // Naming the repository it was in, so the pane asks git about that one alone.
    assert!(
        f.wait(|e| matches!(e, Event::GitChanged(Some(dir)) if *dir == git_dir))
            .is_some(),
        "a commit has to reach the pane"
    );

    // A push moves its remote-tracking ref and nothing else the watcher saw: one made in a
    // shell, or one a host finished after the link dropped, has to reach the pane too. Here to
    // a remote added after the watch set was made, of a branch whose ref is a level down.
    let bare = tempfile::tempdir().unwrap();
    git(&["init", "-q", "--bare", &bare.path().to_string_lossy()]);
    git(&["remote", "add", "origin", &bare.path().to_string_lossy()]);
    git(&["switch", "-q", "-c", "feature/x"]);
    git(&["push", "-q", "-u", "origin", "feature/x"]);
    git(&["commit", "-q", "--allow-empty", "-m", "two"]);
    let _ = wait_for(&f.events, |_| false, Duration::from_millis(1500));
    let repo = &f.vault.repos().unwrap()[0];
    assert_eq!(crate::git::status(repo).unwrap().branch.ahead, 1);
    git(&["push", "-q"]);
    assert!(
        f.wait(|e| matches!(e, Event::GitChanged(Some(_))))
            .is_some(),
        "a push has to reach the pane"
    );
    assert_eq!(crate::git::status(repo).unwrap().branch.ahead, 0);

    // A repository removed names none, which has the pane look for repositories again.
    std::fs::remove_dir_all(&git_dir).unwrap();
    assert!(
        f.wait(|e| matches!(e, Event::GitChanged(None))).is_some(),
        "a `.git` gone has to reach the pane"
    );
}

#[test]
fn a_git_write_names_the_deepest_git_dir_holding_it() {
    let tmp = tempfile::tempdir().unwrap();
    let (top, sub) = (tmp.path().join(".git"), tmp.path().join(".git/modules/s"));
    std::fs::create_dir_all(&sub).unwrap();
    let known = [top.clone(), sub.clone()];
    assert_eq!(super::git_dir_of(&sub.join("HEAD"), &known), Some(sub));
    assert_eq!(super::git_dir_of(&top.join("index"), &known), Some(top));
    // A `git init` in a folder, and a repository whose git dir has gone since.
    let new = tmp.path().join("new/.git");
    assert_eq!(super::git_dir_of(&new, &known), None);
    assert_eq!(super::git_dir_of(&new.join("HEAD"), &[new]), None);
}

/// Verify `.gitignore` edits remove newly ignored trees and index newly
/// unignored ones. Query index state, since unrelated reconciliation
/// events could satisfy an event wait.
#[test]
fn editing_a_gitignore_walks_the_vault_again() {
    let f = Fixture::open(VaultConfig::default());
    let run = "mlruns/run.md".to_string();
    let indexed = || f.vault.file_paths(false).unwrap().contains(&run);
    f.write("keep.md", "keep\n");
    f.write(&run, "run\n");
    f.vault.rescan().unwrap();
    assert!(poll_until(indexed, BUDGET), "the walk missed the tree");

    f.write(".gitignore", "mlruns/\n");
    assert!(
        poll_until(|| !indexed(), BUDGET),
        "a newly ignored tree stayed in the index"
    );

    f.write(".gitignore", "# nothing\n");
    assert!(
        poll_until(indexed, BUDGET),
        "the tree stayed lazy after it stopped being ignored"
    );
}

/// A `.gitignore` below the root rules nothing outside its own folder, so editing one walks
/// that folder alone: `sub` and its `.gitignore`, the tree it now ignores gone.
#[test]
fn editing_a_nested_gitignore_walks_its_folder_alone() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("keep.md"), "keep\n").unwrap();
    std::fs::create_dir_all(root.path().join("sub/mlruns")).unwrap();
    std::fs::write(root.path().join("sub/mlruns/run.md"), "run\n").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    f.write("sub/.gitignore", "mlruns/\n");
    let done = f.wait(|e| matches!(e, Event::Reconciled(_)));
    let Some(Event::Reconciled(stats)) = done else {
        panic!("no walk: {done:?}");
    };
    assert_eq!(stats.scanned, 2, "{stats:?}");
    let paths = f.vault.file_paths(false).unwrap();
    assert_eq!(paths, ["keep.md", "sub/.gitignore"]);
}

/// Reload on a folder walks that folder: what no watcher reported under it is taken in, and
/// what changed outside it is left to a walk of its own. Unwatched, so only a walk finds either.
#[test]
fn a_walk_of_one_folder_takes_in_that_folder_alone() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_unwatched_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());

    std::fs::write(root.path().join("sub/new.md"), "new\n").unwrap();
    std::fs::write(root.path().join("top.md"), "top\n").unwrap();
    vault.rescan_dir("sub").unwrap();
    assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
    assert_eq!(vault.file_paths(false).unwrap(), ["sub/new.md"]);
    assert!(vault.rescan_dir("../elsewhere").is_err());
}

/// A `chmod` or a `touch` of a folder holding files reads as a change of the folder, as a
/// folder moved in does: either is a walk of that folder, never of the vault.
#[test]
fn a_folder_changed_in_place_walks_that_folder_alone() {
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("top.md"), "top\n").unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    std::fs::write(root.path().join("sub/a.md"), "a\n").unwrap();
    let f = Fixture::open_dir(root, VaultConfig::default());

    let sub = f.vault.root().join("sub");
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o700)).unwrap();
    let walked = f.wait(|e| matches!(e, Event::Reconciled(_)));
    let Some(Event::Reconciled(stats)) = walked else {
        panic!("no walk: {walked:?}");
    };
    assert_eq!((stats.dir.as_str(), stats.scanned), ("sub", 2), "{stats:?}");

    // Moved in whole: inotify says nothing of what is inside, so only a walk finds it.
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(outside.path().join("moved/deep")).unwrap();
    std::fs::write(outside.path().join("moved/deep/b.md"), "b\n").unwrap();
    std::fs::rename(outside.path().join("moved"), f.vault.root().join("moved")).unwrap();
    let walked = f.wait(|e| matches!(e, Event::Reconciled(_)));
    let Some(Event::Reconciled(stats)) = walked else {
        panic!("no walk: {walked:?}");
    };
    assert_eq!(stats.dir, "moved", "{stats:?}");
    assert_eq!(
        f.vault.file_paths(false).unwrap(),
        ["moved/deep/b.md", "sub/a.md", "top.md"]
    );
}

/// A file written behind the index's back — over ssh, on a host — is in the index once the
/// writer says so, with no watcher to report it: unwatched, nothing else would.
#[test]
fn a_file_said_to_be_written_is_indexed_without_a_watcher() {
    let root = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_unwatched_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());

    std::fs::write(root.path().join("pasted.png"), "png").unwrap();
    vault.wrote("pasted.png").unwrap();
    assert_eq!(
        vault.resolve_link("pasted.png").unwrap().as_deref(),
        Some("pasted.png")
    );
    assert!(wait_for(&events, |e| matches!(e, Event::DirsChanged(_)), BUDGET).is_some());
    assert!(vault.wrote("../elsewhere.png").is_err());
}

/// A file an unwatched vault is told of while a walk runs is found once that walk is over, before
/// the walk asked for meanwhile, a phone's return to the app.
#[test]
fn a_file_heard_of_during_a_walk_waits_for_no_second_one() {
    let root = tempfile::tempdir().unwrap();
    for i in 0..1000 {
        std::fs::write(root.path().join(format!("n{i}.md")), "body").unwrap();
    }
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_unwatched_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    let writing = |e: &Event| matches!(e, Event::Progress(p) if p.phase == Phase::Index);
    assert!(wait_for(&events, writing, BUDGET).is_some());
    std::fs::create_dir(root.path().join("New")).unwrap();
    std::fs::write(root.path().join("New/shared.md"), "quokka").unwrap();
    vault.heard("New/shared.md").unwrap();
    vault.rescan().unwrap();
    assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
    let next = wait_for(
        &events,
        |e| {
            matches!(
                e,
                Event::DirsChanged(_) | Event::Progress(_) | Event::Reconciled(_)
            )
        },
        BUDGET,
    );
    let Some(Event::DirsChanged(dirs)) = next else {
        panic!("{next:?}");
    };
    assert_eq!(dirs, ["", "New"], "its folder is new too");
    assert_eq!(vault.search("quokka", 10, false).unwrap().len(), 1);
    assert!(wait_for(&events, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
}

/// Verify `.gitignore` saves within [`WALK_FLOOR`](super::WALK_FLOOR)
/// coalesce into a scan at its end, with later saves scanning immediately.
#[test]
fn saves_of_a_gitignore_inside_the_floor_are_one_walk() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    std::fs::create_dir(root_path.join("mlruns")).unwrap();
    std::fs::write(root_path.join("mlruns/run.md"), "run\n").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let db = cache.path().join("index.db");
    let (tx, rx) = channel();
    let (events, event_rx) = channel();
    // Unwatched: the saves below are the worker's only news, as `Vault::save` posts them.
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
    let save = |text: &str| {
        std::fs::write(root_path.join(".gitignore"), text).unwrap();
        tx.send(Msg::Update {
            rel: ".gitignore".to_string(),
            own: true,
        })
        .unwrap();
    };
    let walked = |within| wait_for(&event_rx, |e| matches!(e, Event::Reconciled(_)), within);

    // Far enough apart to wake the worker each, near enough for a stalled machine to have them all
    // inside the floor.
    for text in ["m", "mlr", "mlruns/\n"] {
        save(text);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(walked(BUDGET).is_some(), "the saves were never walked");
    let indexed = Index::open(&db).unwrap().file_paths(false).unwrap();
    assert!(
        !indexed.contains(&"mlruns/run.md".to_string()),
        "the walk read the last save: {indexed:?}"
    );

    let again = walked(super::WALK_FLOOR + Duration::from_secs(1));
    assert!(again.is_none(), "a walk for each save");
    save("# nothing\n");
    // Within the floor, as nothing that waits it out is.
    let after = walked(super::WALK_FLOOR);
    assert!(after.is_some(), "the save after the floor waited");
    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}

/// Verify watch-set changes retain pending debounced events, so `repos()`
/// refresh cannot discard a note edit waiting to be indexed.
#[test]
fn a_write_just_before_the_watch_set_changes_is_still_indexed() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    std::fs::create_dir_all(root_path.join(".git/refs/heads")).unwrap();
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

    std::fs::write(root_path.join("late.md"), "late\n").unwrap();
    tx.send(Msg::WatchGit(vec![root_path.join(".git")]))
        .unwrap();

    let indexed = || {
        Index::open(&db)
            .unwrap()
            .file_paths(false)
            .unwrap()
            .contains(&"late.md".to_string())
    };
    assert!(poll_until(indexed, BUDGET), "the write was lost");
    if std::env::var_os(STARVED).is_some() {
        let polled = |e: &Event| matches!(e, Event::Error(why) if why.contains("max_user_watches"));
        assert!(event_rx.try_iter().any(|e| polled(&e)), "not polled");
    }
    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}

/// Set where [`a_write_just_before_the_watch_budget_runs_out_is_still_indexed`] runs a test again.
const STARVED: &str = "ACCENT_TEST_STARVED";

/// The same where the new watches are more than inotify's budget has left, which turns the vault
/// over to polling: run again in a user namespace of its own whose budget the root takes up;
/// where none can be made (no `unshare`, user namespaces refused) there is nothing to run it in.
#[test]
fn a_write_just_before_the_watch_budget_runs_out_is_still_indexed() {
    let script = "echo 2 > /proc/sys/user/max_inotify_watches || exit 77; exec \"$0\" --exact \
        worker::tests::a_write_just_before_the_watch_set_changes_is_still_indexed";
    let ran = std::process::Command::new("unshare")
        .args(["-Ur", "sh", "-c", script])
        .arg(std::env::current_exe().unwrap())
        .env(STARVED, "1")
        .status();
    match ran.map(|s| s.code()) {
        Ok(Some(0)) => {}
        // What the test harness exits with when the test failed.
        Ok(Some(101)) => panic!("failed in its own user namespace"),
        other => eprintln!("no user namespace to spend the watch budget in ({other:?})"),
    }
}

/// Verify git events and exclusion replies are processed during the first
/// large scan, avoiding a blocked caller's remote deadline. Queue both
/// before the worker starts to ensure they arrive during scanning.
#[test]
fn the_inbox_is_read_between_the_batches_of_a_walk() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    std::fs::write(root_path.join("keep.txt"), "keep").unwrap();
    std::fs::create_dir(root_path.join("build")).unwrap();
    std::fs::write(root_path.join("build/out.txt"), "out").unwrap();
    let cache = tempfile::tempdir().unwrap();
    let db = cache.path().join("index.db");

    let (tx, rx) = channel();
    let (events, event_rx) = channel();
    let (reply, answer) = channel();
    tx.send(Msg::SetExcluded(vec!["build/".to_string()], reply))
        .unwrap();
    tx.send(Msg::Fs(VaultEvent::Git(root_path.join(".git"))))
        .unwrap();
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

    let first = wait_for(
        &event_rx,
        |e| matches!(e, Event::GitChanged(_) | Event::Reconciled(_)),
        BUDGET,
    );
    assert!(
        matches!(first, Some(Event::GitChanged(_))),
        "the git change waited for the walk: {first:?}"
    );
    assert!(
        matches!(answer.try_recv(), Ok(Ok(()))),
        "set_excluded waited for the walk"
    );

    // Written before the walk had added a row, so what left `build/out.txt` out is the set
    // being written again once the walk was over.
    assert!(wait_for(&event_rx, |e| matches!(e, Event::Reconciled(_)), BUDGET).is_some());
    assert_eq!(
        Index::open(&db).unwrap().file_paths(false).unwrap(),
        ["keep.txt"]
    );

    tx.send(Msg::Shutdown).unwrap();
    worker.join().unwrap();
}
