//! A vault's `preamble.sty` as the macros every formula of the vault is read after, read again
//! only once the file's stat changes: for what renders with no watcher to tell it of a change,
//! the notes provider's warnings and Android's page.

use std::path::Path;

use accent_core::fs::{self, Etag};
use accent_core::markdown::{Macros, PREAMBLE};

use crate::locked;

/// The macros of the `preamble.sty` at a vault's root, kept with the stat they were read at.
#[derive(Default)]
pub(crate) struct Preamble(std::sync::Mutex<Option<(Etag, Macros)>>);

impl Preamble {
    /// The macros of `root`'s `preamble.sty`, none where it has none.
    pub(crate) fn macros(&self, root: &Path) -> Macros {
        let path = root.join(PREAMBLE);
        let Ok(meta) = std::fs::metadata(&path) else {
            return Macros::default();
        };
        let etag = Etag::from_meta(&meta);
        let mut kept = locked(&self.0);
        if let Some((at, macros)) = &*kept
            && *at == etag
        {
            return macros.clone();
        }
        let macros = match fs::read_text(&path) {
            Ok(fs::Read::Text(file)) => Macros::preamble(&file.text),
            _ => Macros::default(),
        };
        *kept = Some((etag, macros.clone()));
        macros
    }
}
