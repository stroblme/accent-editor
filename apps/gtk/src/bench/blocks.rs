//! Time a long note's blocks of code coloured after it opens, and check their colours after an
//! edit, Undo, an edit made while they are still being highlighted and a long block.

use super::native::Beat;
use super::*;

/// `ACCENT_BENCH_STYLE=blocks:<rel>` opens `rel`, a note with many blocks of code (the generated
/// vault's 1 MB note), and prints the main loop's worst stall and busy time while it opens, to the
/// frame that paints it (`painted_ms=`), with how often its tab showed the loading page
/// (`loading=`), and after it until every block is coloured, with the longest styling pass
/// (`pass_ms=`) and the longest turn of the idle job it leaves (`turn_ms=`). The same follows, each
/// with the code tags that lie anywhere other than where a fresh pass puts them and the note's own
/// (`code_mismatch=`, `style_mismatch=`), after a line typed into a block in the middle, after
/// Undo, after a fence typed a key at a time, each key as the pass the one before asked for is
/// under way (`passes=` of `keys=`), after the file is read again with one line more in it, after
/// every block's code changed and a line typed above them all while they are highlighted again (the
/// code tags lying outside every block before the edit's own pass, `stray=`), after every block
/// changed again with one of [`LONG_LINES`] lines put first, and after every other line is
/// indented.
pub(super) fn bench_blocks(app: &Rc<App>, rel: &str) {
    let (app, rel) = (app.clone(), rel.to_string());
    glib::spawn_future_local(async move {
        // What the window does as it starts is not the note's.
        glib::timeout_future(Duration::from_millis(1500)).await;
        let shown = crate::loading::SHOWN.load(std::sync::atomic::Ordering::Relaxed);
        let beat = Beat::start();
        let t = Instant::now();
        app.open_path(&rel);
        let mut tab = None;
        while t.elapsed() < Duration::from_secs(30) {
            tab = app.open_tabs().into_iter().find(|tab| tab.rel() == rel);
            if tab.as_ref().is_some_and(|tab| tab.buffer.char_count() > 0) {
                break;
            }
            glib::timeout_future(Duration::from_millis(1)).await;
        }
        // To the frame that paints it: the beat tells a stall once it is over.
        let ms = ms_since(t);
        glib::timeout_future(Duration::from_millis(2)).await;
        super::kernel::painted(&app).await;
        let painted = ms_since(t);
        glib::timeout_future(Duration::from_millis(2)).await;
        let (held, busy) = beat.stop();
        let loading = crate::loading::SHOWN.load(std::sync::atomic::Ordering::Relaxed) - shown;
        let Some(tab) = tab.filter(|tab| tab.buffer.char_count() > 0) else {
            println!("bench blocks no_tab");
            return bench_quit(&app);
        };
        let Flavour::Note(syntax) = tab.flavour() else {
            println!("bench blocks not_a_note");
            return bench_quit(&app);
        };
        let text = tab.text();
        let blocks = syntax.code_blocks(&text);
        let distinct: HashSet<String> = (blocks.iter())
            .map(|b| b.code.iter().map(|r| &text[r.clone()]).collect())
            .collect();
        println!(
            "bench blocks open ms={ms:.0} painted_ms={painted:.0} loading={loading} held_ms={held:.0} busy_ms={busy:.0} pass_ms={:.0} turn_ms={:.0} chars={} blocks={} distinct={}",
            crate::highlight::take_worst_pass(),
            crate::highlight::take_worst_turn(),
            tab.buffer.char_count(),
            blocks.len(),
            distinct.len()
        );
        let line = |case: &str, (ms, held, busy): (f64, f64, f64), extra: &str| {
            let code = crate::codeblocks::mismatches(&tab.buffer, syntax);
            println!(
                "bench blocks {case} ms={ms:.0} held_ms={held:.0} busy_ms={busy:.0} pass_ms={:.0} turn_ms={:.0}{extra} code_mismatch={code} style_mismatch={:?}",
                crate::highlight::take_worst_pass(),
                crate::highlight::take_worst_turn(),
                crate::highlight::mismatches(&tab.buffer, syntax)
            );
        };
        line("deferred", settled(&tab, || {}, false).await, "");

        // A line typed into the block in the middle of the note, then taken back.
        let openers = openers(&text);
        let Some(&middle) = openers.get(openers.len() / 2) else {
            println!("bench blocks no_blocks");
            return bench_quit(&app);
        };
        let at = text[..middle].chars().count() as i32;
        let typed = || {
            let mut iter = tab.buffer.iter_at_offset(at);
            iter.forward_line();
            tab.buffer.begin_user_action();
            tab.buffer.insert(&mut iter, "typed = 1\n");
            tab.buffer.end_user_action();
        };
        line("edit", settled(&tab, typed, true).await, "");
        line("undo", settled(&tab, || tab.buffer.undo(), true).await, "");

        // Above the middle block, so all below it changes sides until the fence is closed again.
        crate::highlight::take_passes();
        let keys = "\n```rust\nfn a() {}\n```\n";
        let beat = Beat::start();
        for (i, key) in keys.chars().enumerate() {
            let mut iter = tab.buffer.iter_at_offset(at + i as i32);
            tab.buffer.insert(&mut iter, &key.to_string());
            glib::timeout_future(Duration::from_millis(155)).await;
        }
        let (held, busy) = beat.stop();
        let (ms, ..) = settled(&tab, || {}, true).await;
        let passes = crate::highlight::take_passes();
        let extra = format!(" keys={} passes={passes}", keys.len());
        line("keys", (ms, held, busy), &extra);

        // The file read again with a line put into the middle block from outside.
        let mut reread = tab.text();
        if let Some(end) = reread[middle + keys.len()..].find('\n') {
            reread.insert_str(middle + keys.len() + end + 1, "reread = 1\n");
        }
        let measured = settled(&tab, || tab.set_text(&reread), false).await;
        line("reload", measured, "");

        // Every block's code new, so they are all highlighted again, and a line typed above them
        // all once the idle job is under way, which moves every block it was handed. Until the
        // edit's own pass, 150 ms on, no code tag may lie outside a block (`stray=`), and the job
        // has to have turned meanwhile (`turned_ms=`) for that to say anything.
        tab.set_text(&changed(&text, "changed", ""));
        crate::highlight::take_worst_turn();
        let t = Instant::now();
        while crate::highlight::take_worst_turn() == 0.0 && t.elapsed() < Duration::from_secs(30) {
            glib::timeout_future(Duration::from_millis(1)).await;
        }
        let busy_at_edit = crate::highlight::busy(&tab.buffer);
        let mut iter = tab.buffer.start_iter();
        tab.buffer.begin_user_action();
        tab.buffer.insert(&mut iter, "Typed above.\n\n");
        tab.buffer.end_user_action();
        let t = Instant::now();
        let (mut stray, mut turned) = (0, 0.0_f64);
        while t.elapsed() < Duration::from_millis(140) {
            glib::timeout_future(Duration::from_millis(5)).await;
            stray = stray.max(crate::codeblocks::stray(&tab.buffer, syntax));
            turned = turned.max(crate::highlight::take_worst_turn());
        }
        let measured = settled(&tab, || {}, true).await;
        line(
            "stale",
            measured,
            &format!(" busy_at_edit={busy_at_edit} stray={stray} turned_ms={turned:.0}"),
        );

        // Every block new again, the first one long.
        let long: String = (0..LONG_LINES)
            .map(|i| format!("    total_{i} = compute(value_{i}, \"step {i}\") + 0x{i:x}  # {i}\n"))
            .collect();
        let variant = changed(&text, "again", &long);
        let measured = settled(&tab, || tab.set_text(&variant), false).await;
        let caret = tab.buffer.iter_at_mark(&tab.buffer.get_insert()).offset();
        line("long", measured, &format!(" caret={caret}"));

        // Every other line indented, as many stretches as a text can differ in.
        let indented: String = (variant.split_inclusive('\n').enumerate())
            .map(|(i, line)| format!("{}{line}", if i % 2 == 0 { "" } else { " " }))
            .collect();
        let measured = settled(&tab, || tab.set_text(&indented), false).await;
        line("indented", measured, "");
        bench_quit(&app);
    });
}

/// The lines of the long block the last case puts first.
const LONG_LINES: usize = 5_000;

/// Run `act`, then wait for the blocks' highlighting to settle (past the editor's debounce first
/// when `debounced`) and 300 ms more: how long that took, the main loop's worst stall and its busy
/// time.
async fn settled(tab: &Rc<Tab>, act: impl FnOnce(), debounced: bool) -> (f64, f64, f64) {
    let beat = Beat::start();
    let t = Instant::now();
    act();
    if debounced {
        glib::timeout_future(Duration::from_millis(400)).await;
    }
    while crate::highlight::busy(&tab.buffer) && t.elapsed() < Duration::from_secs(60) {
        glib::timeout_future(Duration::from_millis(2)).await;
    }
    let ms = ms_since(t);
    glib::timeout_future(Duration::from_millis(300)).await;
    let (held, busy) = beat.stop();
    (ms, held, busy)
}

/// The byte offsets of the lines that open a block of code in a language, ```` ```python ````.
fn openers(text: &str) -> Vec<usize> {
    let mut at = 0;
    let mut out = Vec::new();
    for line in text.split_inclusive('\n') {
        if line.trim_end().len() > 3 && line.starts_with("```") {
            out.push(at);
        }
        at += line.len();
    }
    out
}

/// `text` with a comment line naming `word` and the block's number put first in every block of
/// code in a language, and `first` before that in the first block.
fn changed(text: &str, word: &str, first: &str) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / 20 + first.len());
    let mut n = 0;
    for line in text.split_inclusive('\n') {
        out.push_str(line);
        if line.trim_end().len() > 3 && line.starts_with("```") {
            if n == 0 {
                out.push_str(first);
            }
            out.push_str(&format!("# {word} {n}\n"));
            n += 1;
        }
    }
    out
}
