//! `ACCENT_BENCH_CLIP`: web pages clipped into notes, off a server of the drill's own (DESIGN.md,
//! Notes).

use super::git::xtest;
use super::pdf_remote::press_toast;
use super::*;
use crate::clip::serve;

/// The page clipped, as a journal's names its paper.
const PAPER: &str = r#"<!doctype html><html><head><title>Journal | Paper</title>
<meta property="og:title" content="Qubits: a [[review]]">
<meta property="og:description" content="What is known, and *what is not*.">
<meta name="citation_author" content="Ada Doe"><meta name="citation_author" content="Sam Jones">
<meta property="article:published_time" content="2024-05-06T07:08:09Z">
<meta name="citation_doi" content="10.1234/qubits">
<meta name="citation_pdf_url" content="https://example.org/qubits.pdf">
</head><body><nav>Journal</nav><article><h1>Qubits: a [[review]]</h1>
<p>See <a href="fig/1">Figure 1</a>, not <a href="accent://task/1">this</a>.</p>
<pre class="language-search">path:refs</pre></article></body></html>"#;

/// See `ACCENT_BENCH_CLIP` in `mod.rs`.
pub(super) fn bench_clip(app: &Rc<App>) {
    scratch_only(app, "ACCENT_BENCH_CLIP");
    let app = app.clone();
    glib::spawn_future_local(async move {
        until("clip", "reconciled", 30_000, || app.reconciled.get()).await;
        if drill(&app).await.is_none() {
            println!("bench clip gave up, toasts {:?}", app.toasts.shown());
        }
        bench_quit(&app);
    });
}

async fn drill(app: &Rc<App>) -> Option<()> {
    const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n";
    let (site, _requests) = serve(vec![
        ("200 OK", HTML, PAPER.into()),
        ("200 OK", HTML, PAPER.into()),
        (
            "200 OK",
            "Content-Type: application/pdf\r\n",
            b"%PDF-1.4".to_vec(),
        ),
        ("403 Forbidden", HTML, Vec::new()),
    ]);
    let vault = app.vault()?.clone();
    let port = site.rsplit(':').next()?;
    let plain = |text: &str| text.replace(&site, "SITE").replace(port, "PORT");
    let read = |rel: &str| plain(&vault.read(rel).map_or_else(|e| e.to_string(), |r| r.0));
    let links = format!("# Links\n\n[the paper]({site}/paper?utm_source=feed#top)\n");
    vault.write_file("links.md", links.as_bytes()).ok()?;
    vault.write_file("refs.bib", b"% Mine\n").ok()?;
    // The bibliography the pane shows is the one a DOI is offered to.
    opened_tab(app, "clip", "refs.bib", 5000).await?;
    let shown = || app.bibliography.get()?.path();
    until("clip", "the bibliography", 5000, shown).await?;

    app.toasts.dismiss_all();
    // Clip Link… with the caret in a note's web link, whose address the dialog takes.
    let tab = opened_tab(app, "clip", "links.md", 5000).await?;
    tab.buffer.place_cursor(&tab.buffer.iter_at_offset(15));
    WidgetExt::activate_action(&app.window, "win.clip-link", None).ok()?;
    let (dialog, entry) = asked(app).await?;
    let can = || dialog.is_response_enabled(crate::dialogs::CONFIRM);
    println!("bench clip dialog {:?} can={}", plain(&entry.text()), can());
    let typed = entry.text();
    entry.set_text("no address");
    println!("bench clip dialog \"no address\" can={}", can());
    entry.set_text(&typed);
    dialog.emit_by_name::<()>("response", &[&crate::dialogs::CONFIRM]);
    dialog.force_close();
    let front = |not: &str| {
        let rel = app.active()?.rel();
        (rel != not).then_some(rel)
    };
    let note = until("clip", "the note", 10_000, || front("links.md")).await?;
    say(app, "clipped", 2).await;
    println!("bench clip note {note}\n{}", quoted(&read(&note)));
    let made = "Templates/Clip.md";
    println!("bench clip template {made}\n{}", quoted(&read(made)));
    press_toast(app, "Open Template");
    until("clip", "the template", 5000, || app.tab_for(made)).await?;
    press_toast(app, "Add Reference…");
    let reference = until("clip", "the reference", 5000, || {
        app.window.visible_dialog()
    })
    .await?;
    let mut fields = Vec::new();
    entries(reference.upcast_ref(), &mut fields);
    println!("bench clip reference {fields:?}");
    reference.force_close();
    until("clip", "no dialog", 5000, || {
        app.window.visible_dialog().is_none()
    })
    .await?;
    app.toasts.dismiss_all();

    // The address again, its tracking parameter another: the note there is, and Clip Again.
    let again = accent_core::clip::address(&format!("{site}/paper?utm_source=mail"))?;
    until("clip", "the index", 5000, || vault.clipped(&again).ok()?).await?;
    app.clip(&again, None, false);
    until("clip", "the note again", 5000, || {
        front(made).filter(|rel| *rel == note)
    })
    .await?;
    say(app, "before", 1).await;
    press_toast(app, "Clip Again");
    let second = until("clip", "the second note", 10_000, || front(&note)).await?;
    println!(
        "bench clip second {second} same={}",
        read(&second) == read(&note)
    );
    app.toasts.dismiss_all();

    // What is no page, and a page that is not given.
    app.clip(&format!("{site}/paper.pdf"), None, false);
    say(app, "pdf", 1).await;
    app.clip(&format!("{site}/refused"), None, false);
    say(app, "refused", 1).await;
    press_toast(app, "Clip Address Only");
    let bare = until("clip", "the address's note", 10_000, || front(&second)).await?;
    println!("bench clip bare {}\n{}", plain(&bare), quoted(&read(&bare)));
    app.toasts.dismiss_all();

    // A server that takes the connection and never answers, stopped from the status bar.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
    app.clip(
        &format!("http://{}/", silent.local_addr().ok()?),
        None,
        false,
    );
    // A walk of the vault still under way has the line first.
    let line = || Some(app.statusbar.progress_text()).filter(|line| line.starts_with("Fetching"));
    let line = until("clip", "the line", 10_000, line).await?;
    app.statusbar.transfer_stop().emit_clicked();
    println!("bench clip fetching {line:?}");
    say(app, "stopped", 1).await;

    // Preview's menu on the link.
    opened_tab(app, "clip", "links.md", 5000).await?;
    super::preview::beside(app).await;
    let point = || {
        let rendered = super::preview::shown(app)?;
        let page = rendered.preview();
        (page.as_ref().filter(|p| p.settled())?).point_of("the paper")
    };
    // The link where it stays, once the panes are laid out side by side.
    let last = Cell::new(None);
    let still = || point().filter(|at| last.replace(Some(*at)) == Some(*at));
    until_every("clip", "the preview", 10_000, 300, First::Sleep, still).await?;
    let (x, y) = last.get()?;
    let (sx, sy) = app.window.surface_transform();
    xtest(&format!("move {} {}; focus; down 3; up 3", x + sx, y + sy)).await;
    let menu = || {
        find_widget(app.window.upcast_ref(), &|w| {
            w.is::<gtk::PopoverMenu>() && w.is_visible()
        })
    };
    let menu = until("clip", "the menu", 5000, menu).await?;
    let model = menu.downcast_ref::<gtk::PopoverMenu>()?.menu_model()?;
    println!("bench clip menu {:?}", fileops::labels(&model));
    let target = format!("{site}/paper?utm_source=feed#top").to_variant();
    menu.activate_action("link.clip", Some(&target)).ok()?;
    let (dialog, entry) = asked(app).await?;
    println!("bench clip menu_dialog {:?}", plain(&entry.text()));
    dialog.force_close();
    for dir in ["", "Templates"] {
        let mut files: Vec<String> = (std::fs::read_dir(app.root().join(dir)).ok()?.flatten())
            .map(|file| file.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        println!("bench clip files {dir:?} {}", plain(&format!("{files:?}")));
    }
    Some(())
}

/// Clip Link's dialog once it is up, and its address entry.
async fn asked(app: &Rc<App>) -> Option<(adw::AlertDialog, gtk::Entry)> {
    let dialog = || {
        app.window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
    };
    let dialog = until("clip", "the dialog", 5000, dialog).await?;
    let entry = find_widget(&dialog.extra_child()?, &|w| w.is::<gtk::Entry>())?;
    Some((dialog, entry.downcast().ok()?))
}

/// Print the toasts, once `count` stand, as `case`.
async fn say(app: &Rc<App>, case: &str, count: usize) {
    until("clip", case, 10_000, || app.toasts.shown().len() >= count).await;
    println!("bench clip toasts {case} {:?}", app.toasts.shown());
    if case == "pdf" {
        app.toasts.dismiss_all();
    }
}

/// What every entry under `at` holds, in order, the empty ones left out.
fn entries(at: &gtk::Widget, out: &mut Vec<String>) {
    if let Some(entry) = at.downcast_ref::<gtk::Entry>() {
        out.extend(Some(entry.text().to_string()).filter(|text| !text.is_empty()));
    }
    let mut child = at.first_child();
    while let Some(widget) = child {
        entries(&widget, out);
        child = widget.next_sibling();
    }
}

/// `text` as the drill's own lines.
fn quoted(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(|l| format!("bench clip | {l}")).collect();
    lines.join("\n")
}
