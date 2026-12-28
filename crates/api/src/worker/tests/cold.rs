//! What changes while a cold index's first walk runs.

use super::*;

/// A cold index's first walk of 3,000 notes in `sub`, opened and waited on until its first batch
/// is written, by when the walk has listed every folder and read the first notes (`sub/n0.md`
/// among them), with more to go.
fn mid_cold_walk() -> Fixture {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("sub")).unwrap();
    for i in 0..3000 {
        std::fs::write(root.path().join(format!("sub/n{i}.md")), "body").unwrap();
    }
    let cache = tempfile::tempdir().unwrap();
    let (vault, events) = crate::Vault::open_at(
        root.path(),
        &cache.path().join("index.db"),
        VaultConfig::default(),
    )
    .unwrap();
    let writing = |e: &Event| matches!(e, Event::Progress(p) if p.phase == Phase::Index);
    assert!(wait_for(&events, writing, COLD_WALK).is_some());
    Fixture {
        vault,
        events,
        root,
        _cache: cache,
    }
}

/// Whether `found` holds soon after [`mid_cold_walk`]'s walk has ended, which a loaded machine
/// takes far longer for than for the news after it.
fn found_after_the_walk(f: &Fixture, found: impl FnMut() -> bool) -> bool {
    let ended = |e: &Event| matches!(e, Event::Reconciled(_));
    assert!(wait_for(&f.events, ended, COLD_WALK).is_some());
    poll_until(found, BUDGET)
}

const COLD_WALK: Duration = Duration::from_secs(120);

/// A folder made inside a subfolder while a cold index's first walk runs, after the walk listed
/// that subfolder, is taken in once the walk ends, with the file made in it: the subfolder had
/// no watch yet. Real watcher events.
#[test]
fn a_folder_made_in_a_subfolder_during_a_cold_walk_is_taken_in() {
    let f = mid_cold_walk();
    f.write("sub/new/x.md", "x");
    let found = || {
        let paths = f.vault.file_paths(false).unwrap();
        paths.iter().any(|p| p == "sub/new/x.md")
    };
    assert!(
        found_after_the_walk(&f, found),
        "the folder made during the walk was missed"
    );
}

/// And a note the walk had read, written in place meanwhile (no rename), which moves its folder's
/// ctime not at all, is read again once the walk ends.
#[test]
fn a_note_written_in_place_during_a_cold_walk_is_read_again() {
    let f = mid_cold_walk();
    f.write("sub/n0.md", "quokka census\n");
    let found = || !f.vault.search("quokka", 10, false).unwrap().is_empty();
    assert!(
        found_after_the_walk(&f, found),
        "the note written during the walk kept its old row"
    );
}
