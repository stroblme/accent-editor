//! What names a reference: an identifier as it is typed or pasted, told apart by its shape.
use super::doi;
use regex::Regex;
use std::fmt;
use std::sync::LazyLock;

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
    /// An ISBN of 10 or 13 characters, without its hyphens.
    Isbn(String),
}

/// The identifier alone, which [`Identifier::parse`] reads back.
impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Arxiv { id, version } => {
                f.write_str(id)?;
                version
                    .iter()
                    .try_for_each(|version| write!(f, "v{version}"))
            }
            Self::Pmc(id) => write!(f, "PMC{id}"),
            Self::Doi(id) | Self::Pubmed(id) | Self::Isbn(id) => f.write_str(id),
        }
    }
}

impl Identifier {
    /// How many of a PDF's pages [`find`](Self::find) looks through: a paper is named on its first
    /// or the one after a cover, a book on the back of its title page.
    pub const PAGES: usize = 4;

    /// The identifier `input` is, bare, after its name or as the address of its page.
    pub fn parse(input: &str) -> Option<Self> {
        if let Some((id, version)) = arxiv(input) {
            return Some(Self::Arxiv { id, version });
        }
        (doi(input).map(Self::Doi))
            .or_else(|| ncbi(input))
            .or_else(|| isbn(input).map(Self::Isbn))
    }

    /// The identifier a PDF's text, its pages parted by form feeds, gives itself, and the page it
    /// is on, from 1: the first page's that names a paper, else the first ISBN, since a chapter's
    /// DOI says more than its book's number.
    pub fn find(text: &str) -> Option<(Self, usize)> {
        let named = |by: fn(&str) -> Option<Self>| {
            let mut pages = text.split('\x0c').take(Self::PAGES).zip(1..);
            pages.find_map(|(page, n)| Some((by(page)?, n)))
        };
        named(paper).or_else(|| named(book))
    }
}

/// The paper `page` says it is, by arXiv's stamp, which alone gives a version, or else by its
/// first DOI. Where that one goes on from another (a figure's, `10.1371/x.g001`), by the other.
fn paper(page: &str) -> Option<Identifier> {
    static STAMP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)arXiv:\s?([a-z.\d/-]+v\d+)").expect("a valid pattern"));
    static DOI: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"\b10\.\d{4,9}/[^\s"{}]+"#).expect("a valid pattern"));
    let stamped = STAMP.captures_iter(page).find_map(|stamp| {
        let (id, version) = arxiv(&stamp[1])?;
        Some(Identifier::Arxiv { id, version })
    });
    let dois: Vec<String> = (DOI.find_iter(page))
        .filter_map(|found| doi(sentence_apart(found.as_str())))
        .collect();
    let whole = |first: &String| {
        let from = |d: &&String| {
            let rest = first.strip_prefix(d.as_str());
            rest.is_some_and(|rest| !rest.starts_with(char::is_alphanumeric))
        };
        let shortest = dois.iter().filter(from).min_by_key(|d| d.len());
        Identifier::parse(shortest?)
    };
    stamped.or_else(|| whole(dois.first()?))
}

/// `doi` without the punctuation of the sentence it stands in, and without a bracket that closes
/// one opened before it.
fn sentence_apart(mut doi: &str) -> &str {
    while let Some(last) = doi.chars().next_back() {
        let opened = |open: char| doi.matches(open).count() < doi.matches(last).count();
        let apart = match last {
            ')' => opened('('),
            ']' => opened('['),
            '>' => opened('<'),
            _ => ".,;:'’”*†‡§".contains(last),
        };
        if !apart {
            break;
        }
        doi = &doi[..doi.len() - last.len_utf8()];
    }
    doi
}

/// The first ISBN `page` names as one.
fn book(page: &str) -> Option<Identifier> {
    static ISBN: LazyLock<Regex> = LazyLock::new(|| {
        let number = r"ISBN(?:-1[03])?[^0-9]{0,20}([0-9][0-9Xx \u{2010}-\u{2015}-]{9,20})";
        Regex::new(number).expect("a valid pattern")
    });
    ISBN.captures_iter(page).find_map(|found| {
        let digits: String = found[1]
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect();
        // The number after an ISBN may run into it.
        let number = [13, 10].iter().find_map(|&n| isbn(digits.get(..n)?));
        number.map(Identifier::Isbn)
    })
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

/// An ISBN whose check digit is right, bare or after `ISBN`, `ISBN-10` or `ISBN-13`.
fn isbn(input: &str) -> Option<String> {
    let input = input.trim().to_ascii_uppercase();
    let number = input.strip_prefix("ISBN").map_or(input.as_str(), |rest| {
        let kind = rest.strip_prefix("-10").or(rest.strip_prefix("-13"));
        kind.unwrap_or(rest).trim_start_matches([':', ' '])
    });
    let number = number.replace(|c| matches!(c, '-' | ' ' | '\u{2010}'..='\u{2015}'), "");
    let (last, digits) = number.as_bytes().split_last()?;
    let sum = |weight: fn(usize) -> usize| -> Option<usize> {
        let digit = |b: &u8| b.is_ascii_digit().then(|| usize::from(b - b'0'));
        let last = match last {
            b'X' if digits.len() == 9 => 10,
            last => digit(last)?,
        };
        let weighed = digits.iter().enumerate();
        weighed
            .map(|(i, b)| Some(digit(b)? * weight(i)))
            .sum::<Option<usize>>()
            .map(|s| s + last)
    };
    let right = match digits.len() {
        9 => sum(|i| 10 - i)? % 11 == 0,
        12 => {
            let book = number.starts_with("978") || number.starts_with("979");
            book && sum(|i| 1 + i % 2 * 2)? % 10 == 0
        }
        _ => false,
    };
    right.then_some(number)
}

/// The host and path of a web address, without its `www.`, query and fragment.
fn address(input: &str) -> Option<&str> {
    let page = (input.strip_prefix("https://")).or(input.strip_prefix("http://"))?;
    let page = page.strip_prefix("www.").unwrap_or(page);
    page.split(['?', '#']).next()
}
