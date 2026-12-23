//! `ACCENT_BENCH_CONFIG`: `config.toml` as a hand leaves it. `=reread`: a file that stops parsing
//! is told once in a toast, and told again once it went back to what accent wrote and broke a
//! second time. `=aside`: a `config.toml.broken` naming `agent_dirs` raises the window's banner,
//! whose button opens it beside `config.toml`, while the vault has no limit of its own, and the
//! banner goes once the file is deleted and stays down for one that names none.

use super::*;

pub(super) fn bench_config(app: &Rc<App>, step: &str) {
    let (app, step) = (app.clone(), step.to_string());
    glib::spawn_future_local(async move {
        match step.as_str() {
            "reread" => reread(&app).await,
            "aside" => aside(&app).await,
            _ => eprintln!("ACCENT_BENCH_CONFIG=reread|aside"),
        }
        bench_quit(&app);
    });
}

async fn reread(app: &Rc<App>) {
    let Some(shell) = app.shell.upgrade() else {
        return;
    };
    // A file accent wrote, so that putting its bytes back is the known content.
    let flipped = !app.config.borrow().minimap;
    app.config.borrow_mut().minimap = flipped;
    app.config_changed();
    shell.flush_config();
    let file = accent_core::config::config_path();
    let written = std::fs::read(&file).unwrap_or_default();
    let told = app.toasted.get();
    let toasts = || app.toasted.get() - told;
    let broken = || shell.config_broken.get();
    let _ = std::fs::write(&file, "agent_dirs = [");
    until("config", "broken", 5000, || broken() && toasts() == 1).await;
    println!(
        "bench config broken broken={} toasts={}",
        broken(),
        toasts()
    );
    let _ = std::fs::write(&file, &written);
    until("config", "restored", 5000, || !broken()).await;
    println!(
        "bench config restored broken={} toasts={}",
        broken(),
        toasts()
    );
    let _ = std::fs::write(&file, "agent_dirs = [");
    until("config", "broken_again", 5000, || toasts() == 2).await;
    println!(
        "bench config broken_again broken={} toasts={}",
        broken(),
        toasts()
    );
    let _ = std::fs::write(&file, &written);
}

async fn aside(app: &Rc<App>) {
    let aside = accent_core::config::broken_path();
    let banner = || {
        find_widget(app.window.upcast_ref(), &|w| {
            w.downcast_ref::<adw::Banner>()
                .is_some_and(|b| b.title().contains("config.toml.broken"))
        })
        .and_downcast::<adw::Banner>()
    };
    let shown = || banner().is_some_and(|b| b.is_revealed());
    let says = |step: &'static str, on: bool| async move {
        until("config", step, 5000, || shown() == on).await;
        println!("bench config aside {step} shown={}", shown());
    };
    says("start", true).await;
    if let Some(banner) = banner() {
        banner.emit_by_name::<()>("button-clicked", &[]);
    }
    let names = || {
        let docs = app.docs();
        let names = docs
            .iter()
            .map(|d| d.key().rsplit('/').next().unwrap_or("").to_string());
        names.collect::<Vec<_>>()
    };
    until("config", "opened", 5000, || names().len() == 2).await;
    println!("bench config aside opened {:?}", names());
    let key = app
        .vault()
        .map(|v| v.key().to_path_buf())
        .unwrap_or_default();
    let limit = |dirs: Option<Vec<String>>| {
        let mut entry = app.config.borrow().vault(&key);
        entry.agent_dirs = dirs;
        app.config.borrow_mut().set_vault(&key, entry);
        app.config_changed();
    };
    limit(Some(Vec::new()));
    says("limited", false).await;
    limit(None);
    says("unlimited", true).await;
    let _ = std::fs::remove_file(&aside);
    says("deleted", false).await;
    let _ = std::fs::write(&aside, "recent_vaults = [ oops");
    // Past the monitor's rate limit, so a banner that came up would be up.
    glib::timeout_future(Duration::from_millis(1500)).await;
    println!("bench config aside plain shown={}", shown());
    let _ = std::fs::write(&aside, "agent_dirs = [");
    says("named", true).await;
}
