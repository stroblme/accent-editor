//! A host's shell while its tab waits for it (DESIGN.md, Loading): what the tab shows from the
//! moment it is up until the shell's screen is in it.

use super::*;
use crate::terminal::{Run, Sandbox, Term};
use vte4::TerminalExt as _;

/// `ACCENT_BENCH_HOLD=remote` then `waited` on one scratch state, on a remote vault whose host
/// takes the seconds in `$HOME/ssh-wait` for every command (`build-aux/fake-ssh.sh`) and for each
/// new shell's first prompt, where a real host takes its own time. `remote`: a new shell, one whose
/// command prints nothing, one that is there at once, one on the host `down`, which cannot
/// be reached, tried again, and the first one's link lost and back. `waited`: the shell the session
/// put back behind another, switched to. Each prints what its tab showed in turn, `blank`,
/// `spinner` or `text`, and when.
pub(super) fn bench_shell_loading(app: &Rc<App>, back: bool) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        until("hold", "reconciled", 60_000, || app.reconciled.get()).await;
        let Some(at) = app
            .vault()
            .and_then(|v| Some(v.remote()?.url().to_string()))
        else {
            println!("bench hold remote needs a remote vault");
            return bench_quit(&app);
        };
        match back {
            true => waited(&app).await,
            false => remote(&app, &at).await,
        }
        if let Some(gtk_app) = app.window.application() {
            gtk_app.activate_action("quit", None);
        }
    });
}

/// Have the fake host take `secs` for each command from here on.
fn slow(secs: &str) {
    let _ = std::fs::write(glib::home_dir().join("ssh-wait"), secs);
}

/// The shell opened last, once `open` has opened it.
fn opened(app: &Rc<App>, open: impl FnOnce()) -> Option<Rc<Term>> {
    open();
    app.terminals().last().cloned()
}

/// Switch to `term`'s tab.
fn to_front(app: &Rc<App>, term: &Term) {
    if let Some(pane) = app.pane_of(&term.page) {
        pane.tabs.set_selected_page(&term.page);
    }
}

async fn remote(app: &Rc<App>, at: &str) {
    slow("1");
    let Some(first) = opened(app, || app.open_terminal_named(at)) else {
        return println!("bench hold remote no_tab");
    };
    watch("new", &first).await;

    let silent = opened(app, || {
        let shell = accent_api::ssh::parse(at).map_err(|e| e.to_string());
        let run = Run::new("Silent".into(), "exec sleep 60".into(), Sandbox::Off);
        if let Ok(shell) = shell.and_then(|at| app.remote_shell(at)) {
            let key = crate::terminal::new_key();
            app.open_term(key, shell, Opened::Kept, None, Some(run));
        }
    });
    if let Some(silent) = silent {
        watch("silent", &silent).await;
        app.close_page(&silent.page);
    }

    slow("0");
    // Its screen comes within the 160 ms and no spinner with it, or on a loaded machine after them,
    // where one is right once they are over.
    let asked = Instant::now();
    if let Some(quick) = opened(app, || app.open_terminal_named(at)) {
        let up = asked.elapsed().as_millis();
        let (seen, line) = seen(&quick).await;
        let right = match seen[..] {
            [("blank", _), ("text", _)] => true,
            [("blank", _), ("spinner", ms), ("text", _)] => up + ms >= 160,
            _ => false,
        };
        println!("{}", line("quick"));
        println!("bench hold quick right={right}");
        app.close_page(&quick.page);
    }

    slow("1");
    if let Some(down) = opened(app, || app.open_terminal_named("ssh://down/")) {
        watch("down", &down).await;
        println!("bench hold down {:?}", text(&down).trim());
        down.reopen();
        watch("down_again", &down).await;
        app.close_page(&down.page);
    }

    // The link going, as VTE hands over ssh's 255.
    to_front(app, &first);
    first.view.feed_child(b" echo old-$((40 + 2))\n");
    until("hold", "marker", 20_000, || text(&first).contains("old-42")).await;
    first
        .view
        .emit_by_name::<()>("child-exited", &[&(255 << 8)]);
    first.reopen();
    glib::timeout_future(Duration::from_millis(500)).await;
    println!(
        "bench hold lost old_screen={} spinner={}",
        text(&first).contains("old-42"),
        spins(&first)
    );
    // The replay, which lands some time after the reset ahead of it on a slow link.
    until("hold", "back", 60_000, || {
        let text = text(&first);
        !text.contains("[Lost") && text.contains("old-42")
    })
    .await;
    println!("bench hold back spinner={}", spins(&first));

    // In front of the first one, for `waited` to switch from.
    if let Some(front) = opened(app, || app.open_terminal_named(at)) {
        watch("front", &front).await;
    }
}

/// The shell behind the one in front, which attaches once it is switched to.
async fn waited(app: &Rc<App>) {
    let behind = || {
        app.terminals()
            .into_iter()
            .find(|term| !term.view.is_mapped())
    };
    until("hold", "restored", 60_000, || behind().is_some()).await;
    // Its host made ready meanwhile, so what is left is the attach.
    glib::timeout_future(Duration::from_secs(5)).await;
    slow("1");
    if let Some(term) = behind() {
        println!("bench hold behind spinner={}", spins(&term));
        to_front(app, &term);
        watch("switched", &term).await;
    }
}

fn text(term: &Term) -> String {
    let text = term.view.text_format(vte4::Format::Text);
    text.map(|text| text.to_string()).unwrap_or_default()
}

/// Whether a spinner is on screen over `term`, and the terminal under it, its cursor say, is not.
fn spins(term: &Term) -> bool {
    term.view.opacity() == 0.0
        && find_widget(&term.page.child(), &|w| {
            w.is::<adw::Spinner>() && w.is_mapped()
        })
        .is_some()
}

/// Print what `term`'s tab shows in turn, and when.
async fn watch(case: &str, term: &Term) {
    println!("{}", seen(term).await.1(case));
}

/// What `term`'s tab shows in turn and the ms each came at, until text has been up for 2 s or
/// nothing for 5, and the lines saying so.
async fn seen(term: &Term) -> (Vec<(&'static str, u128)>, impl Fn(&str) -> String + use<>) {
    let (t, mut last) = (Instant::now(), Instant::now());
    let mut seen: Vec<(&str, u128)> = Vec::new();
    let settled = |shows: Option<&(&str, u128)>| match shows {
        Some(("text", _)) => Duration::from_secs(2),
        Some(("blank", _)) => Duration::from_secs(5),
        _ => Duration::MAX,
    };
    while t.elapsed() < Duration::from_secs(60) && last.elapsed() < settled(seen.last()) {
        let shows = match text(term).trim().is_empty() {
            _ if spins(term) => "spinner",
            _ if term.view.opacity() == 0.0 => "blank",
            true => "blank",
            false => "text",
        };
        if seen.last().is_none_or(|(last, _)| *last != shows) {
            seen.push((shows, t.elapsed().as_millis()));
            last = Instant::now();
        }
        glib::timeout_future(Duration::from_millis(5)).await;
    }
    let found = seen.clone();
    let line = move |case: &str| {
        let shown: Vec<&str> = found.iter().map(|(shows, _)| *shows).collect();
        format!("bench hold {case} {shown:?}\nbench hold ms {case} {found:?}")
    };
    (seen, line)
}
