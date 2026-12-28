//! What a file's tab shows while the comparison asked of it is on its way (DESIGN.md, Loading).

use super::*;
use crate::bench::{FAIL_GIT_READ, SLOW_READ_MS};
use std::sync::atomic::Ordering::Relaxed;

/// `ACCENT_BENCH_COMPARE=waiting:first` then `waiting:back` on one scratch state, on the repository
/// `drill_compare_waiting` makes, each read held 800 ms. `first` prints what the tab of a changed
/// file goes through as its Git row is clicked, `blank`, `loading`, `file`, `compare`, `merge` or
/// `failed`: open behind another tab, in front, and compared already; its row outgrown, and its
/// read failing, both of which give the file back with its caret, its scroll and an edit as they
/// were; one clicked past, or renamed; one whose own read is still under way; a merge, a notebook, Compare with
/// Disk, and a quick host. `back`: a comparison the session restores. `loose`, on
/// `--terminal <repository>`: rows clicked in a window without a vault, whose Git pane follows its
/// shell, and whether the pane still lists the changes beside the comparison and beside a file.
pub(in crate::bench) fn bench_compare_waiting(app: &Rc<App>, step: &str) {
    app.show_pane("git");
    let (app, step) = (app.clone(), step.to_string());
    glib::spawn_future_local(async move {
        if step == "back" {
            println!(
                "bench compare_waiting back {:?}",
                seen(&app, "long.md").await
            );
            return bench_quit(&app);
        }
        let rows = || app.git.get().is_some_and(|git| git.changes_rows() > 5);
        until_every("compare_waiting", "changes", 30_000, 100, First::Look, rows).await;
        let quiet = || bench_toast(&app).is_none();
        until_every("compare_waiting", "toast", 8000, 100, First::Look, quiet).await;
        let click = |rel: &str| {
            let git = app.git.get().expect("has a repository");
            if git.activate_change(rel).is_none() {
                println!("bench compare_waiting no_row {rel}");
            }
        };
        let front = async |rel: &str| {
            app.open_path(rel);
            until_every("compare_waiting", rel, 5000, 10, First::Look, || {
                app.tab_for(rel).is_some()
            })
            .await;
            wait(300).await;
        };
        let print = |case: &str, seen: Vec<&str>| println!("bench compare_waiting {case} {seen:?}");
        if step == "loose" {
            let root = std::env::args().next_back().expect("names the repository");
            SLOW_READ_MS.store(800, Relaxed);
            click("long.md");
            print("loose", seen(&app, &format!("{root}/long.md")).await);
            print(
                "loose_listed",
                vec![if rows() { "changes" } else { "nothing" }],
            );
            app.open_path(&format!("{root}/plain.md"));
            wait(1000).await;
            print(
                "loose_file",
                vec![if rows() { "changes" } else { "nothing" }],
            );
            return bench_quit(&app);
        }

        front("long.md").await;
        front("plain.md").await;
        SLOW_READ_MS.store(800, Relaxed);
        click("long.md");
        print("behind", seen(&app, "long.md").await);
        click("long.md");
        print("again", seen(&app, "long.md").await);
        let Some(tab) = app.tab_for("long.md") else {
            println!("bench compare_waiting no_tab");
            return bench_quit(&app);
        };
        tab.leave_compare();
        click("long.md");
        print("front", seen(&app, "long.md").await);

        // An edit no save has taken yet, the caret in the middle and the view scrolled off it.
        SLOW_READ_MS.store(0, Relaxed);
        front("staged.md").await;
        let tab = app.tab_for("staged.md").expect("is open");
        let root = app.root();
        let staged = std::process::Command::new("git")
            .args(["add", "staged.md"])
            .current_dir(root)
            .status();
        assert!(staged.is_ok_and(|status| status.success()), "stages");
        SLOW_READ_MS.store(800, Relaxed);
        for case in ["outgrown", "failed"] {
            let rel = match case {
                "failed" => "long.md",
                _ => "staged.md",
            };
            let tab = match case {
                "failed" => {
                    front(rel).await;
                    let tab = app.tab_for(rel).expect("is open");
                    tab.leave_compare();
                    tab
                }
                _ => tab.clone(),
            };
            wait(300).await;
            let middle = tab.buffer.iter_at_line(40).expect("is long");
            tab.buffer.place_cursor(&middle);
            tab.view.grab_focus();
            wait(100).await;
            let adj = tab.view.vadjustment().expect("scrolls");
            adj.set_value(adj.upper() / 3.0);
            wait(300).await;
            let state = || (tab.buffer.cursor_position(), adj.value(), tab.text());
            let (before, said) = (state(), app.toasted.get());
            FAIL_GIT_READ.store(case == "failed", Relaxed);
            click(rel);
            print(case, seen(&app, rel).await);
            let after = state();
            println!(
                "bench compare_waiting {case} caret={} scroll={} text={} toasts={} keyboard={}",
                before.0 == after.0,
                before.1 == after.1,
                before.2 == after.2,
                app.toasted.get() - said,
                tab.view.has_focus()
            );
        }

        // Clicked past before its comparison came: the last one alone has it.
        click("long.md");
        wait(300).await;
        click("other.md");
        print("last", seen(&app, "other.md").await);
        print("past", vec![shows(&app, "long.md")]);

        // Renamed before its comparison came, which is of the old name.
        let tab = app.tab_for("other.md").expect("is open");
        tab.leave_compare();
        click("other.md");
        wait(300).await;
        tab.retarget(&app.root(), "moved.md");
        print("renamed", seen(&app, "moved.md").await);
        tab.retarget(&app.root(), "other.md");

        // Its own read is under way as its row is clicked, and lands first.
        app.open_path("reading.md");
        wait(400).await;
        click("reading.md");
        print("reading", seen(&app, "reading.md").await);

        SLOW_READ_MS.store(0, Relaxed);
        front("conflict.md").await;
        front("plain.md").await;
        SLOW_READ_MS.store(800, Relaxed);
        click("conflict.md");
        print("merge", seen(&app, "conflict.md").await);
        click("nb.ipynb");
        let said = app.toasted.get();
        print("notebook", seen(&app, "diff:worktree:nb.ipynb").await);
        println!(
            "bench compare_waiting notebook toasts={}",
            app.toasted.get() - said
        );

        front("long.md").await;
        app.compare_with_disk(&app.tab_for("long.md").expect("is open"));
        print("disk", seen(&app, "long.md").await);

        SLOW_READ_MS.store(0, Relaxed);
        front("other.md").await;
        app.tab_for("other.md").expect("is open").leave_compare();
        front("long.md").await;
        click("other.md");
        let quick = seen(&app, "other.md").await;
        println!(
            "bench compare_waiting quick {:?} loading={}",
            quick.last(),
            quick.contains(&"loading")
        );
        // Left compared and in front, for `back`.
        app.tab_for("long.md").expect("is open").leave_compare();
        click("long.md");
        seen(&app, "long.md").await;
        app.save_session();
        bench_quit(&app);
    });
}

pub(super) async fn wait(ms: u64) {
    glib::timeout_future(Duration::from_millis(ms)).await
}

/// What `rel`'s tab shows: its loading page, or its document, compared or not.
pub(super) fn shows(app: &Rc<App>, rel: &str) -> &'static str {
    let Some(doc) = app.doc_for(rel) else {
        return "none";
    };
    let stack = doc.page().child().downcast::<gtk::Stack>().ok();
    match stack
        .and_then(|stack| stack.visible_child_name())
        .as_deref()
    {
        Some("blank") => "blank",
        Some("loading") => "loading",
        Some("failed") => "failed",
        _ if matches!(doc, Doc::Diff(_)) => "compare",
        _ if matches!(doc, Doc::Notebook(_)) => "notebook",
        _ => match doc.tab() {
            Some(tab) if tab.comparison().is_some() => "compare",
            Some(tab) if tab.merging().is_some() => "merge",
            _ => "file",
        },
    }
}

/// What `rel`'s tab shows in turn once it is there, until a comparison has been up for half a
/// second or nothing has changed for longer than the reads are held.
async fn seen(app: &Rc<App>, rel: &str) -> Vec<&'static str> {
    let (mut seen, mut last) = (Vec::new(), Instant::now());
    let done = |shows: Option<&&str>| match shows {
        Some(&"compare" | &"merge") => Duration::from_millis(500),
        _ => Duration::from_millis(2500),
    };
    while last.elapsed() < done(seen.last()) {
        let now = shows(app, rel);
        if now != "none" && seen.last() != Some(&now) {
            seen.push(now);
            last = Instant::now();
        }
        wait(5).await;
    }
    seen
}
