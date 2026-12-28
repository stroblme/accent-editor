//! What a drill waits with, for the main loop to have run what it has or for a change to come.

use super::*;

/// Dispatch pending main-loop work so idle find highlighting reaches the buffer.
pub(super) fn bench_pump() {
    let context = glib::MainContext::default();
    for _ in 0..10_000 {
        if !context.iteration(false) {
            return;
        }
    }
}

/// [`bench_pump`] for a drill that is a future: until the main loop has run what it has ready,
/// told by a low-priority idle, which runs once nothing above it is left. A pump there would poll
/// whichever other future is ready from inside this one, which glib refuses (`EnterError`).
pub(super) async fn pumped() {
    let (done, idle) = futures_channel::oneshot::channel();
    let mut done = Some(done);
    glib::idle_add_local_full(glib::Priority::LOW, move || {
        if let Some(done) = done.take() {
            let _ = done.send(());
        }
        glib::ControlFlow::Break
    });
    let _ = idle.await;
}

/// What `ready` answers once it has an answer, asked every 50 ms for up to `ms`, past which
/// `bench <drill> timeout <what>` says what never came.
pub(crate) async fn until<R: Ready>(
    drill: &str,
    what: &str,
    ms: u64,
    ready: impl Fn() -> R,
) -> Option<R::Found> {
    until_every(drill, what, ms, 50, First::Look, ready).await
}

/// [`until`] asking every `every` ms, which a wait timing a paint or a race shortens, and with
/// [`First::Sleep`] only once the first interval has passed, for what holds until the change it
/// waits on has begun.
pub(crate) async fn until_every<R: Ready>(
    drill: &str,
    what: &str,
    ms: u64,
    every: u64,
    first: First,
    ready: impl Fn() -> R,
) -> Option<R::Found> {
    let (t, every) = (Instant::now(), Duration::from_millis(every));
    if first == First::Sleep {
        glib::timeout_future(every).await;
    }
    loop {
        if let Some(found) = ready().found() {
            return Some(found);
        }
        if t.elapsed() > Duration::from_millis(ms) {
            println!("bench {drill} timeout {what}");
            return None;
        }
        glib::timeout_future(every).await;
    }
}

/// Whether [`until_every`] asks before its first interval or after it.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum First {
    Look,
    Sleep,
}

/// What [`until`] waits on: an `Option` that turns `Some`, or a `bool` that turns true.
pub(crate) trait Ready {
    type Found;
    fn found(self) -> Option<Self::Found>;
}

impl Ready for bool {
    type Found = ();
    fn found(self) -> Option<()> {
        self.then_some(())
    }
}

impl<T> Ready for Option<T> {
    type Found = T;
    fn found(self) -> Option<T> {
        self
    }
}

/// The text tab `rel` opens in, once it is open, for up to `ms` ([`until`]).
pub(crate) async fn opened_tab(app: &Rc<App>, drill: &str, rel: &str, ms: u64) -> Option<Rc<Tab>> {
    app.open_path(rel);
    until(drill, &format!("tab {rel}"), ms, || app.tab_for(rel)).await
}

/// [`until`] for a drill with kernels running: past `ms`, say what the toasts said and quit, the
/// kernels stopped first, as a quit drops no vault and so stops nothing else.
pub(crate) async fn until_or_stop_kernels<T>(
    app: &Rc<App>,
    drill: &str,
    what: &str,
    ms: u64,
    ready: impl Fn() -> Option<T>,
) -> Option<T> {
    let found = until(drill, what, ms, ready).await;
    if found.is_none() {
        for said in app.toasts.shown() {
            println!("bench {drill} toast {said}");
        }
        for tab in app.notebooks() {
            app.stop_kernel(&tab);
        }
        glib::timeout_future(Duration::from_millis(2500)).await;
        bench_quit(app);
    }
    found
}

/// Until what `doc`'s server last published is about its text as it is
/// ([`crate::lang::Document::diagnosed`]), for ten seconds, past which
/// `bench <drill> timeout diagnostics <key>` says so. Code actions are asked with the diagnostics
/// last published, so a drill waits here after an edit before asking again.
pub(super) async fn diagnosed(drill: &str, doc: &crate::lang::Document) {
    let what = format!("diagnostics {}", doc.key());
    until(drill, &what, 10_000, || doc.diagnosed()).await;
}
