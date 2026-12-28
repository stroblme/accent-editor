//! The toasts' drill: how many stand at once, in what order, how long, and how they move.

use super::*;

/// A toast on screen ([`crate::toasts::Toasts::places`]).
type Place = (String, bool, f32, f32);

/// `ACCENT_BENCH_CHROME=toasts` raises four toasts at once and prints the ones standing, top to
/// bottom: `four` must read `["four", "three", "two"]`, the newest on top and the first sent away.
/// Then two under one key, the second taking the first's place: `keyed` must read
/// `["keyed two", "four", "three"]`. Last, 5 s after the first four and before the keyed one's
/// own 5 s are up, `timed` must read `["keyed two"]`: each goes on its own timeout.
///
/// Before them, how the pile moves, from where each toast is at every frame ([`motion`]).
pub(super) fn bench_toasts(app: &Rc<App>) {
    let app = app.clone();
    glib::spawn_future_local(async move {
        motion(&app).await;
        let start = Instant::now();
        for title in ["one", "two", "three", "four"] {
            app.toast(title);
        }
        settled(&app).await;
        println!("bench toasts four shown={:?}", app.toasts.shown());
        app.add_toast(Toast::new("keyed one").key("bench"));
        app.add_toast(Toast::new("keyed two").key("bench"));
        settled(&app).await;
        println!("bench toasts keyed shown={:?}", app.toasts.shown());
        glib::timeout_future(Duration::from_millis(5250).saturating_sub(start.elapsed())).await;
        println!("bench toasts timed shown={:?}", app.toasts.shown());
        bench_quit(&app);
    });
}

/// How the pile moves. A line a change: `fades`, that the toast coming or going was seen fading;
/// `still`, that no toast moved while it was fading; `below_kept`, that those below one coming
/// never moved; `waits`, that those above one going stayed until it was gone; `slides`, that they
/// came down after it by its height and the room above it, `steps` a part of the way at a time.
///
/// `pressed` says what takes a press: a toast, and neither the room above it nor one going.
///
/// `one` to `three` come, the one at the foot goes, then two more come, the fourth of the pile
/// pushing out the oldest and the last replacing one under its key, and one goes while the room of
/// another is closing. Last, one goes with animations off: at once, and nothing part way.
async fn motion(app: &Rc<App>) {
    app.toasts.dismiss_all();
    settled(app).await;
    // A loaded machine leaves out frames for longer than the closing takes by itself.
    app.toasts.close_over(1500);
    let raise = |title: &str| app.add_toast(Toast::new(title).key(title).lasting());
    let frames = watch(app, || raise("one")).await;
    println!("bench toasts comes {}", faded(&frames, "one"));
    raise("two");
    settled(app).await;
    let frames = watch(app, || raise("three")).await;
    println!(
        "bench toasts above {} below_kept={}",
        faded(&frames, "three"),
        kept(&frames, &["two", "one"])
    );

    // What a press meets on `two`, in the room above it, and on `one` once that is going.
    let pressed = |title: &str, down: f32| {
        let column = app.toasts.widget();
        let top = at(&app.toasts.places(), title).map_or(0.0, |p| p.1) + down;
        let x = f64::from(column.width()) / 2.0;
        column
            .pick(x, f64::from(top), gtk::PickFlags::DEFAULT)
            .is_some_and(|w| w.ancestor(crate::toasts::Pile::static_type()).is_some())
    };
    let (toast, gap) = (pressed("two", 10.0), pressed("two", -3.0));
    let going = Cell::new(true);
    let frames = watch(app, || {
        app.toasts.dismiss_titled("one");
        going.set(pressed("one", 10.0));
    })
    .await;
    println!(
        "bench toasts pressed toast={toast} gap={gap} going={}",
        going.get()
    );
    println!(
        "bench toasts goes {} {}",
        faded(&frames, "one"),
        closed(&frames, "one", &["two", "three"])
    );
    raise("four");
    settled(app).await;
    let frames = watch(app, || raise("five")).await;
    println!(
        "bench toasts fourth {} {}",
        faded(&frames, "two"),
        closed(&frames, "two", &["three", "four"])
    );
    // The one under the key goes, and the newer one stands above it until then.
    let frames = watch(app, || {
        app.add_toast(Toast::new("again").key("three").lasting())
    })
    .await;
    println!(
        "bench toasts keyed_goes {} {}",
        faded(&frames, "three"),
        closed(&frames, "three", &["four", "five"])
    );

    // The second goes as soon as the room of the first is seen closing.
    let foot = |app: &App| app.toasts.places().last().map(|(_, _, y, _)| *y);
    let stood = foot(app);
    let frames = watch(app, || {
        app.toasts.dismiss_titled("four");
        let (app, up) = (app.clone(), app.toasts.places().into_iter().rev().nth(1));
        let Some((title, _, y, _)) = up else { return };
        app.window.clone().add_tick_callback(move |_, _| {
            let now = app.toasts.places().into_iter().find(|p| p.0 == title);
            match now {
                Some(now) if now.2 > y => {
                    // Between two frames, as a press or a timeout comes.
                    let (app, title) = (app.clone(), title.clone());
                    glib::idle_add_local_once(move || app.toasts.dismiss_titled(&title));
                    glib::ControlFlow::Break
                }
                Some(_) => glib::ControlFlow::Continue,
                None => glib::ControlFlow::Break,
            }
        });
    })
    .await;
    println!(
        "bench toasts overlap {} left={:?} foot_kept={}",
        faded(&frames, "five"),
        app.toasts.shown(),
        foot(app) == stood
    );

    let settings = app.window.settings();
    settings.set_gtk_enable_animations(false);
    raise("six");
    settled(app).await;
    let frames = watch(app, || app.toasts.dismiss_titled("again")).await;
    println!(
        "bench toasts at_once {} {} left={:?} foot_kept={}",
        faded(&frames, "again"),
        closed(&frames, "again", &["six"]),
        app.toasts.shown(),
        foot(app) == stood
    );
    settings.set_gtk_enable_animations(true);
    app.toasts.dismiss_all();
    settled(app).await;
    app.toasts.close_over(crate::widgets::FADE_MS);
}

/// Wait until the pile is at rest and laid out so.
async fn settled(app: &Rc<App>) {
    until("toasts", "at rest", 15_000, || !app.toasts.moving()).await;
    for _ in 0..2 {
        app.toasts.widget().queue_draw();
        super::kernel::painted(app).await;
    }
}

/// Do `act` and note where the toasts are at every frame until they are at rest again, before it
/// and right after it first.
async fn watch(app: &Rc<App>, act: impl FnOnce()) -> Vec<Vec<Place>> {
    let frames = Rc::new(RefCell::new(vec![app.toasts.places()]));
    let ticks = app.window.add_tick_callback({
        let (app, frames) = (app.clone(), frames.clone());
        move |_, _| {
            frames.borrow_mut().push(app.toasts.places());
            glib::ControlFlow::Continue
        }
    });
    act();
    frames.borrow_mut().push(app.toasts.places());
    settled(app).await;
    ticks.remove();
    frames.take()
}

/// Where `title` is in `frame`: whether it is fading, its top and its height.
fn at(frame: &[Place], title: &str) -> Option<(bool, f32, f32)> {
    let place = frame.iter().find(|place| place.0 == title)?;
    Some((place.1, place.2, place.3))
}

/// Whether `moving` was seen fading in `frames`, and no toast moved while it was.
fn faded(frames: &[Vec<Place>], moving: &str) -> String {
    let fades = (frames.iter()).any(|f| at(f, moving).is_some_and(|(fading, ..)| fading));
    let still = frames.windows(2).all(|two| {
        two[1].iter().all(|(title, _, y, _)| {
            // A toast has no height before the frame that first draws it.
            at(&two[0], title)
                .is_none_or(|(fading, was, height)| height == 0.0 || !fading || was == *y)
        })
    });
    format!("fades={fades} still={still}")
}

/// Whether the toasts `below` one that came never moved.
fn kept(frames: &[Vec<Place>], below: &[&str]) -> bool {
    below.iter().all(|title| {
        let start = at(&frames[0], title).map(|p| p.1);
        start.is_some() && frames.iter().all(|f| at(f, title).map(|p| p.1) == start)
    })
}

/// How the toasts `above` one that went came down ([`motion`]).
fn closed(frames: &[Vec<Place>], went: &str, above: &[&str]) -> String {
    let height = at(&frames[0], went).map_or(0.0, |p| p.2);
    let gone = frames.iter().position(|f| at(f, went).is_none());
    let (before, after) = frames.split_at(gone.unwrap_or(frames.len()));
    let tops = |frames: &[Vec<Place>], title: &str| -> Vec<f32> {
        (frames.iter())
            .filter_map(|f| Some(at(f, title)?.1))
            .collect()
    };
    let (mut waits, mut slides, mut steps) = (gone.is_some(), true, false);
    for title in above {
        let (stood, moved) = (tops(before, title), tops(after, title));
        let start = stood.first().copied().unwrap_or_default();
        let end = start + height + 6.0;
        waits &= !stood.is_empty() && stood.iter().all(|y| *y == start);
        slides &= moved.is_sorted() && moved.last() == Some(&end);
        // Further than the 6 px above a toast: its own height is closed a part at a time too.
        steps |= moved.iter().any(|y| *y > start + 6.0 && *y < end);
    }
    format!("waits={waits} slides={slides} steps={steps}")
}
