//! FFI errors preserve actionable save conflicts and tell a PDF that will not open apart; other
//! failures become display messages because Kotlin callers cannot act on their variants.

use accent_core::fs::Etag;

use crate::Error;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum AccentError {
    /// Save refused because the file changed. `current` is the disk etag
    /// for reloading or retrying the save.
    #[error("the file changed on disk")]
    ChangedOnDisk { current: Etag },
    #[error("{reason}")]
    Failed { reason: String },
    /// A PDF refused as it was opened. `reason` is the PDF library's and names its types, so it is
    /// for the log, and Kotlin has the words for a reader.
    #[error("{reason}")]
    Unreadable { reason: String },
}

impl AccentError {
    /// Why a PDF would not open: what is wrong inside the file, or what kept it from being read.
    pub(super) fn opening(e: accent_core::Error) -> AccentError {
        match e {
            accent_core::Error::Pdf(reason) => AccentError::Unreadable { reason },
            e => e.into(),
        }
    }
}

impl From<Error> for AccentError {
    fn from(e: Error) -> Self {
        match e {
            Error::Core(accent_core::Error::ChangedOnDisk { current }) => {
                AccentError::ChangedOnDisk { current }
            }
            other => AccentError::Failed {
                reason: other.to_string(),
            },
        }
    }
}

/// The PDF session's calls reach the core directly.
impl From<accent_core::Error> for AccentError {
    fn from(e: accent_core::Error) -> Self {
        Error::from(e).into()
    }
}

pub type Answer<T> = Result<T, AccentError>;

#[cfg(test)]
mod tests {
    use super::*;

    /// Kotlin acts on the conflict alone, with the etag on disk; everything else is its sentence.
    #[test]
    fn only_the_save_conflict_keeps_its_shape() {
        let current = Etag {
            mtime_ns: 1,
            size: 2,
            ino: 3,
        };
        let conflict = Error::Core(accent_core::Error::ChangedOnDisk { current });
        assert!(matches!(
            AccentError::from(conflict),
            AccentError::ChangedOnDisk { current: c } if c == current
        ));
        for e in [
            Error::Core(accent_core::Error::NotFound("a.md".into())),
            Error::Offline("not connected".into()),
        ] {
            let reason = e.to_string();
            assert!(
                matches!(AccentError::from(e), AccentError::Failed { reason: r } if r == reason)
            );
        }
    }
}
