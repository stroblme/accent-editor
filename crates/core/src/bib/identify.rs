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
    /// A PubMed ID.
    Pubmed(String),
    /// A PubMed Central ID, without its `PMC`.
    Pmc(String),
}

impl Identifier {
    /// The identifier `input` is, bare, after its name or as the address of its page.
    pub fn parse(input: &str) -> Option<Self> {
        if let Some((id, version)) = arxiv(input) {
            return Some(Self::Arxiv { id, version });
        }
        doi(input).map(Self::Doi).or_else(|| ncbi(input))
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

/// A PubMed ID, a number of at most eight digits, or a PubMed Central ID, `PMC` and its number.
fn ncbi(input: &str) -> Option<Identifier> {
    let number = |s: &str| {
        let known = (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
        (known && !s.starts_with('0')).then(|| s.to_string())
    };
    let input = input.trim().to_ascii_lowercase();
    let id = match address(&input) {
        Some(page) => [
            "pubmed.ncbi.nlm.nih.gov/",
            "ncbi.nlm.nih.gov/pubmed/",
            "pmc.ncbi.nlm.nih.gov/articles/",
            "ncbi.nlm.nih.gov/pmc/articles/",
        ]
        .iter()
        .find_map(|site| page.strip_prefix(site))?
        .split('/')
        .next()?,
        None => {
            let named = |by: &str| Some(input.strip_prefix(by)?.trim_start_matches([':', ' ']));
            if let Some(id) = named("pmcid") {
                return number(id.trim_start_matches("pmc")).map(Identifier::Pmc);
            }
            named("pmid").unwrap_or(&input)
        }
    };
    match id.strip_prefix("pmc") {
        Some(id) => number(id).map(Identifier::Pmc),
        None => number(id).map(Identifier::Pubmed),
    }
}

/// The host and path of a web address, without its `www.`, query and fragment.
fn address(input: &str) -> Option<&str> {
    let page = (input.strip_prefix("https://")).or(input.strip_prefix("http://"))?;
    let page = page.strip_prefix("www.").unwrap_or(page);
    page.split(['?', '#']).next()
}
