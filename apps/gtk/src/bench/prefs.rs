//! The Preferences drill.

use super::*;

/// Time five Preferences presentations, the fourth after another vault was opened, which needs no
/// new page, and the fifth after a value it shows moved: `open_ms`, `first_frame_ms`, frame count,
/// `worst_frame_ms`, total `layout_ms` and median `paint_ms`. Cairo paints the
/// whole window in software under Xvfb. Verify external config changes update
/// the retained dialog while closed or open, and Restore Defaults reuses it.
pub(super) fn bench_prefs(app: &Rc<App>) {
    /// libadwaita's floating dialog takes 300 ms to present; a little more catches its last frame.
    const ANIMATION: Duration = Duration::from_millis(400);
    let app = app.clone();
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_millis(1500)).await;
        let Some(clock) = app.window.frame_clock() else {
            return bench_quit(&app);
        };
        for round in 0..5 {
            // The fourth opening follows a change the dialog does not show, another vault opened,
            // and the fifth one it does, as Toggle Minimap is.
            if round == 3 {
                app.config
                    .borrow_mut()
                    .touch_recent(Path::new("/tmp/accent-bench-other"));
            }
            if round == 4 {
                let minimap = app.config.borrow().minimap;
                app.config.borrow_mut().minimap = !minimap;
            }
            // Each phase's end, by its first letter: connected after GTK's own handlers, so an
            // update's mark is where the frame's styling and layout start, a layout's where they
            // end and its painting starts, and a paint's where that ends.
            let marks = Rc::new(RefCell::new(Vec::new()));
            let mark = |phase: char| {
                let marks = marks.clone();
                move |_: &gdk::FrameClock| marks.borrow_mut().push((phase, Instant::now(), cpu()))
            };
            let handlers = [
                clock.connect_update(mark('u')),
                clock.connect_layout(mark('l')),
                clock.connect_paint(mark('p')),
            ];
            let (t0, cpu0) = (Instant::now(), cpu());
            let _ = WidgetExt::activate_action(&app.window, "win.preferences", None);
            let (open, open_cpu) = (ms_since(t0), (cpu() - cpu0) as f64 / 1e6);
            glib::timeout_future(ANIMATION).await;
            let animation_cpu = (cpu() - cpu0) as f64 / 1e6;
            for handler in handlers {
                clock.disconnect(handler);
            }
            let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
            let marks = marks.take();
            let between = |from: char, to: char| -> Vec<f64> {
                marks
                    .windows(2)
                    .filter(|w| w[0].0 == from && w[1].0 == to)
                    .map(|w| ms(w[0].1, w[1].1))
                    .collect()
            };
            let paints: Vec<Instant> = marks.iter().filter(|m| m.0 == 'p').map(|m| m.1).collect();
            let first = paints.first().map_or(f64::NAN, |&t| ms(t0, t));
            let first_cpu =
                (marks.iter().find(|m| m.0 == 'p')).map_or(f64::NAN, |m| (m.2 - cpu0) as f64 / 1e6);
            let gap = paints
                .windows(2)
                .map(|w| ms(w[0], w[1]))
                .fold(0.0, f64::max);
            let mut painting = between('l', 'p');
            painting.sort_by(f64::total_cmp);
            println!(
                "bench prefs round={round} open_ms={open:.1} first_frame_ms={first:.1} \
                 frames={} worst_frame_ms={gap:.1} layout_ms={:.1} paint_ms={:.1} \
                 open_cpu_ms={open_cpu:.1} first_frame_cpu_ms={first_cpu:.1} \
                 cpu_ms={animation_cpu:.1}",
                paints.len(),
                between('u', 'l').iter().sum::<f64>(),
                painting
                    .get(painting.len() / 2)
                    .copied()
                    .unwrap_or(f64::NAN),
            );
            if let Some(dialog) = app.window.visible_dialog() {
                dialog.force_close();
            }
            glib::timeout_future(Duration::from_millis(800)).await;
        }
        let column_width = |app: &Rc<App>| {
            app.window
                .visible_dialog()
                .and_then(|d| {
                    find_widget(d.upcast_ref(), &|w| {
                        w.downcast_ref::<adw::SpinRow>()
                            .is_some_and(|row| row.title() == "Column Width")
                    })
                })
                .and_downcast::<adw::SpinRow>()
                .map_or(0.0, |row| row.value())
        };
        for (case, width) in [("closed", 70), ("open", 80)] {
            let mut edited = app.config.borrow().clone();
            edited.column_width = width;
            if let Err(e) = edited.write(&accent_core::config::config_path()) {
                eprintln!("writing config.toml: {e:#}");
            }
            // The watcher's news, and its taking the file in.
            glib::timeout_future(Duration::from_millis(1500)).await;
            if case == "closed" {
                let _ = WidgetExt::activate_action(&app.window, "win.preferences", None);
                glib::timeout_future(ANIMATION).await;
            }
            println!(
                "bench prefs_edited {case} wrote={width} shows={}",
                column_width(&app)
            );
        }
        // Restore Defaults, answered: a page of defaults in the same dialog.
        let before = app.window.visible_dialog();
        let restore = before.as_ref().and_then(|d| {
            find_widget(d.upcast_ref(), &|w| {
                w.downcast_ref::<adw::ButtonRow>()
                    .is_some_and(|row| row.title() == "Restore Defaults")
            })
        });
        if let Some(row) = restore {
            row.emit_by_name::<()>("activated", &[]);
        }
        glib::timeout_future(Duration::from_millis(500)).await;
        if let Some(alert) = app
            .window
            .visible_dialog()
            .and_downcast::<adw::AlertDialog>()
        {
            alert.emit_by_name::<()>("response", &[&crate::dialogs::CONFIRM]);
            alert.close();
        }
        glib::timeout_future(ANIMATION).await;
        println!(
            "bench prefs_restored same_dialog={} shows={}",
            app.window.visible_dialog() == before,
            column_width(&app)
        );
        bench_quit(&app);
    });
}
