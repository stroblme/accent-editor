//! `ACCENT_BENCH_CONFIG`: `config.toml` as a hand leaves it. `=reread`: a file that stops parsing
//! is told once in a toast, and told again once it went back to what accent wrote and broke a
//! second time.

use super::*;

pub(super) fn bench_config(app: &Rc<App>, step: &str) {
    let (app, step) = (app.clone(), step.to_string());
    glib::spawn_future_local(async move {
        match step.as_str() {
            "reread" => reread(&app).await,
            _ => eprintln!("ACCENT_BENCH_CONFIG=reread"),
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
