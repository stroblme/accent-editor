//! The files of draw.io's own that a diagram's library shapes and sidebar pictures are drawn with
//! ([`accent_drawio::downloads`]), which a banner on its tab offers to download and nothing
//! downloads unasked. One is kept only where it is the one accent lists, and every open diagram is
//! then drawn again with it.

use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use accent_drawio::downloads::{self, Download};
use accent_drawio::shapes::library;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::{DiagramTab, web};
use crate::bibliography::web::{get, on_bar};
use crate::doc::Doc;
use crate::{App, work};

thread_local! {
    /// Where the files being downloaded now go, so two diagrams ask for each once.
    static FETCHING: RefCell<HashSet<PathBuf>> = RefCell::default();
}

impl DiagramTab {
    /// The files this diagram is offered: those missing that are not on their way.
    fn missing_shapes(&self) -> Vec<Download> {
        let mut missing = downloads::missing(self.editor.borrow().file());
        FETCHING.with_borrow(|fetching| missing.retain(|file| !fetching.contains(&file.to)));
        missing
    }

    /// Offer what is missing, where anything is. Called on open, model changes and downloads.
    pub(super) fn sync_shapes(&self) {
        let missing = self.missing_shapes();
        if !missing.is_empty() {
            let size = glib::format_size(missing.iter().map(|file| file.packed).sum());
            let label = format!("Download {size}");
            self.shapes_banner.set_button_label(Some(&label));
        }
        self.shapes_banner.set_revealed(!missing.is_empty());
    }

    /// Draw the page and the thumbnails again, with what was downloaded.
    pub(super) fn redraw(&self) {
        self.refresh();
        self.strip.forget();
    }
}

impl App {
    /// The banner's Download: fetch what `tab` is missing with a line on the status bar and a
    /// Stop, then draw the diagrams of every window with the files that came in.
    pub(super) fn download_shapes(self: &Rc<Self>, tab: &DiagramTab) {
        let files = tab.missing_shapes();
        // None for a second click, on the banner as it slides away.
        if files.is_empty() {
            return;
        }
        let going: Vec<PathBuf> = files.iter().map(|file| file.to.clone()).collect();
        FETCHING.with_borrow_mut(|fetching| fetching.extend(going.iter().cloned()));
        self.each_window(|app| app.diagrams().iter().for_each(|tab| tab.sync_shapes()));
        let app = self.clone();
        glib::spawn_future_local(async move {
            let cancel = gio::Cancellable::new();
            let line = || "Downloading shapes from draw.io…".to_string();
            let fetched = on_bar(&app, line, &cancel, fetch(files, &cancel)).await;
            FETCHING.with_borrow_mut(|fetching| fetching.retain(|to| !going.contains(to)));
            library::reread();
            super::embed::forget_all();
            app.each_window(App::redraw_diagrams);
            if let Err(why) = fetched
                && !cancel.is_cancelled()
            {
                app.cannot("download draw.io's shapes", why);
            }
        });
    }

    fn each_window(&self, f: impl Fn(&App)) {
        if let Some(shell) = self.shell.upgrade() {
            let windows = shell.windows.borrow().clone();
            windows.iter().for_each(|app| f(app));
        }
    }

    fn redraw_diagrams(&self) {
        for doc in self.docs() {
            match doc {
                Doc::Diagram(tab) => {
                    tab.redraw();
                    tab.sync_shapes();
                }
                Doc::Diff(tab) => tab.drawing_face().iter().for_each(|d| d.redraw()),
                _ => {}
            }
        }
        self.reshow_preview_images();
    }
}

/// Download `files` one after another, each kept once it is what accent lists.
async fn fetch(files: Vec<Download>, cancel: &gio::Cancellable) -> Result<(), String> {
    let session = web::session();
    for file in files {
        let bytes = get(&session, &file.url, "*/*", file.size as usize, cancel, None).await?;
        work::off_thread("draw.io download", move || keep(&file, &bytes))
            .await
            .unwrap_or_else(|| Err("the worker stopped".to_string()))?;
    }
    Ok(())
}

fn keep(file: &Download, bytes: &[u8]) -> Result<(), String> {
    let digest = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, bytes);
    if digest.as_deref() != Some(file.sha256) {
        let name = file.to.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} is not the file Accent expects"));
    }
    web::keep(&file.to, bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file of draw.io's is kept whole where its bytes are the ones listed, and not at all
    /// otherwise.
    #[test]
    fn only_the_file_listed_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let file = Download {
            url: String::new(),
            to: dir.path().join("stencils/a.xml"),
            size: 3,
            packed: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let refused = Err("a.xml is not the file Accent expects".to_string());
        assert_eq!(keep(&file, b"abd"), refused);
        assert!(!file.to.exists());
        assert_eq!(keep(&file, b"abc"), Ok(()));
        assert_eq!(std::fs::read(&file.to).unwrap(), b"abc");
    }
}
