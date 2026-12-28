//! A Rust program built and debugged through the window's own commands
//! (`ACCENT_BENCH_DEBUG_RUST`).

use super::debug::{arguments, exit_code, paused_line, program_tab, shown, text};
use super::*;

/// How long each step may take, in ms: cargo builds in some.
const WAIT: u64 = 60_000;

/// What the Debug Console is asked while the program is paused.
const REPL: &str = "value * 2";

/// Typed as the program's arguments, the second of which `main` prints: a test is given none.
const ARGUMENTS: &str = "--size \"a b\"";

/// A build script that never ends, which says it runs by the file `building`.
const ENDLESS: &str = "fn main() {
    std::fs::write(\"building\", \"\").unwrap();
    std::thread::sleep(std::time::Duration::from_secs(600));
}
";

/// `ACCENT_BENCH_DEBUG_RUST=<folder>` debugs the cargo project `make drills` writes to `<folder>`,
/// whose `double(value)` sets `twice` for its `main`, and prints what the window shows as `bench
/// debug_rust …`: the build in the strip and the console, the stop, its calls, values and the
/// console's answers, a hover on a variable and none on a function, the step, the end, the test the
/// caret is in at its panic and run without the debugger, neither given the program's arguments, a build that fails, one stopped, and
/// Run Without Debugging. Under `ACCENT_BENCH_SHOTS=<dir>` it saves
/// the window there at each.
pub(super) fn bench_debug_rust(app: &Rc<App>, folder: &str) {
    scratch_only(app, "ACCENT_BENCH_DEBUG_RUST");
    let (app, folder) = (app.clone(), folder.to_string());
    glib::spawn_future_local(async move {
        if walk(&app, &folder).await.is_none() {
            println!("bench debug_rust toasts {:?}", app.toasts.shown());
            println!("bench debug_rust console {:?}", console(&app));
        }
        bench_quit(&app);
    });
}

async fn walk(app: &Rc<App>, folder: &str) -> Option<()> {
    let act = |action: &str| {
        let _ = WidgetExt::activate_action(&app.window, action, None);
    };
    let ended = || !app.debugger.running();
    let main = format!("{folder}/src/main.rs");
    app.open_path(&main);
    let opened = || app.tab_for(&main).filter(|tab| tab.buffer.char_count() > 0);
    let tab = until("tab", opened).await?;
    let source = tab.text();
    // The line it is paused on, once its values are shown.
    let paused = || {
        let line = paused_line(&tab).filter(|_| !shown(app).2.is_empty())?;
        let values = app.debugger.inline_values().into_iter();
        // How much of a value cut short is there is the font's to say.
        let values = values.map(|value| match value.strip_suffix('…') {
            Some(cut) => format!(
                "{}, …",
                cut.rsplit_once(", ").map_or("", |(whole, _)| whole)
            ),
            None => value,
        });
        let values = values.collect::<Vec<_>>().join(" | ");
        (!values.is_empty()).then_some((line, values))
    };
    let line = |of: &str| source.lines().position(|l| l.contains(of)).unwrap_or(0) as u32;
    app.toggle_breakpoint(&tab, line("let twice"));
    let field = app.sidebar.get().and_then(|s| s.debug_arguments());
    field?.0.set_text(ARGUMENTS);
    println!("bench debug_rust arguments {}", arguments(app).join(" | "));
    let python = app.sidebar.get().and_then(|s| s.python_button());
    println!("bench debug_rust python {}", python.is_some());

    act("win.debug-start");
    println!("bench debug_rust strip {}", shown(app).0);
    // VTE takes in what a console behind another tab is fed only once that is shown.
    until("console", || app.console()).await?;
    act("win.debug-console");
    let compiling = || console(app).contains("Compiling").then_some(());
    until("build", compiling).await?;
    shot(app, "building").await;
    let (at, values) = until("stopped", paused).await?;
    let (_, calls, locals, _, why) = shown(app);
    println!("bench debug_rust stopped {} {why}", at + 1);
    println!("bench debug_rust calls {}", calls.join(" | "));
    println!("bench debug_rust locals {}", locals.join(" "));
    println!("bench debug_rust inline {values}");
    let titles = app.terminals().into_iter().map(|t| t.page.title());
    let titles: Vec<_> = titles.map(String::from).collect();
    println!("bench debug_rust tabs {}", titles.join(" | "));
    let exceptions = app.debugger.exceptions_in("rust").into_iter();
    let exceptions: Vec<_> = exceptions.map(|e| (e.label, e.on)).collect();
    println!("bench debug_rust exceptions {exceptions:?}");
    shot(app, "paused").await;

    act("win.debug-console");
    app.console_typed(&format!("{REPL}\r"));
    let said = until("repl", || answer(app, REPL)).await?;
    println!("bench debug_rust repl {said}");
    app.console_typed("val");
    app.console_typed("\t");
    let completed = || console(app).trim_end().ends_with("\n> value");
    until("complete", completed).await?;
    app.console_typed("\r");
    let said = until("completed", || answer(app, "value")).await?;
    println!("bench debug_rust complete {said}");
    shot(app, "console").await;

    let hover = |line: u32, name: &str| {
        let column = source.lines().nth(line as usize)?.find(name)?;
        let start = tab.buffer.iter_at_line_offset(line as i32, column as i32)?;
        crate::hover::value_of(&tab, &start)
    };
    let (name, asked) = hover(at, "value")?;
    let value = asked.await.map(|value| value.result);
    println!("bench debug_rust hover {name} {value:?}");
    let function = hover(line("double(21)"), "double");
    println!("bench debug_rust hover double {}", function.is_some());

    act("win.debug-step-over");
    let stepped = || paused().filter(|(now, _)| *now != at);
    let (at, values) = until("step", stepped).await?;
    println!("bench debug_rust step {} {values}", at + 1);
    act("win.debug-continue");
    until("end", ended).await?;
    act("win.debug-console");
    let code = until("exit code", || exit_code(&console(app))).await?;
    println!("bench debug_rust ended {code}");
    let total = || output(app, "total ");
    println!("bench debug_rust output {}", until("output", total).await?);

    // The test the caret is in, which panics, with a call of the vault's selected.
    app.reveal_page(&tab.page);
    app.toggle_breakpoint(&tab, line("let twice"));
    let failing = line("assert_eq!(four");
    let start = tab.buffer.iter_at_line(failing as i32)?;
    tab.buffer.place_cursor(&start);
    println!(
        "bench debug_rust test arguments {}",
        arguments(app).join(" | ")
    );
    act("win.debug-start");
    let panicked = || paused_line(&tab).filter(|now| *now == failing);
    until("panic", panicked).await?;
    let calls = || Some(shown(app).1).filter(|calls| !calls.is_empty());
    let calls = until("calls", calls).await?;
    println!("bench debug_rust test {}", shown(app).4);
    println!("bench debug_rust test calls {}", calls.join(" | "));
    let test = program_tab(app)?.page.title();
    println!("bench debug_rust test tab {test}");
    shot(app, "panic").await;
    act("win.debug-continue");
    until("test end", ended).await?;
    act("win.debug-console");
    let code = until("test code", || exit_code(&console(app))).await?;
    println!("bench debug_rust test ended {code}");
    app.reveal_page(&tab.page);
    act("win.debug-run");
    // The terminal shows the session's own run until cargo's begins.
    until("test run", || output(app, "     Running")).await?;
    let ran = until("test result", || output(app, "test result")).await?;
    let (ran, _) = ran.split_once(" filtered out").unwrap_or((&ran, ""));
    println!("bench debug_rust test run {ran}");

    app.reveal_page(&tab.page);
    tab.buffer.set_text("fn main() { nothing() }\n");
    act("win.debug-start");
    until("no build", ended).await?;
    let error = || {
        let said = console(app);
        let line = said.lines().find(|line| line.starts_with("error"))?;
        Some(line.trim_end().to_string())
    };
    println!("bench debug_rust failed {}", until("error", error).await?);
    let front = app.console().is_some_and(|term| term.page.is_selected());
    let toasts = app.toasts.shown();
    let toast = toasts.iter().find(|toast| toast.starts_with("Cannot"));
    println!("bench debug_rust failed console={front} {toast:?}");
    shot(app, "failed").await;

    app.reveal_page(&tab.page);
    tab.buffer.set_text(&source);
    let project = app.root().join(folder);
    let script = project.join("build.rs");
    std::fs::write(&script, ENDLESS).ok()?;
    act("win.debug-start");
    let building = || project.join("building").exists();
    until("build script", building).await?;
    act("win.debug-stop");
    until("stopped build", ended).await?;
    println!("bench debug_rust stopped building {}", shown(app).0);
    std::fs::remove_file(&script).ok()?;

    act("win.debug-run");
    let total = until("run", total).await?;
    let exited = until("run end", || output(app, "[Exited with")).await?;
    let session = app.debugger.running();
    println!("bench debug_rust run {total} {exited} session={session}");
    shot(app, "run").await;
    Some(())
}

async fn until<R: Ready>(what: &str, ready: impl Fn() -> R) -> Option<R::Found> {
    super::until("debug_rust", what, WAIT, ready).await
}

/// The Debug Console's text.
fn console(app: &App) -> String {
    app.console().map(|term| text(&term)).unwrap_or_default()
}

/// The line the console printed under `asked`, once it has: under the plain prompt.
fn answer(app: &App, asked: &str) -> Option<String> {
    let said = console(app).replace("\n> ", "\n>>> ");
    super::debug::answer(&said, asked)
}

/// The line of the program's terminal that starts with `start`. VTE says that a program behind
/// another tab ended only once that is shown.
fn output(app: &Rc<App>, start: &str) -> Option<String> {
    let program = program_tab(app)?;
    app.reveal_page(&program.page);
    let said = text(&program);
    let line = said.lines().find(|line| line.starts_with(start))?;
    Some(line.trim_end().to_string())
}

async fn shot(app: &App, name: &str) {
    if let Ok(dir) = std::env::var("ACCENT_BENCH_SHOTS") {
        glib::timeout_future(Duration::from_millis(600)).await;
        super::minimap::window_png(&app.window, &Path::new(&dir).join(format!("{name}.png")));
    }
}
