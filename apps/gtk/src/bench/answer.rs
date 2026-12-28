//! Probe save-conflict choices after external changes under unsaved note edits, and a
//! notebook's and a diagram's saves and reloads on a slow host.

use super::*;
use crate::debug::breakpoints;
use crate::diagram::DiagramTab;
use crate::notebook::NotebookTab;
use crate::save::SavesModel;
use pdf::online;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// How long a diagram's or a notebook's reload holds what it read before answering, and a save
/// its write before writing, as a slow host's round trips would: set by `ACCENT_BENCH_ANSWER=doc:`
/// for the case it probes.
pub(crate) static SLOW_RELOAD_MS: AtomicU64 = AtomicU64::new(0);
pub(crate) static SLOW_WRITE_MS: AtomicU64 = AtomicU64::new(0);
/// Whether a save's write fails as one over a dropped link does, before it reaches the disk: set
/// by `ACCENT_BENCH_ANSWER=doc:` for its `offline` case, there being no host to disconnect.
pub(crate) static OFFLINE_WRITE: AtomicBool = AtomicBool::new(false);
/// Whether a save's write is refused as a folder that may not be written refuses it: set by
/// `ACCENT_BENCH_ANSWER=doc:` for its `failed`, `close` and `quit` cases. A folder made read only
/// refuses a user, but root writes through it, and CI's container runs the drills as root.
pub(crate) static REFUSED_WRITE: AtomicBool = AtomicBool::new(false);

/// Wait as long as `slow` says, on the worker it is called from.
pub(crate) fn hold(slow: &AtomicU64) {
    let ms = slow.load(Ordering::Relaxed);
    if ms > 0 {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// `ACCENT_BENCH_ANSWER=<rel_note>` probes Overwrite, Keep Mine and saving after disk
/// deletion. After initial indexing, externally change the file (on the host if
/// remote) and type into the tab, then answer on a slow host (`SLOW_WRITE_MS`) and type
/// again while the answer is written. Report main-loop blocking, time to become clean,
/// final line, which is what was typed during the write once the save after it lands,
/// and remaining banner. `again` changes the file a second time while Overwrite is asked,
/// which keeps that change and the banner, `reborn` makes a file where the deleted one was
/// while its Save is written, which keeps that file and asks as a change on disk, and `gone`, for
/// a note in a folder, deletes the folder with it, which its Save makes again. Writes files; use
/// a scratch vault.
pub(super) fn bench_answer(app: &Rc<App>, rel: &str) {
    let (app, rel) = (app.clone(), rel.to_string());
    glib::spawn_future_local(async move {
        online(&app).await;
        // Past the first walk, whose traffic a host answers a save behind.
        until("answer", "reconciled", 60_000, || app.reconciled.get()).await;
        let Some(vault) = app.vault().cloned() else {
            return bench_quit(&app);
        };
        let Some(tab) = opened_tab(&app, "answer", &rel, 10_000).await else {
            println!("bench answer no_tab {rel}");
            return bench_quit(&app);
        };
        tab.set_text("answer drill\n");
        if let Err(e) = app.write_tab(&tab, None) {
            println!("bench answer write_failed {e}");
            return bench_quit(&app);
        }
        for case in [
            "overwrite",
            "keep_mine",
            "restore",
            "again",
            "reborn",
            "gone",
        ] {
            // A note at the root has the vault for its folder.
            if case == "gone" && !rel.contains('/') {
                continue;
            }
            let script = match case {
                "restore" | "reborn" => "rm -f {}".to_string(),
                "gone" => "rm -rf \"$(dirname {})\"".to_string(),
                _ => format!("printf '{case} theirs\\n' > {{}}"),
            };
            // Typed first: a clean tab closes with its file, and takes a write to it at once.
            let typed = format!("{case} mine\n");
            let deletes = matches!(case, "restore" | "reborn" | "gone");
            tab.buffer.insert(&mut tab.buffer.end_iter(), &typed);
            let changed = crate::work::off_thread("bench", {
                let (vault, rel) = (vault.clone(), rel.clone());
                move || behind(&vault, &rel, &script)
            })
            .await;
            let wanted = match deletes {
                true => Alert::Restore,
                false => Alert::Compare,
            };
            let alerted = || tab.alert() == Some(wanted);
            if until("answer", &format!("{case} alert"), 5000, alerted)
                .await
                .is_none()
            {
                println!(
                    "bench answer {case} no_alert changed={changed:?} open={} alert={:?} \
                     modified={} disk_changed={} flight={}",
                    app.doc_for(&rel).is_some(),
                    tab.alert(),
                    tab.save.modified.get(),
                    tab.save.disk_changed.get(),
                    tab.save.flight.borrow().is_some()
                );
                return bench_quit(&app);
            }
            SLOW_WRITE_MS.store(1500, Ordering::Relaxed);
            let held = match case {
                "overwrite" | "again" => {
                    app.save_tab(&tab, true);
                    let Some(dialog) = asked(&app, None).await else {
                        println!("bench answer {case} no_dialog");
                        return bench_quit(&app);
                    };
                    // A second change on disk while the question waits, which the answer was
                    // not about: the write is refused and the file keeps it.
                    if case == "again" {
                        let script = "printf 'again theirs later\\n' > {}";
                        crate::work::off_thread("bench", {
                            let (vault, rel) = (vault.clone(), rel.clone());
                            move || behind(&vault, &rel, script)
                        })
                        .await;
                    }
                    let t = Instant::now();
                    dialog.emit_by_name::<()>("response", &[&"overwrite"]);
                    let held = ms_since(t);
                    dialog.close();
                    held
                }
                "keep_mine" => {
                    app.answer_banner(&tab);
                    let button = until("answer", "keep mine", 5000, || {
                        find_widget(app.window.upcast_ref(), &|w| {
                            w.downcast_ref::<gtk::Button>()
                                .is_some_and(|b| b.label().as_deref() == Some("Keep Mine"))
                        })
                        .and_downcast::<gtk::Button>()
                    });
                    let Some(button) = button.await else {
                        println!("bench answer keep_mine no_button");
                        return bench_quit(&app);
                    };
                    let t = Instant::now();
                    button.emit_clicked();
                    ms_since(t)
                }
                _ => {
                    let t = Instant::now();
                    app.answer_banner(&tab);
                    let held = ms_since(t);
                    // A file made at the name while the Save is written: the write lands only
                    // where nothing is, so it is refused and the file keeps what it holds.
                    if case == "reborn" {
                        let script = "printf 'reborn theirs\\n' > {}";
                        crate::work::off_thread("bench", {
                            let (vault, rel) = (vault.clone(), rel.clone());
                            move || behind(&vault, &rel, script)
                        })
                        .await;
                    }
                    held
                }
            };
            tab.buffer
                .insert(&mut tab.buffer.end_iter(), &format!("{case} during\n"));
            let t = Instant::now();
            while tab.save.modified.get() && t.elapsed() < Duration::from_secs(8) {
                glib::timeout_future(Duration::from_millis(5)).await;
            }
            let clean = ms_since(t);
            SLOW_WRITE_MS.store(0, Ordering::Relaxed);
            let read = crate::work::off_thread("bench", {
                let (vault, rel) = (vault.clone(), rel.clone());
                move || vault.read(&rel).map(|(text, _)| text)
            })
            .await
            .and_then(Result::ok)
            .unwrap_or_default();
            println!(
                "bench answer {case} held_ms={held:.1} clean_ms={clean:.0} modified={} file_last={:?} alert={:?}",
                tab.save.modified.get(),
                read.lines().last().unwrap_or_default(),
                tab.alert()
            );
        }
        bench_quit(&app);
    });
}

/// `ACCENT_BENCH_ANSWER=same:<rel>` tests unchanged bytes with changed etags: touch,
/// rename replacement, in-place rewrite, watcher-before-typing and Save-before-watcher.
/// Also test real changes and typing while a reload is pending (`changed`, `racing`).
/// After autosave, print dirty/dialog/banner state and file/buffer text; only real
/// changes may raise banners, and typed text must survive. Use a scratch vault.
pub(super) fn bench_answer_same(app: &Rc<App>, rel: &str) {
    scratch_only(app, "ACCENT_BENCH_ANSWER");
    let (app, rel) = (app.clone(), rel.to_string());
    glib::spawn_future_local(async move {
        until("answer same", "reconciled", 60_000, || app.reconciled.get()).await;
        let Some(vault) = app.vault().cloned() else {
            return bench_quit(&app);
        };
        for case in [
            "none", "touch", "copy", "inplace", "late", "save", "changed", "racing",
        ] {
            let Some(tab) = opened_tab(&app, "answer same", &rel, 2000).await else {
                println!("bench answer same {case} no_tab");
                return bench_quit(&app);
            };
            let script = match case {
                "none" => None,
                "touch" | "late" | "save" => Some("touch {}"),
                "copy" => Some("cp {} {}.same && mv {}.same {}"),
                "inplace" => Some("cp {} {}.same && cat {}.same > {} && rm {}.same"),
                _ => Some("printf 'changed theirs\\n' >> {}"),
            };
            let typed = format!("{case} mine\n");
            let type_mine = || tab.buffer.insert(&mut tab.buffer.end_iter(), &typed);
            // Before the change, which a clean tab takes at once.
            if case == "changed" {
                type_mine();
            }
            if let Some(script) = script {
                crate::work::off_thread("bench", {
                    let (vault, rel) = (vault.clone(), rel.clone());
                    move || behind(&vault, &rel, script)
                })
                .await;
            }
            // The watcher's news lands while the tab is still clean.
            if case == "late" {
                glib::timeout_future(Duration::from_millis(1500)).await;
            }
            let opened_dirty = tab.save.modified.get() && case != "changed";
            // The read a watcher's news starts, still out when the key lands.
            if case == "racing" {
                app.refresh_tab(&tab);
            }
            if case != "changed" {
                type_mine();
            }
            if case == "save" {
                app.save_tab(&tab, true);
            }
            glib::timeout_future(Duration::from_millis(2500)).await;
            let dialog = app.window.visible_dialog();
            let read = crate::work::off_thread("bench", {
                let (vault, rel) = (vault.clone(), rel.clone());
                move || vault.read(&rel).map(|(text, _)| text)
            })
            .await
            .and_then(Result::ok)
            .unwrap_or_default();
            println!(
                "bench answer same {case} opened_dirty={opened_dirty} alert={:?} dialog={} \
                 modified={} file_last={:?} kept={}",
                tab.alert(),
                dialog.is_some(),
                tab.save.modified.get(),
                read.lines().last().unwrap_or_default(),
                tab.text().contains(&typed),
            );
            if let Some(dialog) = dialog {
                dialog.close();
            }
            tab.discard();
            app.close_page(&tab.page);
            glib::timeout_future(Duration::from_millis(300)).await;
        }
        bench_quit(&app);
    });
}

/// `ACCENT_BENCH_ANSWER=reload:<rel_note>` writes the note from outside while its tab holds no
/// edits, and counts the times its text is read into the tab: none for a save of its own (`own`)
/// and for the bytes it holds (`same`), and one for a write in place, a rename over it, and a
/// program that stops halfway for a second (`paused`), whose half is never shown. The time to the
/// text is on a `reload_ms` line of its own. Then, with a caret, a selection, a second caret,
/// a folded section and the page scrolled, it changes the lines around each and says where they
/// are (`stays`), and where three breakpoints, the paused line's arrow and the Breakpoints rows are
/// (`marks`), last once a line is taken out by hand (`typed`), and whether an Edit Breakpoint editor
/// is still open as its breakpoint's line moves or goes, and what Enter in it sets (`edit`). The
/// same again in a note long enough to be read again on a worker (`long`), with what its frames
/// show meanwhile (`frames`), where a key typed meanwhile goes (`during`), and what a second write
/// and a jump meanwhile leave (`jumped`). Writes the file; use a scratch vault.
pub(super) fn bench_answer_reload(app: &Rc<App>, rel: &str) {
    scratch_only(app, "ACCENT_BENCH_ANSWER");
    let (app, rel) = (app.clone(), rel.to_string());
    glib::spawn_future_local(async move {
        until("reload", "reconciled", 60_000, || app.reconciled.get()).await;
        let Some(tab) = opened_tab(&app, "reload", &rel, 5000).await else {
            return bench_quit(&app);
        };
        // The watch on its folder is asked for on a worker.
        glib::timeout_future(Duration::from_millis(500)).await;
        for case in ["own", "same", "in_place", "renamed", "paused"] {
            let text = match case {
                "same" => tab.text(),
                _ => format!("{case}\n\n{}", tab.text()),
            };
            if case == "own" {
                tab.buffer.insert(&mut tab.buffer.start_iter(), "own\n\n");
                app.save_tab(&tab, true);
            }
            let read = tab.save.edits.get();
            let mut half = false;
            let mut t = Instant::now();
            match case {
                "own" => {}
                "renamed" => {
                    let beside = tab.path().with_extension("new");
                    std::fs::write(&beside, &text).expect("the note's folder");
                    std::fs::rename(&beside, tab.path()).expect("the note");
                }
                "paused" => {
                    use std::io::Write as _;
                    let mut writer = std::fs::File::create(tab.path()).expect("the note");
                    writer.write_all(&text.as_bytes()[..4]).expect("the note");
                    glib::timeout_future(Duration::from_millis(1000)).await;
                    half = tab.save.edits.get() != read;
                    writer.write_all(&text.as_bytes()[4..]).expect("the note");
                    t = Instant::now();
                }
                _ => std::fs::write(tab.path(), &text).expect("the note"),
            }
            let reads = || tab.save.edits.get() - read;
            if !matches!(case, "own" | "same") {
                let shown = || reads() > 0;
                until_every("reload", case, 10_000, 1, First::Look, shown).await;
                println!("bench reload_ms {case} {:.1}", ms_since(t));
            }
            // Past the watcher's own news of it, and the index's.
            glib::timeout_future(Duration::from_millis(1500)).await;
            println!(
                "bench reload {case} reads={} shown={} half={half} modified={} alert={:?}",
                reads(),
                tab.text() == text,
                tab.save.modified.get(),
                tab.alert(),
            );
        }
        reader_stays(&app, &tab, "reload", "").await;
        let long: String = (1..3000)
            .map(|n| match n % 10 {
                // Taller once it is styled, above the page in idle time.
                5 => format!("## Part {n} of **many**\n"),
                _ => format!("- item {n} of **many** with `code` and a [[link]]\n"),
            })
            .collect();
        reread(&tab, &long).await;
        reader_stays(&app, &tab, "reload long", &long).await;
        // In its middle, and with next to nothing below what is on show.
        for at in [1500, 2982] {
            frames(&tab, &long, at).await;
        }
        for after in [0, 30, 60, 90, 120, 200] {
            during(&app, &tab, &long, after).await;
        }
        jumped(&tab, &long).await;
        bench_quit(&app);
    });
}

/// `text` written from outside and put into `tab`, all of its idle work done.
async fn reread(tab: &Tab, text: &str) {
    // What a step before typed is nothing to merge into.
    tab.discard();
    std::fs::write(tab.path(), text).expect("the note");
    let read = || tab.text() == text && !crate::highlight::busy(&tab.buffer);
    until("reload", "the long note", 20_000, read).await;
    glib::timeout_future(Duration::from_millis(1500)).await;
}

/// Each frame of a long note scrolled to the line `at` as every second line of it changes outside:
/// the lines on show are all the old ones or all the new ones, each with its tags on.
async fn frames(tab: &Rc<Tab>, long: &str, at: i32) {
    reread(tab, long).await;
    let top = tab.buffer.iter_at_line(at).expect("a line of the note");
    let scroll = tab.view.vadjustment().expect("a scrolled view");
    scroll.set_value(f64::from(tab.view.line_yrange(&top).0));
    glib::timeout_future(Duration::from_millis(500)).await;
    let new: String = (long.split_inclusive('\n').enumerate())
        .map(|(n, line)| match n % 2 {
            0 => line.replace("many", "very many"),
            _ => line.to_string(),
        })
        .collect();
    let seen: Rc<RefCell<Vec<String>>> = Rc::default();
    let watch = tab.view.add_tick_callback({
        let (tab, seen, new) = (tab.clone(), seen.clone(), new.clone());
        let lines = [long, &new].map(|text| text.split('\n').map(str::to_string));
        let lines = lines.map(Iterator::collect::<Vec<_>>);
        move |view, _| {
            let rect = view.visible_rect();
            let [first, last] = [rect.y(), rect.y() + rect.height()].map(|y| view.line_at_y(y).0);
            let strong = tab.buffer.tag_table().lookup("strong").expect("the tag");
            let (mut is, mut plain) = ([true, true], 0);
            for line in first.line()..=last.line() {
                let start = tab.buffer.iter_at_line(line).expect("a line on show");
                let text =
                    tab.buffer
                        .text(&start, &crate::editor::line_end(&tab.buffer, line), true);
                for (is, lines) in is.iter_mut().zip(&lines) {
                    *is &= lines.get(line as usize).is_some_and(|line| *line == text);
                }
                let Some(many) = text.find("many") else {
                    continue;
                };
                let mut bold = start;
                bold.forward_chars(many as i32);
                let hangs = |tag: &gtk::TextTag| {
                    tag.name()
                        .is_some_and(|n| n.starts_with("wrap") || n == "h2")
                };
                plain += i32::from(!bold.has_tag(&strong) || !start.tags().iter().any(hangs));
            }
            let text = match is {
                [true, false] => "old",
                [false, true] => "new",
                _ => "mixed",
            };
            let frame = format!("{text} from {} plain={plain}", first.line());
            if seen.borrow().last() != Some(&frame) {
                seen.borrow_mut().push(frame);
            }
            glib::ControlFlow::Continue
        }
    });
    reread(tab, &new).await;
    watch.remove();
    println!(
        "bench reload long frames {:?} mismatched={:?}",
        seen.borrow(),
        crate::highlight::mismatches(&tab.buffer, accent_core::note::Syntax::Markdown),
    );
}

/// Until the news of a long note's write has its reload begin.
async fn reloading(tab: &Tab) {
    until_every("reload", "a reload", 10_000, 1, First::Look, || {
        tab.reloading()
    })
    .await;
}

/// A long note written twice over from outside, the second time as the first is on its way in, and
/// scrolled far off meanwhile: the last text is in, at the line scrolled to.
async fn jumped(tab: &Rc<Tab>, long: &str) {
    reread(tab, long).await;
    let (once, twice) = (
        long.replace("0 of", "0 out of"),
        long.replace("1 of", "1 out of"),
    );
    std::fs::write(tab.path(), once).expect("the note");
    reloading(tab).await;
    let far = tab.buffer.iter_at_line(2500).expect("a line of the note");
    let scroll = tab.view.vadjustment().expect("a scrolled view");
    scroll.set_value(f64::from(tab.view.line_yrange(&far).0));
    std::fs::write(tab.path(), &twice).expect("the note");
    until("reload", "the last text", 20_000, || tab.text() == twice).await;
    until("reload", "its styling", 20_000, || {
        !crate::highlight::busy(&tab.buffer)
    })
    .await;
    glib::timeout_future(Duration::from_millis(500)).await;
    println!(
        "bench reload long jumped top={} mismatched={:?}",
        tab.view.line_at_y(scroll.value() as i32).0.line(),
        crate::highlight::mismatches(&tab.buffer, accent_core::note::Syntax::Markdown),
    );
}

/// A key typed `after` ms into the reload of a long note whose every second line changes but the
/// caret's: it is in the text beside what changed outside, whether it came before that or after.
async fn during(app: &Rc<App>, tab: &Rc<Tab>, long: &str, after: u64) {
    reread(tab, &format!("typed here\n\n\n{long}")).await;
    let changed = long.replace("0 of", "0 out of");
    let line = tab.buffer.iter_at_line(0).map(|at| {
        let mut at = at;
        at.forward_to_line_end();
        at
    });
    tab.buffer.place_cursor(&line.expect("the first line"));
    std::fs::write(tab.path(), format!("typed here\n\n\n{changed}")).expect("the note");
    reloading(tab).await;
    glib::timeout_future(Duration::from_millis(after)).await;
    tab.buffer.insert_interactive_at_cursor("!", true);
    let both = format!("typed here!\n\n\n{changed}");
    until("reload", "the typed key", 10_000, || tab.text() == both).await;
    println!(
        "bench reload long during both={} alert={:?} clean={}",
        tab.text() == both,
        tab.alert(),
        until("reload", "the save", 10_000, || !tab.save.modified.get())
            .await
            .is_some(),
    );
    app.sync_status();
}

/// What [`bench_answer_reload`] reads into a tab somebody is reading, or `drill` `merge` into one
/// with an edit not saved yet, which Undo then takes back out. The note ends with `more`.
pub(super) async fn reader_stays(app: &Rc<App>, tab: &Rc<Tab>, drill: &str, more: &str) {
    let mine = drill == "merge";
    let rest: String = (1..700).map(|n| format!("line {n}\n")).collect();
    let base = format!(
        "# Note\n\nalpha\nbeta\ngamma\n\n## Shut\n\nhidden one\nhidden two\n\n## Open\n\n{rest}\
         \n    deep one\n{more}"
    );
    let buffer = &tab.buffer;
    let line_of = |text: &str| {
        let at = tab.text().lines().position(|line| line == text);
        at.expect("a line of the note") as i32
    };
    let column = tab.view.downcast_ref::<crate::multicaret::View>();
    let column = column.expect("an editor's view");
    // Text that goes from under the selection gives up the primary selection, which its new place
    // claims again in the same turn. On X11 GDK can take the server's answer to the first for
    // another owner's claim and unselect the buffer, as in `bench/style.rs`, so it claims none here.
    let primary = tab.view.primary_clipboard();
    buffer.remove_selection_clipboard(&primary);
    let with_mine = |text: &str| match mine {
        true => text.replacen("\nline 1\n", "\nmine\nline 1\n", 1),
        false => text.to_string(),
    };
    let put = async |text: &str| {
        std::fs::write(tab.path(), text).expect("the note");
        let text = with_mine(text);
        until(drill, "the text", 10_000, || tab.text() == text).await;
        // Its blocks are read and its lines laid out.
        glib::timeout_future(Duration::from_millis(700)).await;
    };
    let begin = async || {
        if !mine {
            return put(&base).await;
        }
        tab.discard();
        tab.set_text(&base);
        app.write_tab(tab, None).expect("the note");
        glib::timeout_future(Duration::from_millis(700)).await;
    };
    for (case, from, to) in [
        ("above", "# Note\n", "# Note\n\nnew one\nnew two\n"),
        ("on_caret", "beta\n", "a beta, longer\n"),
        ("removed", "beta\n", ""),
        ("in_fold", "hidden one\n", "hidden 1\nhidden 1b\n"),
        ("fold_last", "hidden two\n", "hidden 2\n"),
        ("fold_header", "## Shut\n", "## Shut now\n"),
        ("fold_gone", "## Shut\n\nhidden one\nhidden two\n\n", ""),
        (
            "indented",
            "    deep one\n",
            "    new\n    deep one, longer\n",
        ),
        ("all", "", ""),
    ] {
        tab.unfold_all();
        buffer.place_cursor(&buffer.start_iter());
        begin().await;
        // Once the new text's blocks are known: nothing shuts before, or the section that was on
        // this line does.
        let shut = || {
            let (header, next) = (line_of("## Shut"), buffer.iter_at_line(line_of("## Open")));
            let next = next.expect("the section below");
            let folded = || {
                crate::fold::is_folded(buffer.upcast_ref(), header)
                    && crate::fold::hiding(buffer.upcast_ref(), &next).is_empty()
            };
            if !folded() {
                tab.unfold_all();
                tab.toggle_fold(header);
            }
            folded()
        };
        until(drill, "the fold", 10_000, shut).await;
        if mine {
            let mut at = buffer.iter_at_line(line_of("line 1")).expect("line 1");
            buffer.insert(&mut at, "mine\n");
        }
        let top = buffer.iter_at_line(line_of("line 50"));
        let y = tab.view.line_yrange(&top.expect("line 50")).0;
        let scroll = tab.view.vadjustment().expect("a scrolled view");
        scroll.set_value(f64::from(y));
        // "ta" selected in "beta", its caret at the end, and one more caret in the line below.
        let beta = line_of("beta");
        let at = |column| buffer.iter_at_line_offset(beta, column).expect("beta");
        buffer.select_range(&at(4), &at(2));
        if case != "removed" {
            tab.add_caret(true);
        }
        set_marks(app, tab, &["beta", "line 60", "    deep one"].map(line_of));
        let text = match case {
            // Every second line, more stretches than are put in one by one.
            "all" => (base
                .replace("beta", "beta ")
                .split_inclusive('\n')
                .enumerate())
            .map(|(n, line)| match line.starts_with("line") && n % 2 == 0 {
                true => format!("a {line}"),
                false => line.to_string(),
            })
            .collect(),
            _ => base.replacen(from, to, 1),
        };
        let whole = tab.replaced();
        put(&text).await;
        let whole = tab.replaced() != whole;
        let (top, _) = tab.view.line_at_y(scroll.value() as i32);
        let line = |line: i32| {
            let text = tab.text();
            text.lines()
                .nth(line as usize)
                .unwrap_or_default()
                .to_string()
        };
        let carets = || -> Vec<String> {
            (column.caret_positions().into_iter())
                .map(|(at, column)| {
                    let text: Vec<char> = line(at).chars().collect();
                    let (before, after) = text.split_at(column as usize);
                    format!("{}|{}", String::from_iter(before), String::from_iter(after))
                })
                .collect()
        };
        let selected = || {
            let bounds = buffer.selection_bounds();
            let selected = bounds.map(|(a, b)| buffer.text(&a, &b, true).to_string());
            selected.unwrap_or_default()
        };
        let shut: Vec<String> = (0..buffer.line_count())
            .filter(|at| crate::fold::is_folded(buffer.upcast_ref(), *at))
            .map(line)
            .collect();
        // Of what was shut away, whatever came to it.
        let shown = |at: &i32| {
            let start = buffer.iter_at_line(*at);
            start.is_some_and(|at| crate::fold::hiding(buffer.upcast_ref(), &at).is_empty())
        };
        let seen = (0..buffer.line_count()).filter(shown).map(line);
        let seen = seen.filter(|line| line.starts_with("hidden")).count();
        println!(
            "bench {drill} stays {case} whole={whole} carets={:?} selected={:?} shut={shut:?} seen={seen} top={:?}",
            carets(),
            selected(),
            line(top.line()),
        );
        print_marks(app, tab, drill, case);
        if mine {
            tab.step_history(true);
            println!(
                "bench merge back {case} ours={} carets={:?} selected={:?} alert={:?}",
                tab.text() == with_mine(&base),
                carets(),
                selected(),
                tab.alert(),
            );
            app.refill_breakpoints();
            print_marks(app, tab, drill, &format!("{case}_back"));
            // The one whose steps put all of the text in anew.
            if whole {
                tab.step_history(false);
                app.refill_breakpoints();
                print_marks(app, tab, drill, &format!("{case}_again"));
            }
        }
    }
    // An Edit Breakpoint editor with something typed in it, as its breakpoint moves onto the line
    // the next one was on, and as its line goes.
    let (rel, sidebar) = (tab.rel(), app.sidebar.get().expect("a sidebar"));
    for (case, on, from, to) in [
        ("moved", "line 1", "# Note\n", "# Note\n\nnew one\n"),
        ("gone", "beta", "beta\n", ""),
    ] {
        begin().await;
        if mine {
            let mut at = buffer.iter_at_line(line_of("line 1")).expect("line 1");
            buffer.insert(&mut at, "mine\n");
        }
        set_marks(app, tab, &["beta", "line 1", "line 3"].map(line_of));
        let line = line_of(on) as u32;
        sidebar.type_in_breakpoint_row(&rel, line, &[("Condition", "typed")]);
        put(&base.replacen(from, to, 1)).await;
        let open = sidebar.enter_breakpoint_row();
        let set = || {
            let rows = sidebar.breakpoint_rows();
            rows.iter().any(|row| row.ends_with("typed"))
        };
        if open {
            until(drill, "the condition", 5_000, set).await;
        }
        let text = tab.text();
        let rows = sidebar.breakpoint_rows().into_iter().filter_map(|row| {
            let row = row.strip_prefix(&format!("{rel}:"))?;
            let (at, set) = row.split_once(' ').unwrap_or((row, ""));
            let line = text.lines().nth(at.parse::<usize>().ok()? - 1)?;
            Some(format!("{line}: {set}"))
        });
        let rows: Vec<String> = rows.collect();
        println!("bench {drill} edit {case} open={open} rows={rows:?}");
    }
    if mine {
        buffer.add_selection_clipboard(&primary);
        return;
    }
    put(&base).await;
    let beta = line_of("beta");
    set_marks(app, tab, &[beta, line_of("line 60")]);
    let [mut from, mut to] = [beta, beta + 1].map(|at| buffer.iter_at_line(at).expect("beta"));
    buffer.delete(&mut from, &mut to);
    // The rows follow once the typing rests.
    let last = format!(":{}", line_of("line 60") + 1);
    let followed = || {
        let rows = app.sidebar.get().map(|s| s.breakpoint_rows());
        rows.is_some_and(|rows| rows.iter().any(|row| row.ends_with(&last)))
    };
    until(drill, "the rows", 3_000, followed).await;
    print_marks(app, tab, drill, "typed");
    buffer.add_selection_clipboard(&primary);
}

/// A breakpoint on each of `lines` alone, and the paused line's arrow on the second.
fn set_marks(app: &App, tab: &Rc<Tab>, lines: &[i32]) {
    let set: Vec<_> = (lines.iter())
        .map(|line| accent_api::debug::Breakpoint::at(*line as u32))
        .collect();
    breakpoints::place(tab, &set);
    if let Some(mark) = tab.execution.take() {
        tab.buffer.delete_mark(&mark);
    }
    let paused = tab.buffer.iter_at_line(lines[1]).expect("a line");
    let mark = (tab.buffer).create_source_mark(None, breakpoints::EXECUTION, &paused);
    tab.execution.replace(Some(mark));
    breakpoints::redraw(tab);
    app.refill_breakpoints();
}

/// Each breakpoint's line as it reads, `-covered` under the arrow, the arrow's, and the lines
/// the Breakpoints rows name.
fn print_marks(app: &App, tab: &Tab, drill: &str, case: &str) {
    let text = tab.text();
    let line = |at: u32| text.lines().nth(at as usize).unwrap_or_default();
    let dots: Vec<String> = (breakpoints::shown(tab).iter())
        .map(|(at, category)| {
            let covered = category.strip_prefix("breakpoint").unwrap_or(category);
            format!("{}{covered}", line(at - 1))
        })
        .collect();
    let arrow = super::debug::paused_line(tab).map(line);
    let rows = app.sidebar.get().map(|s| s.breakpoint_rows());
    let rows = rows.unwrap_or_default().into_iter().filter_map(|row| {
        let at: u32 = row.rsplit_once(':')?.1.parse().ok()?;
        Some(line(at - 1).to_string())
    });
    println!(
        "bench {drill} marks {case} dots={dots:?} arrow={arrow:?} rows={:?}",
        rows.collect::<Vec<_>>()
    );
}

/// `ACCENT_BENCH_ANSWER=doc:<rel_ipynb>,<rel_drawio>` writes a notebook and a diagram at those
/// paths and saves, reloads and overwrites each on a slow host (`SLOW_RELOAD_MS`,
/// `SLOW_WRITE_MS`), a fresh tab a case. `racing`: an edit made while the read is out stays, and
/// the banner asks. `overlap`: of two reloads out at once, the newer one's read is what the tab
/// holds, though the older is answered last. `overwrite`: the conflict dialog's Overwrite holds
/// the main loop for no write (`held_ms`), and an edit made during it is written after it.
/// `again`: a second change on disk while Overwrite is asked refuses the answer's write, which
/// asks again. `failed`: a refused write (`REFUSED_WRITE`) says so, the edits and the banner kept. `during`:
/// an edit made while a Ctrl+S is written is saved after it. `flush`: a flush, as a close does,
/// waits for that write and then writes the edit. `conflict`: a Ctrl+S over a change on disk the
/// watcher has not reported yet is refused by the etag gate and asks, and Reload takes the disk's
/// version.
/// `offline`: a write over a dropped link (`OFFLINE_WRITE`) says so and raises the window's
/// banner, the edits kept. `close` and `quit`: a tab's close and the window's, the write refused,
/// ask Unsaved Changes, Cancel keeping the tab and the window. Writes files; use a scratch vault.
pub(super) fn bench_answer_doc(app: &Rc<App>, arg: &str) {
    let Some((notebook, diagram)) = arg.split_once(',') else {
        eprintln!("ACCENT_BENCH_ANSWER=doc:<rel_ipynb>,<rel_drawio>");
        return bench_quit(app);
    };
    let (app, notebook, diagram) = (app.clone(), notebook.to_string(), diagram.to_string());
    glib::spawn_future_local(async move {
        until("answer doc", "reconciled", 60_000, || app.reconciled.get()).await;
        doc_drill::<NotebookTab>(&app, &notebook).await;
        doc_drill::<DiagramTab>(&app, &diagram).await;
        bench_quit(&app);
    });
}

/// What [`doc_drill`] does to a notebook or a diagram.
trait Probe: SavesModel {
    /// The file holding `version` where an edit shows.
    fn file(version: &str) -> String;
    fn find(app: &App, rel: &str) -> Option<Rc<Self>>;
    /// An edit putting `mark` where [`Probe::holds`] finds it.
    fn edit(self: &Rc<Self>, mark: &str);
    /// What the tab would write now.
    fn holds(&self) -> String;
}

impl Probe for NotebookTab {
    fn file(version: &str) -> String {
        format!(
            r#"{{"cells":[{{"cell_type":"markdown","metadata":{{}},"source":["{version}"]}}],"metadata":{{}},"nbformat":4,"nbformat_minor":5}}"#
        )
    }
    fn find(app: &App, rel: &str) -> Option<Rc<Self>> {
        app.doc_for(rel).and_then(|d| d.notebook().cloned())
    }
    fn edit(self: &Rc<Self>, mark: &str) {
        self.bench_type(0, &format!(" {mark}"));
    }
    fn holds(&self) -> String {
        self.text()
    }
}

impl Probe for DiagramTab {
    fn file(version: &str) -> String {
        super::diagram::SAMPLE.replace(r#"name="One""#, &format!(r#"name="{version}""#))
    }
    fn find(app: &App, rel: &str) -> Option<Rc<Self>> {
        app.doc_for(rel).and_then(|d| d.diagram().cloned())
    }
    fn edit(self: &Rc<Self>, mark: &str) {
        let name = self.page_names().first().cloned().unwrap_or_default();
        self.rename_page(&format!("{name} {mark}"));
    }
    fn holds(&self) -> String {
        self.text()
    }
}

async fn doc_drill<T: Probe>(app: &Rc<App>, rel: &str) {
    let kind = T::KIND.to_lowercase();
    let path = app.root().join(rel);
    let write = |version: &str| std::fs::write(&path, T::file(version)).is_ok();
    let refused = |refused| REFUSED_WRITE.store(refused, Ordering::Relaxed);
    let cases = [
        "racing",
        "overlap",
        "overwrite",
        "again",
        "failed",
        "during",
        "flush",
        "conflict",
        "offline",
        "close",
        "quit",
    ];
    for case in cases {
        SLOW_RELOAD_MS.store(0, Ordering::Relaxed);
        SLOW_WRITE_MS.store(0, Ordering::Relaxed);
        app.toasts.dismiss_all();
        write("base");
        // A file written a moment ago is only in the vault once the watcher has seen it.
        glib::timeout_future(Duration::from_millis(1500)).await;
        app.open_path(rel);
        let what = format!("tab {rel}");
        let tab = until_every("answer doc", &what, 2000, 20, First::Look, || {
            T::find(app, rel)
        });
        let Some(tab) = tab.await else {
            println!("bench answer doc {kind} {case} no_tab");
            return;
        };
        let mut said = String::new();
        match case {
            "racing" => {
                SLOW_RELOAD_MS.store(800, Ordering::Relaxed);
                write("theirs");
                app.reload_model(&tab);
                tab.edit("mine");
            }
            "overlap" => {
                SLOW_RELOAD_MS.store(1500, Ordering::Relaxed);
                write("theirs A");
                app.reload_model(&tab);
                glib::timeout_future(Duration::from_millis(300)).await;
                SLOW_RELOAD_MS.store(200, Ordering::Relaxed);
                write("theirs B");
                app.reload_model(&tab);
            }
            "during" | "flush" => {
                tab.edit("mine");
                SLOW_WRITE_MS.store(1500, Ordering::Relaxed);
                app.save_model(&tab, true);
                tab.edit("during");
                if case == "flush" {
                    said = format!(" flushed={}", app.flush_model(&tab).is_ok());
                }
                let toast = landed(app, &tab, true).await;
                let file = std::fs::read_to_string(&path).unwrap_or_default();
                said += &format!(
                    " file_mine={} file_during={} toast={toast:?}",
                    file.contains("mine"),
                    file.contains("during"),
                );
            }
            "conflict" => {
                tab.edit("mine");
                // Before the watcher can say so: the write meets the change at the etag gate.
                write("theirs");
                app.save_model(&tab, true);
                let dialog = asked(app, None).await;
                said = format!(
                    " dialog={:?}",
                    dialog
                        .as_ref()
                        .and_then(|d| d.heading())
                        .unwrap_or_default()
                );
                if let Some(dialog) = dialog {
                    dialog.emit_by_name::<()>("response", &[&"reload"]);
                    dialog.close();
                }
            }
            "offline" => {
                tab.edit("mine");
                OFFLINE_WRITE.store(true, Ordering::Relaxed);
                app.save_model(&tab, true);
                let toast = landed(app, &tab, false).await;
                said = format!(" connection={} toast={toast:?}", app.retry.is_shown());
            }
            // A close whose write is refused asks, and Cancel keeps the tab; once the write is
            // taken, the close goes through.
            "close" => {
                tab.edit("mine");
                refused(true);
                app.close_page(&doc_page(app, rel));
                let asked = cancelled(app);
                let kept = app.doc_for(rel).is_some();
                refused(false);
                if let Some(doc) = app.doc_for(rel) {
                    app.close_page(doc.page());
                }
                glib::timeout_future(Duration::from_millis(300)).await;
                let file = std::fs::read_to_string(&path).unwrap_or_default();
                said = format!(
                    " asked={asked:?} kept={kept} closed={} file_mine={}",
                    app.doc_for(rel).is_none(),
                    file.contains("mine")
                );
            }
            // The window closing asks the same, and Cancel keeps it open.
            "quit" => {
                tab.edit("mine");
                refused(true);
                app.window.close();
                let asked = cancelled(app);
                refused(false);
                said = format!(" asked={asked:?} open={}", app.window.is_visible());
            }
            _ => {
                tab.edit("mine");
                write("theirs");
                until("answer doc", "change on disk", 5000, || {
                    tab.save_state().disk_changed.get()
                })
                .await;
                match case {
                    "overwrite" => SLOW_WRITE_MS.store(1500, Ordering::Relaxed),
                    "failed" => refused(true),
                    _ => {}
                }
                app.resolve_model(&tab);
                let Some(dialog) = asked(app, None).await else {
                    println!("bench answer doc {kind} {case} no_dialog");
                    refused(false);
                    return;
                };
                if case == "again" {
                    write("theirs again");
                }
                let t = Instant::now();
                dialog.emit_by_name::<()>("response", &[&"overwrite"]);
                said = format!(" held_ms={:.0}", ms_since(t));
                dialog.close();
                if case == "overwrite" {
                    tab.edit("during");
                }
                // Refused, the write asks again, now about the version it met.
                if case == "again" {
                    let again = asked(app, Some(&dialog)).await;
                    said += &format!(
                        " asked={:?}",
                        again.as_ref().and_then(|d| d.heading()).unwrap_or_default()
                    );
                    if let Some(again) = again {
                        again.emit_by_name::<()>("response", &[&"cancel"]);
                        again.close();
                    }
                }
                let t = Instant::now();
                // The first toast standing while it lands, which outlasts no wait.
                let mut toast = String::new();
                while t.elapsed() < Duration::from_secs(6)
                    && (tab.save_state().modified.get() || case == "failed")
                {
                    glib::timeout_future(Duration::from_millis(50)).await;
                    if toast.is_empty() {
                        toast = app.toasts.shown().into_iter().next().unwrap_or_default();
                    }
                    if case != "overwrite" && tab.save_state().flight.borrow().is_none() {
                        break;
                    }
                }
                refused(false);
                let file = std::fs::read_to_string(&path).unwrap_or_default();
                said += &format!(
                    " file_mine={} file_during={} toast={:?}",
                    file.contains("mine"),
                    file.contains("during"),
                    toast.split(':').next().unwrap_or_default(),
                );
            }
        }
        glib::timeout_future(Duration::from_millis(2500)).await;
        let (save, holds) = (tab.save_state(), tab.holds());
        println!(
            "bench answer doc {kind} {case} modified={} banner={} mine={} theirs={}{said}",
            save.modified.get(),
            save.disk_changed.get(),
            holds.contains("mine"),
            ["theirs B", "theirs A", "theirs"]
                .into_iter()
                .find(|v| holds.contains(v))
                .unwrap_or("none"),
        );
        save.modified.set(false);
        if let Some(doc) = app.doc_for(rel) {
            app.close_page(doc.page());
        }
        glib::timeout_future(Duration::from_millis(300)).await;
        OFFLINE_WRITE.store(false, Ordering::Relaxed);
        app.retry.hide();
    }
    SLOW_RELOAD_MS.store(0, Ordering::Relaxed);
    SLOW_WRITE_MS.store(0, Ordering::Relaxed);
}

/// The alert dialog standing within 5 s, other than `but`: a conflict question comes up once a
/// worker has read the file's etag (`App::ask_at_disk`).
async fn asked(app: &App, but: Option<&adw::AlertDialog>) -> Option<adw::AlertDialog> {
    until("answer", "dialog", 5000, || {
        app.window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
            .filter(|dialog| Some(dialog) != but)
    })
    .await
}

/// The heading of the dialog standing, answered Cancel.
fn cancelled(app: &App) -> String {
    let Some(dialog) = app
        .window
        .visible_dialog()
        .and_downcast::<adw::AlertDialog>()
    else {
        return String::new();
    };
    let heading = dialog.heading().unwrap_or_default().to_string();
    dialog.emit_by_name::<()>("response", &[&"cancel"]);
    dialog.close();
    heading
}

/// Wait up to 6 s for `tab` to have no write out and, with `clean`, no edit left unwritten, and
/// return the first toast that stood meanwhile.
async fn landed<T: Probe>(app: &App, tab: &Rc<T>, clean: bool) -> String {
    let t = Instant::now();
    let mut toast = String::new();
    while t.elapsed() < Duration::from_secs(6) {
        glib::timeout_future(Duration::from_millis(50)).await;
        if toast.is_empty() {
            toast = app.toasts.shown().into_iter().next().unwrap_or_default();
        }
        let save = tab.save_state();
        if save.flight.borrow().is_none() && !(clean && save.modified.get()) {
            break;
        }
    }
    toast
}

/// The page of the tab showing `rel`.
fn doc_page(app: &App, rel: &str) -> adw::TabPage {
    app.doc_for(rel).expect("the drill's tab").page().clone()
}

/// Run `script`, its `{}` the file's quoted path, where the vault's files are: on the host over
/// the vault's master, or here.
fn behind(vault: &Vault, rel: &str, script: &str) -> bool {
    let path = vault.resolve(rel).unwrap_or_default();
    let script = script.replace("{}", &accent_api::ssh::quote(&path.to_string_lossy()));
    let argv = match vault.remote() {
        Some(remote) => accent_api::ssh::run(remote.url(), remote.control_path(), &script),
        None => vec!["sh".to_string(), "-c".to_string(), script],
    };
    std::process::Command::new(&argv[0])
        .args(&argv[1..])
        .status()
        .is_ok_and(|s| s.success())
}
