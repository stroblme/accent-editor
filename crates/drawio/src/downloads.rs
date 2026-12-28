//! What a diagram draws with files of draw.io's own that accent does not ship: the stencil packs
//! its library shapes are in, and the pictures of draw.io's sidebar (`image=img/lib/…` and
//! [`GEARS`]). Each is known by its size and digest, and kept in the user's data folder
//! ([`library::set_dir`]).

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::OnceLock;

use crate::File;
use crate::shapes::{self, Stencil, library};

/// The files at one commit of draw.io, written by `build-aux/drawio-downloads.py`, which says what
/// its lines are.
const LISTED: &str = include_str!("downloads.txt");

/// The picture in the image, icon and label templates of draw.io's sidebar, as the app writes it
/// and as its plain editor does.
const GEARS: [&str; 2] = [
    "img/clipart/Gear_128x128.png",
    "stencils/clipart/Gear_128x128.png",
];

/// A file to download from draw.io's repository, and what it has to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub url: String,
    /// Where it is kept.
    pub to: PathBuf,
    pub size: u64,
    /// About what the download takes, packed.
    pub packed: u64,
    /// The SHA-256 of its bytes, in hexadecimal.
    pub sha256: &'static str,
}

struct List {
    /// The address the files' paths follow.
    base: String,
    /// The shapes draw.io draws in code, which no pack holds though one may be named as theirs.
    code: HashSet<&'static str>,
    /// Each file's size, packed size and digest by its path.
    files: HashMap<&'static str, (u64, u64, &'static str)>,
}

static LIST: OnceLock<List> = OnceLock::new();

impl List {
    fn get() -> &'static List {
        LIST.get_or_init(|| List::read("https://raw.githubusercontent.com/jgraph/drawio", LISTED))
    }

    fn read(repository: &str, text: &'static str) -> List {
        let mut lines = text.lines();
        let commit = lines.next().unwrap_or_default();
        let code = lines.next().unwrap_or_default().split(' ').collect();
        let file = |line: &'static str| {
            let mut fields = line.splitn(4, ' ');
            let (sha256, size, packed) = (fields.next()?, fields.next()?, fields.next()?);
            let held = (size.parse().ok()?, packed.parse().ok()?, sha256);
            Some((fields.next()?, held))
        };
        List {
            base: format!("{repository}/{commit}/src/main/webapp"),
            code,
            files: lines.filter_map(file).collect(),
        }
    }

    /// The file at `path`, `None` for one not listed or with no data folder to keep it in.
    fn file(&self, path: &str) -> Option<Download> {
        let &(size, packed, sha256) = self.files.get(path)?;
        Some(Download {
            url: format!("{}/{}", self.base, path.replace(' ', "%20")),
            to: library::dir()?.join(path),
            size,
            packed,
            sha256,
        })
    }

    /// The packs `shape` may be in that are not here as listed: none for a shape that is drawn
    /// already, or that no pack would draw.
    fn packs(&self, shape: &str) -> Vec<Download> {
        let own = shape.strip_prefix("mxgraph.");
        if own.is_none_or(|name| self.code.contains(name))
            || shapes::is_known(shape)
            || Stencil::named(shape).is_some()
        {
            return Vec::new();
        }
        let files = library::files(shape).into_iter();
        files
            .filter_map(|file| self.file(&format!("{}/{file}", library::PACKS)))
            .filter(|pack| pack.to.metadata().map_or(true, |m| m.len() != pack.size))
            .collect()
    }
}

/// Another list of files at `repository`, for a drill to serve, before the first is read.
#[cfg(feature = "bench")]
pub fn list(repository: &str, text: &'static str) {
    let _ = LIST.set(List::read(repository, text));
}

/// Whether `src`, an `image=` value, may name a picture of draw.io's sidebar.
fn is_own(src: &str) -> bool {
    src.starts_with("img/lib/") || GEARS.contains(&src)
}

/// Where the picture `src` names in draw.io's sidebar is kept once downloaded, `None` for any
/// other.
pub fn picture(src: &str) -> Option<PathBuf> {
    let file = is_own(src).then(|| List::get().file(src))?;
    file.map(|file| file.to)
}

/// The files that would draw more of `file` and are not here, each once, the packs and pictures
/// with the licence draw.io gives them.
pub fn missing(file: &File) -> Vec<Download> {
    let list = List::get();
    let mut seen = HashSet::new();
    let mut found = Vec::new();
    for cell in file.pages.iter().flat_map(|p| &p.cells) {
        let new = |key| cell.style.get(key).filter(|value| seen.insert(*value));
        let [shape, image] = ["shape", "image"].map(new);
        found.extend(shape.map(|shape| list.packs(shape)).unwrap_or_default());
        let picture = image.filter(|src| is_own(src));
        found.extend(
            picture
                .and_then(|src| list.file(src))
                .filter(|p| !p.to.is_file()),
        );
    }
    for folder in ["img", library::PACKS] {
        let from = |file: &Download| file.url.starts_with(&format!("{}/{folder}/", list.base));
        if found.iter().any(from) {
            let licence = list.file(&format!("{folder}/LICENSE"));
            found.extend(licence.filter(|licence| !licence.to.is_file()));
        }
    }
    let mut once = HashSet::new();
    found.retain(|f| once.insert(f.to.clone()));
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Rect;
    use crate::model::Cell;

    /// A library shape names its pack and a sidebar picture itself, until they are there, while
    /// one accent draws, one draw.io draws in code and one nobody has name nothing.
    #[test]
    fn a_diagram_misses_the_packs_and_pictures_that_are_not_here() {
        let dir = std::env::temp_dir().join(format!("accent-downloads-{}", std::process::id()));
        library::set_dir(&dir);
        let azure = "img/lib/mscae/Azure API for FHIR.svg";
        let cell = |style: &str| Cell::new_vertex("c", "1", Rect::default(), style, "");
        let mut file = File::from_bytes(b"").unwrap();
        file.pages[0].cells.extend([
            cell("shape=mxgraph.eip.aggregator;"),
            cell("shape=mxgraph.eip.splitter;"),
            cell("shape=mxgraph.networks2.icon;"),
            cell("shape=mxgraph.basic.star;"),
            cell("shape=mxgraph.nobody.has;"),
            cell(&format!("shape=image;image={azure};")),
            cell("shape=image;image=img/lib/nobody/has.svg;"),
        ]);
        let of = |file: &File| -> Vec<String> {
            let kept = missing(file).into_iter().map(|f| f.to);
            let path = |to: PathBuf| to.strip_prefix(&dir).unwrap().to_str().unwrap().to_string();
            kept.map(path).collect()
        };
        let licences = ["img/LICENSE", "stencils/LICENSE"];
        assert_eq!(
            of(&file),
            ["stencils/eip.xml", azure, licences[0], licences[1]]
        );
        let listed = &missing(&file)[1];
        assert!(
            listed
                .url
                .ends_with("/src/main/webapp/img/lib/mscae/Azure%20API%20for%20FHIR.svg")
        );
        assert_eq!(
            (listed.sha256.len(), listed.size > listed.packed),
            (64, true)
        );

        let write = |path: &str, text: &str| {
            std::fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
            std::fs::write(dir.join(path), text).unwrap();
        };
        // An older pack still draws what it holds, and is offered again for what it does not.
        let pack = |names: [&str; 2]| {
            let shapes = names.map(|n| format!(r#"<shape name="{n}"><foreground/></shape>"#));
            format!(r#"<shapes name="mxgraph.eip">{}</shapes>"#, shapes.concat())
        };
        write("stencils/eip.xml", &pack(["Aggregator", "Router"]));
        for path in [azure, licences[0], licences[1]] {
            write(path, "");
        }
        library::reread();
        assert_eq!(of(&file), ["stencils/eip.xml"]);
        write("stencils/eip.xml", &pack(["Aggregator", "Splitter"]));
        library::reread();
        assert!(of(&file).is_empty());
        // The picture of the sidebar's image, icon and label templates comes with the licence of
        // the folder it is in.
        for (gear, licence) in GEARS.into_iter().zip(licences) {
            assert_eq!(picture(gear), Some(dir.join(gear)));
            file.pages[0].cells = vec![cell(&format!("icon;html=1;image={gear}"))];
            std::fs::remove_file(dir.join(licence)).unwrap();
            assert_eq!(of(&file), [gear, licence]);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
