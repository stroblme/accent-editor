//! Drill the comparison of a file whose own tab holds no text to compare in, a notebook above all.

use super::waiting::{shows, wait};
use super::*;
use crate::bench::{SLOW_READ_MS, SLOW_WRITE_MS};
use std::sync::atomic::Ordering::Relaxed;

/// How long a step may take on a loaded machine.
const WAIT: u64 = 30_000;

/// `ACCENT_BENCH_COMPARE=notebook:first` then `notebook:back` on one scratch state, on the
/// repository `drill_compare_notebook` makes. `first` prints what is in front as a changed file's
/// Git row is clicked, the tabs it leaves open and what it said: a notebook, a marimo one, a plain
/// program and an SVG, closed, open as what they are and open as text; a notebook with a cell not
/// saved yet, whose comparison takes it in once it is; one with nothing left to compare; and one
/// left unmerged. `back`: the comparisons the session restores.
pub(in crate::bench) fn bench_compare_notebook(app: &Rc<App>, step: &str) {
    app.show_pane("git");
    let (app, back) = (app.clone(), step == "back");
    glib::spawn_future_local(async move {
        let print = |case: &str, what: &str| println!("bench compare_notebook {case} {what}");
        if back {
            let filled =
                |key: &str| matches!(app.doc_for(key), Some(Doc::Diff(tab)) if tab.filled());
            let both = || filled("diff:worktree:nb.ipynb") && filled("diff:worktree:app.py");
            until("compare_notebook", "restore", WAIT, both).await;
            print("back", &tabs(&app));
            return bench_quit(&app);
        }
        let rows = || app.git.get().is_some_and(|git| git.changes_rows() > 5);
        until_every(
            "compare_notebook",
            "changes",
            30_000,
            100,
            First::Look,
            rows,
        )
        .await;
        let click = |rel: &str| {
            let git = app.git.get().expect("has a repository");
            if git.activate_change(rel).is_none() {
                println!("bench compare_notebook no_row {rel}");
            }
        };
        let clicked = async |case: &str, rel: &str| {
            let toasts = app.toasted.get();
            SLOW_READ_MS.store(800, Relaxed);
            click(rel);
            let seen = fronts(&app).await;
            SLOW_READ_MS.store(0, Relaxed);
            let said = bench_toast(&app).filter(|_| app.toasted.get() > toasts);
            print(case, &format!("{rel} {seen:?} said={said:?}"));
            print(case, &format!("{rel} {}", tabs(&app)));
        };
        let open = async |rel: &str, as_text: bool| {
            app.open_path(rel);
            let there = || {
                app.doc_for(rel)
                    .is_some_and(|d| !matches!(d, Doc::Loading(_)))
            };
            until("compare_notebook", rel, WAIT, there).await;
            if as_text {
                app.open_other_way();
                until("compare_notebook", rel, WAIT, || app.tab_for(rel).is_some()).await;
            }
            wait(300).await;
        };
        let close = async || {
            for doc in app.docs() {
                app.close_page(doc.page());
            }
            wait(300).await;
        };
        let diff = |rel: &str| match app.doc_for(&format!("diff:worktree:{rel}")) {
            Some(Doc::Diff(tab)) => Some(tab),
            _ => None,
        };

        let files = ["nb.ipynb", "app.py", "plain.py", "logo.svg"];
        for rel in files {
            clicked("closed", rel).await;
            close().await;
        }
        for (case, as_text) in [("open", false), ("as_text", true)] {
            for rel in files
                .into_iter()
                .filter(|rel| !as_text || *rel != "plain.py")
            {
                open(rel, as_text).await;
                open("note.md", false).await;
                clicked(case, rel).await;
                close().await;
            }
        }

        // Its comparison is of the file on disk, and takes the cell in once it is saved.
        open("nb.ipynb", false).await;
        let Some(Doc::Notebook(nb)) = app.doc_for("nb.ipynb") else {
            print("unsaved", "no notebook");
            return bench_quit(&app);
        };
        SLOW_WRITE_MS.store(3000, Relaxed);
        nb.bench_type(0, "typed ");
        click("nb.ipynb");
        let there = || diff("nb.ipynb").is_some_and(|tab| tab.filled());
        until("compare_notebook", "unsaved", WAIT, there).await;
        let Some(tab) = diff("nb.ipynb").filter(|tab| tab.filled()) else {
            print("unsaved", "no comparison");
            return bench_quit(&app);
        };
        let right = || {
            let buffer = tab.views()[1].buffer();
            let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), true);
            text.contains("typed")
        };
        print(
            "unsaved",
            &format!("title={:?} typed={}", tab.page.title(), right()),
        );
        if let Some(changes) = tab.changes_toggle() {
            changes.emit_clicked();
        }
        let cells = || {
            tab.notebook()
                .map(|nb| (nb.bench_source(0), nb.rewritable()))
        };
        print("alone", &format!("{:?}", cells()));
        until("compare_notebook", "saved", WAIT, right).await;
        SLOW_WRITE_MS.store(0, Relaxed);
        wait(300).await;
        print("saved", &format!("typed={} alone={:?}", right(), cells()));
        close().await;

        let root = app.root().to_string_lossy().into_owned();
        let root = Path::new(root.trim_start_matches("ssh://box"));
        // Staged from outside since the row was drawn.
        let staged = std::process::Command::new("git")
            .args(["add", "stale.ipynb"])
            .current_dir(root)
            .status();
        assert!(staged.is_ok_and(|status| status.success()), "stages");
        clicked("outgrown", "stale.ipynb").await;
        close().await;
        // A marimo notebook that is a plain program once its comparison was read, and one again.
        let marimo = std::fs::read_to_string(root.join("app.py")).expect("reads");
        for (case, text) in [
            ("marimo", marimo.as_str()),
            ("plain", "x = 3\n"),
            ("marimo", &marimo),
        ] {
            std::fs::write(root.join("app.py"), text).expect("writes");
            wait(300).await;
            clicked(case, "app.py").await;
            close().await;
        }
        // Git's markers leave no notebook to read, one side taken whole does.
        for rel in ["merge.ipynb", "ours.ipynb", "merge.py"] {
            clicked("unmerged", rel).await;
            close().await;
            open(rel, false).await;
            clicked("unmerged_open", rel).await;
            close().await;
        }

        // Kept, for `back`.
        for rel in ["nb.ipynb", "app.py"] {
            clicked("kept", rel).await;
            if let Some(tab) = diff(rel) {
                app.pane().keep(&tab.page);
            }
        }
        app.save_session();
        bench_quit(&app);
    });
}

/// Every open tab in its order, by its key and what it shows.
fn tabs(app: &Rc<App>) -> String {
    let tabs = app.docs().into_iter().map(|doc| {
        let key = doc.key();
        let title = matches!(doc, Doc::Diff(_)).then(|| format!(" {:?}", doc.page().title()));
        format!("{key}={}{}", shows(app, &key), title.unwrap_or_default())
    });
    format!("[{}]", tabs.collect::<Vec<_>>().join(", "))
}

/// What is in front in turn, by its key and what it shows, until nothing is on its loading page
/// and that has been so for well longer than a read is held, whose toast may be the only answer.
async fn fronts(app: &Rc<App>) -> Vec<String> {
    let (mut seen, start, mut last) = (Vec::new(), Instant::now(), Instant::now());
    while last.elapsed() < Duration::from_millis(1600) && start.elapsed() < Duration::from_secs(30)
    {
        if let Some(doc) = app.active_doc() {
            let shows = shows(app, &doc.key());
            let now = Some(format!("{} {shows}", doc.key()));
            if seen.last() != now.as_ref() || matches!(shows, "blank" | "loading") {
                last = Instant::now();
            }
            seen.extend(now.filter(|now| seen.last() != Some(now)));
        }
        wait(5).await;
    }
    seen
}
