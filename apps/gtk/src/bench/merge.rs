//! Probe the merge of a write from outside into a note's unsaved edits (DESIGN.md, States).

use super::*;
use answer::{SLOW_WRITE_MS, reader_stays};
use std::io::Write as _;
use std::sync::atomic::Ordering;

/// The words the drill changes stand a line apart, so that a change of one meets none of another.
const HEAD: &str = "# Note\n\none\n\ntwo\n\nthree\n\nfour\n\nfive\n";

/// `ACCENT_BENCH_ANSWER=merge:<rel_note>[,<dir>]` types `mine` into the note, and has it written
/// from outside with `theirs` before the edit is saved. Each line it prints says what the buffer
/// and the file hold of the two, whether the tab is unsaved, its banner, the toasts since the case
/// began, and whether the text the next merge starts from is what the file held (`base`).
///
/// `elsewhere`: merged, saved with no key pressed, the tint gone, then Undo, which asks and saves
/// nothing, and Redo. `again`: a second write over the first merge, and both undone. `meets`: the
/// banner, which a write elsewhere leaves up, and so do Undo and Redo of a merge before it
/// (`stands`). `same`: both made one edit. `out`: written while a
/// save is out, with more typed during it. `own`: a rewrite of accent's own. `paused`: a save
/// refused by half a file waits for the other half, and `stuck` asks once that has not come for
/// two seconds. `crlf`, `code` (the spaces a save takes off a line are no edit), a CSV table, a
/// `.bib` file and `loose` (a file outside the vault, also `renamed` over, `paused` and `stuck`). Last what `reload:` prints of the reader's place, with an edit in the
/// buffer, and once more after Undo. The times are on `merge_ms` lines of their own, and `<dir>`
/// gets a picture of the tint and the toast, light and dark. Writes the note, a `merge.py`,
/// `.csv` and `.bib` in the vault and a file in `$TMPDIR`.
pub(super) fn bench_answer_merge(app: &Rc<App>, arg: &str) {
    scratch_only(app, "ACCENT_BENCH_ANSWER");
    let (rel, dir) = match arg.split_once(',') {
        Some((rel, dir)) => (rel.to_string(), Some(dir.to_string())),
        None => (arg.to_string(), None),
    };
    let app = app.clone();
    glib::spawn_future_local(async move {
        until("merge", "reconciled", 60_000, || app.reconciled.get()).await;
        let root = app.root();
        for name in ["merge.py", "merge.csv", "merge.bib"] {
            std::fs::write(root.join(name), "").expect("the vault");
        }
        let loose = std::env::temp_dir().join("loose.md");
        std::fs::write(&loose, HEAD).expect("the scratch directory");
        let Some(tab) = opened_tab(&app, "merge", &rel, 5000).await else {
            return bench_quit(&app);
        };
        // A long note's own text comes along, for the times.
        let note = format!("{HEAD}{}", tab.text());
        let case = Case::new(&app, &tab, &note).await;
        elsewhere(&case, &dir).await;
        again(&case).await;
        meets(&case).await;
        same(&case).await;
        out(&case).await;
        own(&case).await;
        for hold in [600, 5000] {
            half(&case, hold).await;
        }
        crlf(&case).await;
        reader_stays(&app, &tab, "merge", "").await;
        if let Some(tab) = opened_tab(&app, "merge", "merge.py", 5000).await {
            code(&Case::new(&app, &tab, "one\n\ntwo\n\nthree\n").await).await;
        }
        for name in ["merge.csv", "merge.bib"] {
            if let Some(tab) = opened_tab(&app, "merge", name, 5000).await {
                let case = Case::new(&app, &tab, HEAD).await;
                case.typed("two");
                case.wrote(name, "four").await;
                case.saved(name).await;
                case.tab.step_history(true);
                case.say(&format!("{name}_undone"));
            }
        }
        if let Some(tab) = opened_tab(&app, "merge", &loose.to_string_lossy(), 5000).await {
            let case = Case::new(&app, &tab, HEAD).await;
            case.typed("two");
            case.wrote("loose", "four").await;
            case.saved("loose").await;
            case.typed("three");
            let other = loose.with_extension("new");
            std::fs::write(&other, case.theirs("five")).expect("the scratch directory");
            std::fs::rename(&other, &loose).expect("the scratch directory");
            let merged = || tab.text().contains("five theirs");
            until("merge", "renamed", 5000, merged).await;
            case.saved("renamed").await;
            for hold in [600, 5000] {
                half(&case, hold).await;
            }
        }
        bench_quit(&app);
    });
}

/// The tab a case is played in, and what its file holds as one begins.
struct Case<'a> {
    app: &'a Rc<App>,
    tab: &'a Rc<Tab>,
    text: String,
    toasts: Cell<usize>,
}

impl<'a> Case<'a> {
    async fn new(app: &'a Rc<App>, tab: &'a Rc<Tab>, text: &str) -> Case<'a> {
        let case = Case {
            app,
            tab,
            text: text.to_string(),
            toasts: Cell::new(0),
        };
        case.begin().await;
        case
    }

    /// The file and the tab hold the text the cases start from, and the news of that is over.
    async fn begin(&self) {
        self.tab.discard();
        self.tab.set_text(&self.text);
        self.app.write_tab(self.tab, None).expect("the note");
        glib::timeout_future(Duration::from_millis(800)).await;
        self.toasts.set(self.app.toasted.get());
    }

    /// Type ` mine` at the end of the line `word`.
    fn typed(&self, word: &str) {
        let buffer = &self.tab.buffer;
        let text = self.tab.text();
        let line = text.lines().position(|line| line == word);
        let mut end = buffer.iter_at_line(line.expect("the word") as i32).unwrap();
        end.forward_to_line_end();
        buffer.insert(&mut end, " mine");
    }

    /// What the file holds, with ` theirs` at the end of the line `word`.
    fn theirs(&self, word: &str) -> String {
        let file = self.file();
        file.replacen(&format!("\n{word}\n"), &format!("\n{word} theirs\n"), 1)
    }

    fn file(&self) -> String {
        std::fs::read_to_string(self.tab.path()).expect("the note")
    }

    /// Write [`theirs`](Self::theirs) and wait for it in the buffer.
    async fn wrote(&self, name: &str, word: &str) {
        let text = self.theirs(word);
        std::fs::write(self.tab.path(), text).expect("the note");
        let t = Instant::now();
        let put = format!("\n{word} theirs");
        let merged = || self.tab.text().contains(&put);
        until_every("merge", name, 5000, 1, First::Look, merged).await;
        println!("bench merge_ms {name} {:.1}", ms_since(t));
        self.say(name);
        println!("bench merge {name} tinted={:?}", self.tinted());
    }

    /// Wait for the autosave, no key pressed.
    async fn saved(&self, name: &str) {
        let clean = || !self.tab.save.modified.get();
        until("merge", &format!("{name} saved"), 5000, clean).await;
        self.say(&format!("{name}_saved"));
    }

    fn say(&self, name: &str) {
        let marked = |text: &str| -> Vec<String> {
            let ours = |line: &&str| line.contains("mine") || line.contains("theirs");
            text.lines().filter(ours).map(str::to_string).collect()
        };
        println!(
            "bench merge {name} buffer={:?} file={:?} modified={} alert={:?} toasts={} base={}",
            marked(&self.tab.text()),
            marked(&self.file()),
            self.tab.save.modified.get(),
            self.tab.alert(),
            self.app.toasted.get() - self.toasts.get(),
            self.tab.base_is_known(),
        );
    }

    /// The lines whose first character the tint is on.
    fn tinted(&self) -> Vec<String> {
        let buffer = &self.tab.buffer;
        let tag = buffer.tag_table().lookup("merged").expect("the tint");
        let mut at = buffer.start_iter();
        let mut lines = Vec::new();
        while at.has_tag(&tag) || at.forward_to_tag_toggle(Some(&tag)) && !at.is_end() {
            let mut end = at;
            if !end.ends_line() {
                end.forward_to_line_end();
            }
            lines.push(buffer.text(&at, &end, true).to_string());
            if !at.forward_line() {
                break;
            }
        }
        lines
    }
}

/// Past the longest a refused save waits, and an autosave after it.
async fn long_enough() {
    glib::timeout_future(Duration::from_millis(2600)).await;
}

async fn elsewhere(case: &Case<'_>, dir: &Option<String>) {
    case.typed("two");
    case.wrote("elsewhere", "four").await;
    if dir.is_some() {
        for (theme, name) in [
            (accent_core::config::Theme::Light, "merge-light"),
            (accent_core::config::Theme::Dark, "merge-dark"),
        ] {
            case.app.config.borrow_mut().theme = theme;
            case.app.config_changed();
            case.begin().await;
            case.typed("two");
            case.wrote("elsewhere", "four").await;
            // The toast has faded in.
            glib::timeout_future(Duration::from_millis(600)).await;
            super::menus::shot(dir, name).await;
        }
        return;
    }
    let t = Instant::now();
    case.saved("elsewhere").await;
    let gone = || case.tinted().is_empty();
    until("merge", "the tint", 5000, gone).await;
    println!("bench merge_ms tint {:.0}", ms_since(t));
    case.tab.step_history(true);
    case.say("undone");
    long_enough().await;
    case.say("undone_later");
    case.tab.step_history(false);
    case.say("redone");
    case.saved("redone").await;
}

async fn again(case: &Case<'_>) {
    case.begin().await;
    case.typed("two");
    case.wrote("first", "four").await;
    case.wrote("again", "five").await;
    case.saved("again").await;
    // Undo takes the tint off as well, the lines it was on being gone.
    for (name, back) in [
        ("back_one", true),
        ("back_two", true),
        ("on_one", false),
        ("on_two", false),
    ] {
        case.tab.step_history(back);
        case.say(name);
        println!("bench merge {name} tinted={:?}", case.tinted());
    }
    // Past both merges, to the text as it was opened, and kept over what the file holds now.
    for _ in 0..3 {
        case.tab.step_history(true);
    }
    case.say("back_all");
}

async fn meets(case: &Case<'_>) {
    case.begin().await;
    case.typed("two");
    std::fs::write(case.tab.path(), case.theirs("two")).expect("the note");
    let asks = || case.tab.alert().is_some();
    until("merge", "meets", 5000, asks).await;
    case.say("meets");
    std::fs::write(case.tab.path(), case.theirs("four")).expect("the note");
    long_enough().await;
    case.say("meets_later");
    // A banner that was up before Undo took a merge back is still up once Redo has put it in.
    case.begin().await;
    case.typed("two");
    case.wrote("merged", "four").await;
    case.saved("merged").await;
    case.typed("three");
    std::fs::write(case.tab.path(), case.theirs("three")).expect("the note");
    until("merge", "stands", 5000, asks).await;
    for back in [true, true, false] {
        case.tab.step_history(back);
        case.say("stands");
    }
}

async fn same(case: &Case<'_>) {
    case.begin().await;
    case.typed("two");
    std::fs::write(case.tab.path(), case.tab.text()).expect("the note");
    until("merge", "same", 5000, || !case.tab.save.modified.get()).await;
    case.say("same");
}

async fn out(case: &Case<'_>) {
    case.begin().await;
    case.typed("two");
    SLOW_WRITE_MS.store(700, Ordering::Relaxed);
    case.app.save_tab(case.tab, false);
    glib::timeout_future(Duration::from_millis(200)).await;
    std::fs::write(case.tab.path(), case.theirs("four")).expect("the note");
    case.typed("three");
    glib::timeout_future(Duration::from_millis(200)).await;
    case.say("out");
    SLOW_WRITE_MS.store(0, Ordering::Relaxed);
    let merged = || case.tab.text().contains("four theirs");
    until("merge", "out", 5000, merged).await;
    case.say("out_landed");
    case.saved("out").await;
}

async fn own(case: &Case<'_>) {
    case.begin().await;
    case.typed("two");
    std::fs::write(case.tab.path(), case.theirs("four")).expect("the note");
    case.app.rewritten(case.tab);
    let merged = || case.tab.text().contains("four theirs");
    until("merge", "own", 5000, merged).await;
    case.saved("own").await;
}

/// The writer stops halfway for `hold` ms, and a save is tried meanwhile.
async fn half(case: &Case<'_>, hold: u64) {
    let name = if hold < 2000 { "paused" } else { "stuck" };
    case.begin().await;
    let text = case.theirs("four");
    let (first, rest) = text.split_at(text.find("three").expect("the word"));
    case.typed("two");
    let mut writer = std::fs::File::create(case.tab.path()).expect("the note");
    writer.write_all(first.as_bytes()).expect("the note");
    case.app.save_tab(case.tab, false);
    glib::timeout_future(Duration::from_millis(500)).await;
    case.say(name);
    if name == "stuck" {
        let t = Instant::now();
        until("merge", name, hold, || case.tab.alert().is_some()).await;
        println!("bench merge_ms stuck {:.0}", ms_since(t) + 500.0);
    }
    writer.write_all(rest.as_bytes()).expect("the note");
    drop(writer);
    glib::timeout_future(Duration::from_millis(300)).await;
    case.say(&format!("{name}_closed"));
    if name == "paused" {
        case.saved(name).await;
    }
}

async fn crlf(case: &Case<'_>) {
    case.begin().await;
    let text = case.file().replace('\n', "\r\n");
    std::fs::write(case.tab.path(), &text).expect("the note");
    let read = || case.tab.line_ending() == "CRLF";
    until("merge", "crlf", 5000, read).await;
    case.typed("two");
    let text = text.replacen("\r\nfour\r\n", "\r\nfour theirs\r\n", 1);
    std::fs::write(case.tab.path(), &text).expect("the note");
    let merged = || case.tab.text().contains("four theirs");
    until("merge", "crlf", 5000, merged).await;
    case.saved("crlf").await;
    let file = case.file();
    println!(
        "bench merge crlf lines={}",
        file.matches('\n').count() == file.matches("\r\n").count()
    );
}

async fn code(case: &Case<'_>) {
    // Beside the line the other side changes, and left in the buffer by the save.
    let buffer = &case.tab.buffer;
    buffer.insert(&mut buffer.iter_at_line(1).expect("a line"), "    ");
    case.saved("spaces").await;
    case.typed("three");
    let text = format!("one theirs\n{}", case.file().split_once('\n').unwrap().1);
    std::fs::write(case.tab.path(), text).expect("the code");
    let merged = || case.tab.text().contains("one theirs");
    until("merge", "code", 5000, merged).await;
    case.saved("code").await;
    let spaces = case.tab.text().lines().nth(1).map(str::len);
    println!("bench merge code spaces={spaces:?}");
}
