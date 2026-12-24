//! A folder outside the vault in the Files pane: listed under its heading, kept fresh, opened
//! from, searched and taken out again by its ×.

use super::git::xtest;
use super::*;

/// `ACCENT_BENCH_OUTSIDE=<dir>` prints the item after Open File… on the primary menu (`menu`),
/// shows the folder `<dir>`, outside the vault, through Open Folder… with its chooser's pick
/// handed over, and prints the rows under its heading once listed, each as its name below
/// `<dir>`, its kind, `i` where search reaches it and `-dim` where it is drawn dimmed (`listed`),
/// and the row `Down` selects from the vault's last, `notes`, through XTEST (`down`). Then it
/// writes `<dir>/fresh.md` and prints whether its row came within a second (`relisted`), opens
/// `<dir>/a.md` from its row and prints the tab's key (`opened`), searches for `zorblatoutside`
/// and prints the Search pane's rows (`search`), follows a shell's link to `<dir>/sub`, which is
/// revealed in the folder listed (`nested`), shows the vault's `notes` through Open Folder… and
/// the folder holding the vault, which reveals the one and refuses the other (`vault`), reveals
/// `<dir>/a.md` from its tab (`reveal`), follows a note's link to `<dir>/sub` in the preview
/// (`preview`) and the same link in a notebook's markdown cell (`cell`), prints the page a PDF
/// opens at, which it writes in HOME, from each and from the editor, by a path from home (`page`),
/// an absolute one (`absolute`) and a wikilink's (`wikilink`), and the line a link to a heading of
/// a note there puts the caret on (`heading`), and last clicks the folder's × through XTEST and
/// prints whether the heading and the folder are gone (`removed`). Run it under a scratch HOME.
pub(super) fn bench_outside(app: &Rc<App>, dir: &str) {
    let app = app.clone();
    let dir = std::fs::canonicalize(dir).map_or(dir.to_string(), |d| d.display().to_string());
    glib::spawn_future_local(async move {
        let Some(tree) = app.tree.get() else {
            println!("bench outside no_tree");
            return bench_quit(&app);
        };
        until("outside", "reconciled", 60_000, || app.reconciled.get()).await;
        let labels = app
            .menu
            .menu_model()
            .map_or_else(Vec::new, |m| fileops::labels(&m));
        let after = labels.iter().skip_while(|l| *l != "Open File…").nth(1);
        println!("bench outside menu after_open_file={after:?}");
        let open_folder = |path: &str| {
            *crate::bench::PICKED_FOLDER.lock().unwrap() = Some(path.to_string());
            let _ = WidgetExt::activate_action(&app.window, "win.open-folder", None);
        };
        open_folder(&dir);
        let model = tree.model();
        let listed = || tree::find_row(model, &format!("{dir}/a.md")).is_some();
        if until("outside", "listed", 10_000, listed).await.is_none() {
            return bench_quit(&app);
        }
        glib::timeout_future(Duration::from_millis(300)).await;
        let rows = || {
            let drawn = super::folders::drawn_rows(tree.view());
            (0..model.n_items())
                .filter_map(|i| model.item(i).and_downcast::<gtk::TreeListRow>())
                .filter_map(|row| row.item().as_ref().and_then(tree::decode))
                .filter(|row| row.outside && row.kind != tree::HEADER)
                .map(|row| {
                    let dim = drawn.iter().any(|(rel, dim)| *rel == row.rel && *dim);
                    let name = match row.rel.strip_prefix(&dir) {
                        Some(below) => format!("~{below}"),
                        None => row.rel.clone(),
                    };
                    format!(
                        "{name}:{}{}{}",
                        row.kind,
                        if row.indexed { "i" } else { "" },
                        if dim { "-dim" } else { "" }
                    )
                })
                .collect::<Vec<_>>()
        };
        println!("bench outside listed rows={:?}", rows());

        // Down from the vault's last row, through the keyboard.
        let selected = || tree.selected().map(|r| r.rel.replace(&dir, "~"));
        // The window takes the keyboard first, then the row.
        xtest("move 700 450; focus").await;
        tree.reveal("notes");
        glib::timeout_future(Duration::from_millis(300)).await;
        // Its own widget, as a click would give it the keyboard.
        let row = tree::expanders(tree.view()).into_iter().find(|e| {
            let bound = e.list_row().and_then(|r| r.item());
            bound
                .as_ref()
                .and_then(tree::decode)
                .is_some_and(|r| r.rel == "notes")
        });
        if let Some(item) = row.and_then(|e| e.parent()) {
            item.grab_focus();
        }
        let from = selected().unwrap_or_default();
        xtest("key Down").await;
        println!("bench outside down from={from} to={:?}", selected());

        let _ = std::fs::write(format!("{dir}/fresh.md"), "fresh\n");
        let fresh = || tree::find_row(model, &format!("{dir}/fresh.md")).is_some();
        let came = until("outside", "relisted", 1_000, fresh).await.is_some();
        println!("bench outside relisted fresh.md={came}");

        let a = format!("{dir}/a.md");
        if let Some(row) = tree::find_row(model, &a) {
            let _ = tree
                .view()
                .activate_action("list.activate-item", Some(&row.position().to_variant()));
        }
        until("outside", "opened", 5_000, || {
            app.active_key().filter(|k| *k == a)
        })
        .await;
        let key = app.active_key().map(|k| k.replace(&dir, "~"));
        println!("bench outside opened key={key:?}");

        app.show_search("zorblatoutside");
        let found = || {
            let (_, rows, _) = app.sidebar.get()?.search_state();
            rows.iter().any(|r| r == "a.md").then_some(rows)
        };
        let rows_found = until("outside", "search", 5_000, found).await;
        println!("bench outside search rows={rows_found:?}");

        app.open_terminal_link(crate::terminal::FileLink {
            path: format!("{dir}/sub").into(),
            line: None,
            column: None,
            host: false,
            dir: true,
        });
        let sub = format!("{dir}/sub");
        let nested =
            || tree::find_row(model, &format!("{sub}/c.md")).filter(|_| tree.selected().is_some());
        until("outside", "nested", 5_000, nested).await;
        let roots = tree.outside_roots().lock().map_or(0, |r| r.len());
        println!(
            "bench outside nested selected={:?} roots={roots}",
            tree.selected().map(|r| r.rel.replace(&dir, "~"))
        );

        let root = app.root();
        open_folder(&root.join("notes").display().to_string());
        let notes = || tree::find_row(model, "notes/n.md");
        until("outside", "vault", 5_000, notes).await;
        let holding = root
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        app.open_outside_folder(&holding);
        glib::timeout_future(Duration::from_millis(800)).await;
        let roots = tree.outside_roots().lock().map_or(0, |r| r.len());
        println!(
            "bench outside vault selected={:?} roots={roots}",
            tree.selected().map(|r| r.rel)
        );

        // Reveal in Sidebar on the tab of a file from the folder.
        app.open_path(&a);
        until("outside", "front", 5_000, || {
            app.active_key().filter(|k| *k == a)
        })
        .await;
        let _ = WidgetExt::activate_action(&app.window, "win.reveal-in-sidebar", None);
        let revealed = || tree.selected().filter(|r| r.rel == a);
        until("outside", "reveal", 5_000, revealed).await;
        println!(
            "bench outside reveal selected={:?}",
            tree.selected().map(|r| r.rel.replace(&dir, "~"))
        );

        // A note's link climbing out of the vault, clicked in its preview.
        let paper = glib::home_dir().join("paper.pdf").display().to_string();
        let _ = std::fs::write(&paper, super::outline::outlined_pdf());
        let far = glib::home_dir().join("far.md").display().to_string();
        let _ = std::fs::write(&far, "# Far\n\nbody\n\n## Deep End\n");
        let links = [
            ("page", "[x](~/paper.pdf#page=3)".to_string()),
            ("absolute", format!("[x]({paper}#page=3)")),
            ("wikilink", format!("[[{paper}#page=3]]")),
            ("heading", "[x](~/far.md#deep-end)".to_string()),
        ];
        let text = links.iter().map(|(_, link)| format!("\n{link}\n"));
        let text = format!("[sub](../../out/sub)\n{}", text.collect::<String>());
        let _ = std::fs::write(root.join("notes/link.md"), text);
        app.open_path("notes/link.md");
        super::preview::beside(&app).await;
        let followed = match super::native::settled(&app).await {
            Some(rendered) => {
                (rendered.preview().as_ref()).is_some_and(|p| p.follow_url("../../out/sub"))
            }
            None => false,
        };
        let sub_row = || tree.selected().filter(|r| r.rel == sub);
        until("outside", "preview", 5_000, sub_row).await;
        println!(
            "bench outside preview followed={followed} selected={:?}",
            tree.selected().map(|r| r.rel.replace(&dir, "~"))
        );

        // The same link in a notebook's markdown cell, followed from its caret once the tree has
        // moved off the folder.
        app.open_outside_folder(&root.join("notes").display().to_string());
        until("outside", "off sub", 5_000, || {
            tree.selected().filter(|r| r.rel == "notes")
        })
        .await;
        let book = "notes/link.ipynb";
        let cell = |(n, link): (usize, &str)| {
            format!(
                r#"{{"cell_type": "markdown", "id": "c{n}", "metadata": {{}}, "source": ["{link}"]}}"#
            )
        };
        let cells: Vec<String> = std::iter::once("[x](../../out/sub)")
            .chain(links.iter().map(|(_, link)| link.as_str()))
            .enumerate()
            .map(cell)
            .collect();
        let cells = format!(
            r#"{{"cells": [{}], "metadata": {{}}, "nbformat": 4, "nbformat_minor": 5}}"#,
            cells.join(", ")
        );
        let _ = std::fs::write(root.join(book), cells);
        app.open_path(book);
        let opened = || app.doc_for(book).and_then(|d| d.notebook().cloned());
        if let Some(tab) = until("outside", "notebook", 5_000, opened).await {
            tab.bench_select(0);
            if let Some(view) = tab.bench_view(0) {
                let buffer = view.buffer();
                buffer.place_cursor(&buffer.iter_at_offset(3));
            }
        }
        app.go_to_definition();
        until("outside", "cell", 5_000, sub_row).await;
        println!(
            "bench outside cell selected={:?}",
            tree.selected().map(|r| r.rel.replace(&dir, "~"))
        );

        // A file outside the vault, opened at the place the link names wherever it is followed.
        let everywhere = (links.iter().enumerate())
            .flat_map(|(n, link)| ["preview", "editor", "cell"].map(|from| (n + 1, link, from)));
        for (n, (what, link), from) in everywhere {
            match from {
                "preview" => {
                    app.open_path("notes/link.md");
                    if let Some(rendered) = super::native::settled(&app).await
                        && let Some(preview) = rendered.preview().as_ref()
                    {
                        preview.follow_nth(n);
                    }
                }
                "editor" => {
                    let note = opened_tab(&app, "outside", "notes/link.md", 5_000).await;
                    if let Some(tab) = note {
                        let at = tab.text().find(link).unwrap_or(0) as i32;
                        tab.buffer.place_cursor(&tab.buffer.iter_at_offset(at + 3));
                    }
                    app.go_to_definition();
                }
                _ => {
                    app.open_path(book);
                    if let Some(tab) = until("outside", "notebook", 5_000, opened).await {
                        tab.bench_select(n);
                        if let Some(view) = tab.bench_view(n) {
                            let buffer = view.buffer();
                            buffer.place_cursor(&buffer.iter_at_offset(3));
                        }
                    }
                    app.go_to_definition();
                }
            }
            let opened = || app.doc_for(&paper).or_else(|| app.doc_for(&far));
            let at = || match opened()? {
                Doc::Pdf(pdf) => Some(pdf.current_page() + 1),
                doc => doc.tab().map(|tab| tab.cursor_line() as usize),
            };
            let place = if *what == "heading" { 5 } else { 3 };
            until("outside", from, 3_000, || at() == Some(place)).await;
            println!("bench outside {what} {from} {:?}", at());
            if let Some(doc) = opened() {
                app.close_page(doc.page());
            }
        }

        // The ×, at the end of the folder's row, clicked as a pointer would.
        app.show_pane("files");
        if let Some(scroller) = tree.view().parent().and_downcast::<gtk::ScrolledWindow>() {
            scroller
                .vadjustment()
                .set_value(scroller.vadjustment().upper());
        }
        glib::timeout_future(Duration::from_millis(500)).await;
        let unlist = tree::expanders(tree.view()).into_iter().find_map(|e| {
            let bound = e.list_row().and_then(|r| r.item());
            let row = bound.as_ref().and_then(tree::decode)?;
            let button = e.child()?.last_child().filter(|b| b.is_visible())?;
            (row.rel == dir).then_some(button)
        });
        let (sx, sy) = app.window.surface_transform();
        let at = unlist.and_then(|b| {
            let middle = graphene::Point::new(b.width() as f32 / 2.0, b.height() as f32 / 2.0);
            b.compute_point(&app.window, &middle)
        });
        match at {
            Some(p) => {
                let (x, y) = (f64::from(p.x()) + sx, f64::from(p.y()) + sy);
                xtest(&format!("move {x} {y}; down; up")).await;
            }
            None => println!("bench outside no_button"),
        }
        let gone = || (!rows().iter().any(|r| r.starts_with('~'))).then_some(());
        until("outside", "removed", 3_000, gone).await;
        let heading = (0..model.n_items())
            .filter_map(|i| model.item(i).and_downcast::<gtk::TreeListRow>())
            .filter_map(|row| row.item().as_ref().and_then(tree::decode))
            .any(|row| row.kind == tree::HEADER);
        let roots = tree.outside_roots().lock().map_or(0, |r| r.len());
        println!("bench outside removed heading={heading} roots={roots}");
        bench_quit(&app);
    });
}
