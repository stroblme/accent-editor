//! A fetched page written into the vault as a note (`accent_core::clip`), through the vault's own
//! reads and writes, so a remote vault's host only stores what this machine fetched.

use accent_core::Error as Core;
use accent_core::attachment::free_path;
use accent_core::clip::{self, Page};
use accent_core::path::{basename, parent_dir};

use crate::{Error, Result, Vault, VaultConfig};

/// What [`Vault::clip`] wrote.
#[derive(Debug)]
pub struct Clipped {
    pub note: String,
    /// The byte offsets of the note's `{{cursor}}` stops.
    pub stops: Vec<usize>,
    /// The template made for a vault that had none, or why it could not be written.
    pub template: Option<Result<String>>,
}

impl Vault {
    /// Write `page` at `url` as a new note through the clip template `template`, under the first
    /// free name. Without one the vault's first is taken, and a vault that has none gets
    /// [`clip::template`] in its Templates folder, once its first note is written: a clip that
    /// fails leaves nothing behind.
    pub fn clip(&self, template: Option<&str>, url: &str, page: &Page) -> Result<Clipped> {
        let template = match template {
            Some(template) => Some(template.to_string()),
            None => self.clip_templates()?.into_iter().next(),
        };
        let template = match template {
            Some(template) => Some((self.read(&template)?.0, template)),
            None => None,
        };
        write(&self.config(), template, url, page, |rel, text| {
            save_free(
                rel,
                |rel| self.exists(rel),
                |rel| self.save_new(rel, text).map(drop),
            )
        })
    }
}

/// [`Vault::clip`] through a template's text and its name, each note going where `save` puts it.
pub(crate) fn write(
    config: &VaultConfig,
    template: Option<(String, String)>,
    url: &str,
    page: &Page,
    save: impl Fn(&str, &str) -> Result<String>,
) -> Result<Clipped> {
    let ours = clip::template(&config.new_file_dir);
    let text = template.as_ref().map_or(&ours, |(text, _)| text);
    let now = chrono::Local::now().naive_local();
    let (Some(target), text, stops) = clip::note(text, page, url, now) else {
        let (_, said) = template.unwrap_or_default();
        return Err(Core::Invalid(format!("{said} no longer has an accent-target:")).into());
    };
    let note = save(&target, &text)?;
    let made = template.is_none().then(|| {
        let name = match config.templates_dir.as_str() {
            "" => clip::TEMPLATE_NAME.to_string(),
            dir => format!("{dir}/{}", clip::TEMPLATE_NAME),
        };
        save(&name, &ours)
    });
    Ok(Clipped {
        note,
        stops,
        template: made,
    })
}

/// `save` at `rel`, or under the first numbered name beside it that is not `taken`, one taken
/// while the file was on its way included: where it went.
pub(crate) fn save_free(
    rel: &str,
    taken: impl Fn(&str) -> bool,
    mut save: impl FnMut(&str) -> Result<()>,
) -> Result<String> {
    for _ in 0..4 {
        let free = free_path(parent_dir(rel), basename(rel), &taken);
        match save(&free) {
            Err(Error::Core(Core::ChangedOnDisk { .. })) => {}
            done => return done.map(|()| free),
        }
    }
    Err(Core::AlreadyExists(rel.to_string()).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{BUDGET, Fixture, poll_until};

    const URL: &str = "https://example.org/a_(page)?q=%22x%22";

    fn page(title: &str) -> Page {
        Page {
            title: title.into(),
            ..Page::default()
        }
    }

    #[test]
    fn the_first_clip_makes_its_template_and_the_next_ones_use_it() {
        let f = Fixture::open(VaultConfig {
            new_file_dir: "Inbox".into(),
            ..VaultConfig::default()
        });
        // A note of the template's name is no template, and stays as it is.
        f.write("Templates/Clip.md", "# Mine\n");
        assert_eq!(f.vault.clip_templates().unwrap(), Vec::<String>::new());
        let first = f.vault.clip(None, URL, &page("A page")).unwrap();
        assert_eq!(first.note, "Inbox/A page.md");
        let made = first.template.unwrap().unwrap();
        assert_eq!(made, "Templates/Clip 1.md");
        assert_eq!(f.read("Templates/Clip.md"), "# Mine\n");
        assert_eq!(f.vault.clip_templates().unwrap(), [made.as_str()]);

        // Edited, it is what the next clip goes through; a taken name is numbered.
        f.write(
            &made,
            "---\naccent-target: Inbox/{{title}}\n---\n{{url}}{{cursor}}\n",
        );
        let other = "https://example.org/other";
        let next = f.vault.clip(None, other, &page("A page")).unwrap();
        assert_eq!(
            (next.note.as_str(), next.template.is_none()),
            ("Inbox/A page 1.md", true)
        );
        assert_eq!(f.read(&next.note), format!("<{other}>\n"));
        assert_eq!(next.stops, [other.len() + 2]);
        assert!(f.read(&first.note).contains("# A page"));

        // Found again by the address its front matter names, not by one its text holds.
        assert!(poll_until(
            || f.vault.clipped(URL).unwrap().as_deref() == Some("Inbox/A page.md"),
            BUDGET
        ));
        assert!(poll_until(
            || f.vault.search_files(&format!("\"{other}\""), None).unwrap() == [next.note.as_str()],
            BUDGET
        ));
        assert_eq!(f.vault.clipped(other).unwrap(), None);
        assert_eq!(
            f.vault.clipped("https://example.org/a_(page)").unwrap(),
            None
        );

        // New from Template lists only what needs no page.
        f.write("Templates/Daily.md", "---\naccent-target: Day\n---\nx\n");
        assert!(poll_until(
            || f.vault.template_targets().unwrap() == ["Templates/Daily.md"],
            BUDGET
        ));
    }

    #[test]
    fn a_clip_that_cannot_be_written_leaves_nothing() {
        let f = Fixture::open(VaultConfig {
            new_file_dir: "Inbox".into(),
            templates_dir: "Meta/Templates".into(),
            ..VaultConfig::default()
        });
        f.write("Inbox", "a file where the folder should be\n");
        assert!(f.vault.clip(None, URL, &page("A page")).is_err());
        assert_eq!(std::fs::read_dir(f.root.path()).unwrap().count(), 1);
        // A template that cannot be written says so, the note standing.
        std::fs::remove_file(f.root.path().join("Inbox")).unwrap();
        f.write("Meta", "a file\n");
        let clipped = f.vault.clip(None, URL, &page("A page")).unwrap();
        assert!(matches!(clipped.template, Some(Err(_))));
        assert!(f.read("Inbox/A page.md").contains("# A page"));
    }

    #[test]
    fn a_vault_whose_templates_are_at_its_root_gets_the_template_there() {
        let f = Fixture::open(VaultConfig {
            templates_dir: String::new(),
            ..VaultConfig::default()
        });
        let clipped = f.vault.clip(None, URL, &page("Clip")).unwrap();
        assert_eq!(clipped.note, "Clip.md");
        assert_eq!(clipped.template.unwrap().unwrap(), "Clip 1.md");
    }

    #[test]
    fn the_host_answers_for_its_clips() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("vault");
        std::fs::create_dir_all(root.join("Templates")).unwrap();
        std::fs::write(root.join("Templates/Web.md"), clip::template("")).unwrap();
        let db = dir.path().join("index.db");
        let (vault, _events) = crate::Local::open_at(&root, &db, VaultConfig::default()).unwrap();
        let asked = |method: &str, p| crate::vault::dispatch(&vault, method, &p).unwrap().unwrap();
        assert_eq!(
            asked("clip_templates", serde_json::json!([])),
            serde_json::json!(["Templates/Web.md"])
        );
        assert_eq!(
            asked("clipped", serde_json::json!([URL])),
            serde_json::json!(null)
        );
    }
}
