//! What names a reference: an identifier as it is typed or pasted, told apart by its shape.
use super::doi;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Identifier {
    Doi(String),
    /// arXiv's number, without the subject class an old one may name, and the version given.
    Arxiv {
        id: String,
        version: Option<String>,
    },
}

impl Identifier {
    /// The identifier `input` is, bare, after its name or as the address of its page.
    pub fn parse(input: &str) -> Option<Self> {
        match arxiv(input) {
            Some((id, version)) => Some(Self::Arxiv { id, version }),
            None => doi(input).map(Self::Doi),
        }
    }
}

/// An arXiv number and its version, new (`2611.11858v2`) or old (`hep-th/9901001`): as is, after
/// `arXiv:`, as an arxiv.org address or as the DOI `10.48550/arXiv.<id>`. An old one's subject
/// class goes (`math.GT/0309136`), which neither doi.org nor arXiv's API finds it by.
pub(super) fn arxiv(input: &str) -> Option<(String, Option<String>)> {
    let input = input.trim().to_ascii_lowercase();
    let doi = doi(&input);
    let id = match (&doi, address(&input)) {
        (Some(doi), _) => doi.strip_prefix("10.48550/arxiv.")?,
        (None, Some(page)) => ["abs/", "pdf/", "html/"]
            .iter()
            .find_map(|kind| page.strip_prefix("arxiv.org/")?.strip_prefix(kind))?
            .trim_end_matches(".pdf"),
        (None, None) => input.strip_prefix("arxiv:").unwrap_or(&input).trim(),
    };
    let digits =
        |s: &str, len: &[usize]| len.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    let (base, version) = match id.rsplit_once('v') {
        Some((base, version)) if digits(version, &[1, 2, 3]) => (base, Some(version.to_string())),
        _ => (id, None),
    };
    let id = match base.split_once('/') {
        Some((archive, number)) => {
            let archive = archive.split('.').next()?;
            let named = !archive.is_empty()
                && archive.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')
                && digits(number, &[7]);
            named.then(|| format!("{archive}/{number}"))
        }
        None => base
            .split_once('.')
            .filter(|(month, number)| digits(month, &[4]) && digits(number, &[4, 5]))
            .map(|_| base.to_string()),
    };
    Some((id?, version))
}

/// The host and path of a web address, without its `www.`, query and fragment.
fn address(input: &str) -> Option<&str> {
    let page = (input.strip_prefix("https://")).or(input.strip_prefix("http://"))?;
    let page = page.strip_prefix("www.").unwrap_or(page);
    page.split(['?', '#']).next()
}
