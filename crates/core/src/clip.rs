//! A web page as a note: what its head says of it, and a clip template filled with that
//! (DESIGN.md, Notes). The apps fetch the page; everything read from it is hostile input, so a
//! value stands in the note as text and in its path as one name, whatever it holds.

use accent_drawio::html::{Tag, attributes, decode};
use chrono::{NaiveDate, NaiveDateTime};

use pulldown_cmark::{Event, Parser, Tag as Block};

use crate::markdown::from_html::{
    Element, Node, after_markup, attr, escape, escape_pipes, find_ignoring_case, holds_math,
    linkable, on_web,
};
use crate::markdown::{self, Book, link_destination, percent_decode};
use crate::{bib, fs, path, template};

/// The name the first clip's template is written under.
pub const TEMPLATE_NAME: &str = "Clip.md";

/// The text of the template the first clip writes, its notes going into the folder `dir`, "" for
/// the vault root.
pub fn template(dir: &str) -> String {
    let dir = match dir.trim_matches('/') {
        "" => String::new(),
        dir => format!("{dir}/"),
    };
    format!(
        "---\n\
         accent-target: {dir}{{{{title}}}}.md\n\
         source: {{{{url}}}}\n\
         author: {{{{author}}}}\n\
         published: {{{{published}}}}\n\
         tags: [clip]\n\
         ---\n\n\
         # {{{{title}}}}\n\n\
         {{{{description}}}}\n\n\
         {{{{content}}}}\n"
    )
}

/// Whether `text` is a template a page is clipped through: it says where its notes go and has a
/// place for the address.
pub fn is_template(text: &str) -> bool {
    text.contains("{{url}}") && template::parse(text).target.is_some()
}

// ---------------------------------------------------------------- the address

/// The longest address taken.
const MAX_ADDRESS: usize = 4096;

/// What sites and mailers add to an address to follow who opens it, besides `utm_…`.
const TRACKING: [&str; 16] = [
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "twclid",
    "ttclid",
    "igshid",
    "mc_cid",
    "mc_eid",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "oly_enc_id",
];

/// The web address `typed` names, as it is fetched, stored and compared: `https://` where no
/// scheme is typed, without its fragment, its user and password and its tracking parameters, and
/// with what an address may not hold percent-encoded. `None` for anything else.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.len() > MAX_ADDRESS || typed.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    let scheme = |s: &str| {
        s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    };
    let (scheme, rest) = match typed.split_once("://") {
        Some((s, rest)) if s.eq_ignore_ascii_case("https") => (Some("https"), rest),
        Some((s, rest)) if s.eq_ignore_ascii_case("http") => (Some("http"), rest),
        Some((s, _)) if scheme(s) => return None,
        _ => (None, typed),
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let (authority, tail) = rest.split_at(rest.find(['/', '?']).unwrap_or(rest.len()));
    // `ann@example.org` alone is a mail address, not a page, and a browser ends the host at a `\`.
    if (scheme.is_none() && authority.contains('@')) || authority.contains('\\') {
        return None;
    }
    let authority = authority.rsplit('@').next()?.to_lowercase();
    let (host, port) = match authority.rfind(':') {
        Some(at) if !authority[at..].contains(']') => authority.split_at(at),
        _ => (authority.as_str(), ""),
    };
    let numeric = (host.strip_prefix('[')).and_then(|h| h.strip_suffix(']'));
    let named = match numeric {
        Some(ip) => ip.parse::<std::net::Ipv6Addr>().is_ok(),
        None => {
            (host.split('.')).all(|label| !label.is_empty())
                && host
                    .chars()
                    .all(|c| c.is_alphanumeric() || "-._".contains(c))
        }
    };
    // One word typed alone is no address, `localhost` and one with its port aside.
    let whole = scheme.is_some() || host.contains('.') || host == "localhost" || !port.is_empty();
    if !named || !whole || !(port.is_empty() || is_port(&port[1..])) {
        return None;
    }
    let (at, query) = tail.split_once('?').unwrap_or((tail, ""));
    let kept: Vec<&str> = (query.split('&'))
        .filter(|parameter| {
            let name = parameter.split('=').next().unwrap_or_default();
            let name = name.to_ascii_lowercase();
            !parameter.is_empty() && !name.starts_with("utm_") && !TRACKING.contains(&&*name)
        })
        .collect();
    let mut out = format!("{}://{host}{port}", scheme.unwrap_or("https"));
    encode(&mut out, if at.is_empty() { "/" } else { at });
    if !kept.is_empty() {
        out.push('?');
        encode(&mut out, &kept.join("&"));
    }
    Some(out)
}

fn is_port(digits: &str) -> bool {
    digits.bytes().all(|b| b.is_ascii_digit()) && digits.parse::<u16>().is_ok()
}

/// Add `part` of an address to `out`, percent-encoding what an address may not hold: a quote, a
/// bracket and a backslash among it, so none can end the text the address is written into.
pub(crate) fn encode(out: &mut String, part: &str) {
    for (i, c) in part.char_indices() {
        let kept = match c {
            '%' => (part.as_bytes().get(i + 1..i + 3))
                .is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)),
            c => c.is_ascii_alphanumeric() || "-._~:/?@!$&()*+,;=".contains(c),
        };
        match kept {
            true => out.push(c),
            false => {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
        }
    }
}

/// The host of an address [`address`] gave, without its port.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or_default();
    match host.rfind(':') {
        Some(at) if !host[at..].contains(']') => &host[..at],
        _ => host,
    }
}

// ------------------------------------------------------------------- the page

/// What a page says of itself, each value on one line and no longer than a note can use, and its
/// article. All of it is empty for a page nothing could be fetched of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: String,
    pub site: String,
    pub description: String,
    pub author: String,
    /// `YYYY-MM-DD` where the page writes a date accent reads, otherwise as the page has it.
    pub published: String,
    pub doi: Option<String>,
    /// The paper's PDF, by its web address.
    pub pdf: Option<String>,
    /// The page's article as Markdown, in blocks that do nothing but show ([`article`]).
    pub content: String,
}

/// The elements whose content is no part of a page's head or its text.
const SKIPPED: [&str; 5] = ["script", "style", "template", "noscript", "svg"];

/// The next tag in `html` and the text after it, comments and [`SKIPPED`] elements passed over.
/// A tag that never ends is the end of the page, as in a browser, so that a page of them is read
/// once and not once a tag.
fn next_tag(mut html: &str) -> Option<(Tag<'_>, &str)> {
    loop {
        html = &html[html.find('<')?..];
        if let Some(comment) = html.strip_prefix("<!--") {
            html = &comment[comment.find("-->")? + 3..];
            continue;
        }
        let name = html[1..].strip_prefix('/').unwrap_or(&html[1..]);
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            html = &html[1..];
            continue;
        }
        let (tag, after) = Tag::read(html)?;
        if tag.close || !SKIPPED.contains(&tag.name.as_str()) {
            return Some((tag, after));
        }
        html = &after[find_ignoring_case(after, &format!("</{}", tag.name))?..];
    }
}

impl Page {
    /// The page `html` at `url`. Its head says the values, in `<title>` and its `<meta>` tags: a
    /// scholarly page's `citation_…` ones, Open Graph's and the plain ones, in that order.
    /// `resolve` makes an address relative to another, its first, a whole one.
    pub fn read(html: &str, url: &str, resolve: &dyn Fn(&str, &str) -> Option<String>) -> Page {
        let mut base = None;
        let mut title = String::new();
        let mut meta: Vec<(String, String)> = Vec::new();
        let mut rest = html;
        while let Some((tag, after)) = next_tag(rest) {
            rest = after;
            match tag.name.as_str() {
                "title" if !tag.close && title.is_empty() => {
                    let end = find_ignoring_case(after, "</title").unwrap_or(after.len());
                    title = line(&decode(&after[..end]), 300);
                    rest = &after[end..];
                }
                "meta" if meta.len() < 500 => {
                    let attrs = attributes(tag.attrs);
                    let of = |name: &str| attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v);
                    if let (Some(key), Some(value)) = (of("name").or(of("property")), of("content"))
                    {
                        let value = line(value, 1000);
                        if !value.is_empty() {
                            meta.push((key.trim().to_ascii_lowercase(), value));
                        }
                    }
                }
                "base" if base.is_none() => {
                    let href = attributes(tag.attrs).into_iter().find(|(n, _)| n == "href");
                    base = href.and_then(|(_, href)| resolve(url, &line(&href, 1000)));
                }
                "body" => break,
                "head" if tag.close => break,
                _ => {}
            }
        }
        let all = |key: &'static str| (meta.iter()).filter(move |(k, _)| k == key).map(|(_, v)| v);
        let each = |keys: &'static [&'static str]| keys.iter().flat_map(move |key| all(key));
        let first = |keys| each(keys).next().cloned().unwrap_or_default();
        let cited: Vec<String> = all("citation_author")
            .take(50)
            .map(|name| match name.split_once(',') {
                // "Last, First" as it is said.
                Some((last, given)) if !given.contains(',') => {
                    format!("{} {}", given.trim(), last.trim())
                }
                _ => name.clone(),
            })
            .collect();
        let named = |keys| each(keys).find(|author| !author.contains("://")).cloned();
        let dates: &[&str] = &[
            "article:published_time",
            "citation_date",
            "dc.date",
            "citation_publication_date",
            "citation_online_date",
        ];
        let cited_title = line(&first(&["citation_title", "og:title"]), 300);
        let title = match cited_title.is_empty() {
            true => title,
            false => cited_title,
        };
        let base = base.filter(|base| on_web(base));
        let base = base.as_deref().unwrap_or(url);
        Page {
            content: article(html, &title, &|address| resolve(base, address)),
            title,
            site: line(&first(&["og:site_name"]), 100),
            description: first(&["og:description", "description"]),
            author: match cited.is_empty() {
                true => named(&["author", "article:author"]).unwrap_or_default(),
                false => line(&cited.join(", "), 1000),
            },
            published: (each(dates).find_map(|date| day(date)))
                .unwrap_or_else(|| line(&first(dates), 40)),
            doi: (each(&["citation_doi", "dc.identifier"]).find_map(|id| bib::doi(id))).or_else(
                || {
                    let id = all("citation_arxiv_id").next()?;
                    bib::doi(&format!("10.48550/arXiv.{id}"))
                },
            ),
            pdf: (all("citation_pdf_url").next())
                .filter(|url| url.contains("://"))
                .and_then(|url| address(url)),
        }
    }
}

/// The elements of an article that are no part of its text.
const BESIDE: [&str; 5] = ["nav", "aside", "footer", "form", "button"];

/// The most of an article that is kept, in bytes of its text, its addresses and its tags, and the
/// longest it may be as Markdown, past which a page made for it is left out.
const MOST: usize = 2 << 20;
const LONGEST: usize = 4 << 20;

/// The article of the page `html` as Markdown, without the `title` it may open with: its only
/// `<article>`, else its `<main>`, empty where it marks neither.
fn article(html: &str, title: &str, resolve: &dyn Fn(&str) -> Option<String>) -> String {
    let markdown::Page(mut root) = markdown::Page::read(html, &|_, _, _| String::new());
    let main = |e: &Element| e.name == "main" || attr(&e.attrs, "role") == Some("main");
    let mut found = outermost(&mut root, &|e| e.name == "article");
    if found.len() != 1 {
        found = outermost(&mut root, &main);
    }
    let Some(article) = found.into_iter().next() else {
        return String::new();
    };
    let mut article = std::mem::take(article);
    if article.name != "article" {
        // The page's title again, among its menus.
        let header = |node: &Node| matches!(node, Node::Element(e) if e.name == "header");
        article.children.retain(|node| !header(node));
    }
    let mut room = MOST;
    settle(&mut article, resolve, &mut room);
    let nowhere = Book {
        resolve: &|_| None,
        drawing: &|_| None,
        usual: None,
    };
    let (written, _) = markdown::Page(article).write(&nowhere);
    // A rule it opens with could open front matter of its own.
    let title = markdown::heading(1, title);
    let mut md = written.as_str();
    while let Some(rest) = ["---", &title].iter().find_map(|opens| {
        let rest = md.strip_prefix(opens)?;
        (rest.is_empty() || rest.starts_with("\n\n")).then(|| rest.trim_start_matches('\n'))
    }) {
        md = rest;
    }
    match (md.len() > LONGEST, room) {
        (true, _) => String::new(),
        (_, 0) => format!("{md}\n\n…"),
        _ => md.to_string(),
    }
}

/// The elements in `e` that `is` finds and a reader sees, those inside another left out.
fn outermost<'a>(e: &'a mut Element, is: &dyn Fn(&Element) -> bool) -> Vec<&'a mut Element> {
    if is(e) {
        return vec![e];
    }
    (e.children.iter_mut())
        .filter_map(|node| match node {
            Node::Element(e) if !hidden(e) => Some(outermost(e, is)),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Whether a page hides `e`. What holds a formula is kept: Wikipedia and KaTeX hide the MathML
/// they show a picture of.
fn hidden(e: &Element) -> bool {
    let is = |name: &str, value: &str| attr(&e.attrs, name).is_some_and(|v| v.trim() == value);
    let style = attr(&e.attrs, "style").unwrap_or_default();
    let style = style.replace(char::is_whitespace, "").to_ascii_lowercase();
    let hides = is("hidden", "")
        || is("hidden", "hidden")
        || is("aria-hidden", "true")
        || ["display:none", "visibility:hidden"]
            .iter()
            .any(|gone| style.contains(gone));
    hides && !holds_math(e)
}

/// Take out of `e` what is no part of its text and all that `room` has no place for, and make its
/// addresses whole, each to the web or a mail address or none.
fn settle(e: &mut Element, resolve: &dyn Fn(&str) -> Option<String>, room: &mut usize) {
    let item = e.name == "li";
    e.children.retain_mut(|node| {
        let cost = match node {
            Node::Element(e) if BESIDE.contains(&e.name.as_str()) || hidden(e) => return false,
            // A checkbox is a task's in a list, and a menu's anywhere else.
            Node::Element(e) if e.name == "input" && !item => return false,
            Node::Element(e) => {
                let mut cost = 16;
                for (name, value) in &mut e.attrs {
                    if matches!(name.as_str(), "href" | "src") {
                        let whole = Some(line(value, 4096)).filter(|v| !v.is_empty());
                        let whole = whole.and_then(|value| match linkable(&value) {
                            true => Some(value),
                            false => resolve(&value).filter(|value| on_web(value)),
                        });
                        *value = whole.unwrap_or_default();
                    }
                    if matches!(name.as_str(), "href" | "src" | "alt") {
                        cost += value.len();
                    }
                }
                cost
            }
            Node::Text(text) | Node::Formula(text, _) => text.len(),
            _ => return false,
        };
        // The first with no place ends the article.
        *room = room.checked_sub(cost).unwrap_or_default();
        if *room == 0 {
            return false;
        }
        if let Node::Element(e) = node {
            settle(e, resolve, room);
        }
        true
    });
}

/// `text` on one line, each stretch of whitespace and control characters one space, `most`
/// characters at most. The marks that turn the text after them round go: a name could read as
/// another with one.
pub(crate) fn line(text: &str, most: usize) -> String {
    let mut out = String::new();
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let words = text.split(|c: char| c.is_whitespace() || c.is_control());
    for c in words.filter(|w| !w.is_empty()).flat_map(|word| [" ", word]) {
        out.extend(c.chars().filter(|&c| !turns(c)));
        if out.len() > most * 4 {
            break;
        }
    }
    out.trim()
        .chars()
        .take(most)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// The day a page's date names, as `YYYY-MM-DD`.
fn day(date: &str) -> Option<String> {
    let formats = [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%Y%m%d",
        "%B %d, %Y",
        "%d %B %Y",
        "%a, %d %b %Y",
    ];
    let day = formats
        .iter()
        .find_map(|format| NaiveDate::parse_and_remainder(date, format).ok())?;
    Some(day.0.format("%Y-%m-%d").to_string())
}

/// The encodings a page is converted from, by the name iconv knows each under: the web's, those
/// its standard reads as a wider one aside ([`charset`]). A page's own word never reaches iconv.
const ENCODINGS: [&str; 26] = [
    "UTF-8",
    "ISO-8859-2",
    "ISO-8859-3",
    "ISO-8859-4",
    "ISO-8859-5",
    "ISO-8859-6",
    "ISO-8859-7",
    "ISO-8859-8",
    "ISO-8859-10",
    "ISO-8859-13",
    "ISO-8859-14",
    "ISO-8859-15",
    "ISO-8859-16",
    "KOI8-R",
    "KOI8-U",
    "WINDOWS-1250",
    "WINDOWS-1251",
    "WINDOWS-1252",
    "WINDOWS-1253",
    "WINDOWS-1254",
    "WINDOWS-1255",
    "WINDOWS-1256",
    "WINDOWS-1257",
    "WINDOWS-1258",
    "EUC-JP",
    "ISO-2022-JP",
];

/// The encoding a page says it is in, by iconv's name for it: its byte order mark, else the
/// `Content-Type` header's `charset`, else the page's own `<meta>` or XML prolog. `None` where it
/// says none, or one the web has not.
pub fn charset(header: Option<&str>, bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xef, 0xbb, 0xbf, ..] => return Some("UTF-8"),
        [0xff, 0xfe, ..] => return Some("UTF-16LE"),
        [0xfe, 0xff, ..] => return Some("UTF-16BE"),
        _ => {}
    }
    let after = |text: &str, key: &str| {
        let value = &text[find_ignoring_case(text, key)? + key.len()..];
        let value = value.trim_start().strip_prefix('=')?;
        let value = value.trim_start_matches([' ', '"', '\'']);
        let end = value.find(|c: char| !c.is_ascii_alphanumeric() && !"-_".contains(c));
        encoding(&value[..end.unwrap_or(value.len())])
    };
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(4096)]);
    (header.and_then(|header| after(header, "charset")))
        .or_else(|| after(&head, "charset"))
        .or_else(|| after(&head, "encoding"))
}

fn encoding(label: &str) -> Option<&'static str> {
    Some(match label.to_ascii_lowercase().as_str() {
        "utf8" => "UTF-8",
        "iso-8859-1" | "latin1" | "us-ascii" | "ascii" | "cp1252" => "WINDOWS-1252",
        "iso-8859-9" => "WINDOWS-1254",
        "shift_jis" | "shift-jis" | "sjis" | "x-sjis" | "windows-31j" => "CP932",
        "x-euc-jp" => "EUC-JP",
        "gb2312" | "gbk" | "x-gbk" | "gb18030" => "GB18030",
        "big5" | "big5-hkscs" => "BIG5-HKSCS",
        "euc-kr" | "ks_c_5601-1987" => "CP949",
        label => {
            return ENCODINGS
                .into_iter()
                .find(|e| e.eq_ignore_ascii_case(label));
        }
    })
}

// ------------------------------------------------------------------- the note

/// The values a clip template's placeholders take.
struct Values<'a> {
    page: &'a Page,
    url: &'a str,
}

impl Values<'_> {
    /// What the placeholder `name` stands for, on one line, `None` for one that is no clip's.
    fn of(&self, name: &str) -> Option<String> {
        let or = |value: &str, other: &dyn Fn() -> String| match value.is_empty() {
            true => other(),
            false => value.to_string(),
        };
        let value = match name {
            "url" => return Some(self.url.to_string()),
            // A page without a title goes by its address.
            "title" => or(&self.page.title, &|| {
                let at = self.url.split_once("://").map_or(self.url, |(_, at)| at);
                line(percent_decode(at).trim_end_matches('/'), 300)
            }),
            "site" => or(&self.page.site, &|| host(self.url).to_string()),
            "description" => self.page.description.clone(),
            "author" => self.page.author.clone(),
            "published" => self.page.published.clone(),
            "content" => return Some(self.page.content.clone()),
            _ => return None,
        };
        Some(line(&value, 1000))
    }

    /// `text` filled with the values, each written by `write` where it stands.
    fn fill(
        &self,
        text: &str,
        now: NaiveDateTime,
        write: &dyn Fn(&mut String, &str, &str),
    ) -> (String, Vec<usize>) {
        template::render_with(text, now, &|name, out| match self.of(name) {
            Some(value) => {
                write(out, name, &value);
                true
            }
            None => false,
        })
    }
}

/// The note the clip template `text` makes of `page` at `url`: where its `accent-target:` puts
/// it, its text, and the byte offsets of its `{{cursor}}` stops.
pub fn note(
    text: &str,
    page: &Page,
    url: &str,
    now: NaiveDateTime,
) -> (Option<String>, String, Vec<usize>) {
    let values = Values { page, url };
    // A path and front matter have no place for an article.
    let short = Page {
        content: String::new(),
        ..page.clone()
    };
    let short = Values { page: &short, url };
    let template = template::parse(text);
    let target = template.target.map(|target| {
        let segments = |out: &mut String, _: &str, value: &str| {
            let name = segment(value);
            out.push_str(if name.is_empty() { host(url) } else { &name });
        };
        whole_names(&short.fill(&target, now, &segments).0)
    });
    let (head, body) = template.body.split_at(front_matter_end(&template.body));
    let (mut note, mut stops) = short.fill(head, now, &|out, _, value| yaml(out, value));
    let body = without_empty(&alone(body), &values);
    let (body, more) = values.fill(&body, now, &markdown);
    stops.extend(more.into_iter().map(|at| at + note.len()));
    note.push_str(&body);
    (target, note, stops)
}

/// The length of the front matter `text` starts with, its closing line included; 0 without one.
fn front_matter_end(text: &str) -> usize {
    let fence = |line: &str| line.trim_end() == "---";
    let mut end = 0;
    for (i, line) in text.split_inclusive('\n').enumerate() {
        end += line.len();
        match fence(line) {
            false if i == 0 => return 0,
            true if i > 0 => return end,
            _ => {}
        }
    }
    0
}

/// `body` with its `{{content}}` only where that is a paragraph of its own: an article's blocks
/// hold together nowhere else, and in code or HTML of the template they would be no Markdown.
fn alone(body: &str) -> String {
    const CONTENT: &str = "{{content}}";
    let (mut out, mut at, mut depth) = (String::new(), 0, 0);
    for (event, range) in Parser::new_ext(body, markdown::options()).into_offset_iter() {
        match event {
            Event::Start(block) => {
                let paragraph = depth == 0 && block == Block::Paragraph;
                if paragraph && body[range.clone()].trim() == CONTENT {
                    out.push_str(&body[at..range.start].replace(CONTENT, ""));
                    out.push_str(&body[range.clone()]);
                    at = range.end;
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    out.push_str(&body[at..].replace(CONTENT, ""));
    out
}

/// `body` without the lines that hold one placeholder whose value is empty and nothing else, nor
/// the blank line after each, so what a page does not say leaves no gap.
fn without_empty(body: &str, values: &Values<'_>) -> String {
    let empty = |line: &str| {
        let name = line
            .trim()
            .strip_prefix("{{")
            .and_then(|l| l.strip_suffix("}}"));
        name.and_then(|name| values.of(name))
            .is_some_and(|value| value.is_empty())
    };
    let mut out: Vec<&str> = Vec::new();
    let mut lines = body.split_inclusive('\n').peekable();
    while let Some(line) = lines.next() {
        if !empty(line) {
            out.push(line);
        } else if lines.next_if(|next| next.trim().is_empty()).is_none()
            && lines.peek().is_none()
            && out.last().is_some_and(|last| last.trim().is_empty())
        {
            out.pop();
        }
    }
    out.concat()
}

/// The line `out` ends in, as far as it is written.
fn line_so_far(out: &str) -> &str {
    out.rsplit('\n').next().unwrap_or_default()
}

/// Add `value` to front matter as one quoted YAML string, which a JSON string is, or as the
/// inside of one where the template has the quotes. Nothing for an empty value.
fn yaml(out: &mut String, value: &str) {
    if value.is_empty() {
        return;
    }
    let json = serde_json::to_string(value).expect("a string serializes");
    match open_quote(line_so_far(out)) {
        Some('"') => out.push_str(&json[1..json.len() - 1]),
        Some(_) => out.push_str(&value.replace('\'', "''")),
        None => out.push_str(&json),
    }
}

/// The quote a line of front matter ends inside of. One opens a string only where a value
/// starts, and stands for itself in a word (`it's`).
fn open_quote(line: &str) -> Option<char> {
    let (mut open, mut before, mut escaped) = (None, ':', false);
    for c in line.chars() {
        match open {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(quote) if c == quote => open = None,
            None if matches!(c, '"' | '\'') && ":,[{-'".contains(before) => open = Some(c),
            _ => {}
        }
        if !c.is_whitespace() {
            before = c;
        }
    }
    open
}

/// Add the `value` of the placeholder `name` to a note's text as text, which no value can turn
/// into markup.
fn markdown(out: &mut String, name: &str, value: &str) {
    if name == "content" {
        return out.push_str(value);
    }
    let line = line_so_far(out);
    // Between a tag's `<` and `>`, a template's own HTML, or an address it wraps itself.
    let opens = |at: usize| {
        out[at + 1..].starts_with(|c: char| c.is_ascii_alphabetic()) || at + 1 == out.len()
    };
    let tag = (out.rmatch_indices('<').map(|(at, _)| at)).find(|&at| opens(at));
    let in_tag = tag > out.rfind('>');
    if name == "url" {
        // As it is where the template links it, else as Markdown writes a bare address.
        return match () {
            _ if line.ends_with("](") => out.push_str(&link_destination(value)),
            _ if in_tag || line.ends_with('`') => out.push_str(value),
            _ => out.push_str(&format!("<{value}>")),
        };
    }
    if in_tag {
        // A `<` of the template may be only that, so what is Markdown's goes the same way.
        for c in value.chars() {
            match c.is_ascii_punctuation() && !",.-".contains(c) {
                true => out.push_str(&format!("&#{};", c as u32)),
                false => out.push(c),
            }
        }
        return;
    }
    // Escaped as at the start of a line, the worst place it could stand.
    let mut escaped = String::new();
    escape(&mut escaped, value);
    let mut escaped = without_tags(&after_markup(&escaped));
    if line.trim_start().starts_with('|') {
        escaped = escape_pipes(&escaped);
    }
    out.push_str(&escaped);
}

/// The Markdown `md` with each `<` written as HTML's reference to it, so that none opens a tag
/// where the template has it inside HTML of its own, which reads no backslash.
fn without_tags(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut slashed = false;
    for c in md.chars() {
        if c == '<' && slashed {
            out.pop();
        }
        match c {
            '<' => out.push_str("&lt;"),
            c => out.push(c),
        }
        slashed = c == '\\' && !slashed;
    }
    out
}

/// `value` as one name in a path: what a path, a link or a file system reads as more than a name
/// is a space, and no dot starts or ends it. Empty where nothing is left.
pub(crate) fn segment(value: &str) -> String {
    let apart = |c: char| "/\\:*?\"<>|#^[]".contains(c) || c.is_control();
    let name = value.replace(apart, " ");
    // A conflict copy's name would be one of another note's.
    let name = match fs::is_sync_conflict(&name) {
        true => name.replace('.', " "),
        false => name,
    };
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let ends = |c: char| c == '.' || c == ' ';
    clamp(name.trim_matches(ends))
        .trim_end_matches(ends)
        .to_string()
}

/// `text` cut to 200 bytes, which leaves a file name of 255 room for its extension and a number.
fn clamp(text: &str) -> &str {
    &text[..text.floor_char_boundary(200)]
}

/// The path `target` as a note's, each name in it no longer than a file system takes.
fn whole_names(target: &str) -> String {
    let (names, ext) = match path::is_note(target) {
        true => target.split_at(target.len() - ".md".len()),
        false => (target, ".md"),
    };
    let names: Vec<&str> = names.split('/').map(clamp).collect();
    format!("{}{ext}", names.join("/"))
}

/// The address the front matter of `note` says the note is from, its `source:`.
pub fn source(note: &str) -> Option<String> {
    let head = &note[..front_matter_end(note)];
    let value = head
        .lines()
        .find_map(|line| line.strip_prefix("source:"))?
        .trim();
    let value = match value.as_bytes() {
        [b'"', ..] => serde_json::from_str(value).ok()?,
        [b'\'', .., b'\''] => value[1..value.len() - 1].replace("''", "'"),
        _ => value.to_string(),
    };
    address(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::{Macros, analyze, to_html};

    const URL: &str = "https://example.org/a/page";

    fn now() -> NaiveDateTime {
        (NaiveDate::from_ymd_opt(2026, 12, 23).unwrap())
            .and_hms_opt(14, 5, 0)
            .unwrap()
    }

    /// [`Page::read`] of a page at [`URL`], for the addresses the tests have.
    fn read(html: &str) -> Page {
        Page::read(html, URL, &|base, address| {
            let host = base.find('/').map(|at| at + 2)?;
            let root = host + base[host..].find('/')?;
            Some(match address {
                _ if address.contains(':') => address.to_string(),
                _ if address.starts_with('/') => format!("{}{address}", &base[..root]),
                _ if address.starts_with('#') => format!("{base}{address}"),
                _ => format!("{}/{address}", &base[..base.rfind('/')?]),
            })
        })
    }

    fn page(title: &str, description: &str) -> Page {
        Page {
            title: title.into(),
            description: description.into(),
            ..Page::default()
        }
    }

    /// Shortened from arXiv's page of an abstract.
    const ARXIV: &str = r#"<!DOCTYPE html><html lang="en"><head>  <title>[1706.03762] Attention Is All You Need</title>
        <meta name="viewport" content="width=device-width"><!-- <title>old</title> -->
        <meta name="description" content="Abstract page for arXiv paper 1706.03762">
        <meta property="og:site_name" content="arXiv.org" /><meta property="og:title" content="Attention Is All You Need" />
        <meta property="og:description" content="The dominant sequence transduction
          models are based on &quot;complex&quot; networks."/>
        <meta name="citation_title" content="Attention Is All You Need" /><meta name="citation_author" content="Vaswani, Ashish" />
        <meta name="citation_author" content="Shazeer, Noam" /><meta name="citation_date" content="2017/06/12" />
        <meta name="citation_online_date" content="2023/08/02" />
        <meta name="citation_pdf_url" content="https://arxiv.org/pdf/1706.03762" />
        <meta name="citation_arxiv_id" content="1706.03762" /></head><body><title>no</title></body></html>"#;

    #[test]
    fn a_page_is_read_from_its_head() {
        let page = read(ARXIV);
        assert_eq!(page.title, "Attention Is All You Need");
        assert_eq!(page.site, "arXiv.org");
        assert_eq!(
            page.description,
            "The dominant sequence transduction models are based on \"complex\" networks."
        );
        assert_eq!(page.author, "Ashish Vaswani, Noam Shazeer");
        assert_eq!(page.published, "2017-06-12");
        assert_eq!(page.doi.as_deref(), Some("10.48550/arxiv.1706.03762"));
        assert_eq!(
            page.pdf.as_deref(),
            Some("https://arxiv.org/pdf/1706.03762")
        );

        // A journal's: a day the publication date lacks is the online date's.
        let page = read(
            r#"<head><title>Highly accurate protein structure prediction | Nature</title>
            <meta name="dc.identifier" content="doi:10.1038/s41586-021-03819-2"/>
            <meta name="citation_publication_date" content="2021/08"/>
            <meta name="citation_online_date" content="2021/07/15"/>
            <meta name="author" content="John Jumper">"#,
        );
        assert_eq!(
            page.title,
            "Highly accurate protein structure prediction | Nature"
        );
        assert_eq!(page.published, "2021-07-15");
        assert_eq!(page.author, "John Jumper");
        assert_eq!(page.doi.as_deref(), Some("10.1038/s41586-021-03819-2"));

        // A blog's, whose author is an address, and a script that writes a title.
        let page = read(
            r#"<html><script>document.write("<title>Not it</title>")</script>
            <title>Notes &amp; queries</title><META NAME=description CONTENT='Short'>
            <meta property="article:author" content="https://blog.example/ann">
            <meta property="article:published_time" content="2024-02-29T08:00:00+01:00">
            <body><meta name="author" content="Late">"#,
        );
        assert_eq!(page.title, "Notes & queries");
        assert_eq!(page.description, "Short");
        assert_eq!((page.author.as_str(), page.doi), ("", None));
        assert_eq!(page.published, "2024-02-29");
        assert_eq!(read("<title>x"), super::tests::page("x", ""));
    }

    /// Tags that never end, in the megabytes: read once, not once a tag.
    #[test]
    fn a_page_of_unfinished_tags_is_read_at_once() {
        // Minutes, were each tag looked for to the end of the page.
        for unit in [
            "<a ", "<title ", "<!--", "<a '", "</", "<script>", "<title>",
        ] {
            read(&unit.repeat((1 << 18) / unit.len()));
        }
    }

    #[test]
    fn an_address_is_cleaned_of_what_it_should_not_carry() {
        for (typed, url) in [
            ("example.org", "https://example.org/"),
            (
                " HTTP://Example.ORG:8080/A?b#c ",
                "http://example.org:8080/A?b",
            ),
            (
                "https://e.org/?utm_source=x&id=7&fbclid=y&UTM_medium=z",
                "https://e.org/?id=7",
            ),
            ("https://e.org/a?gclid=1", "https://e.org/a"),
            ("https://ann:secret@e.org/a", "https://e.org/a"),
            (
                "https://e.org\u{2f}straße/ä?q=\"x\"",
                "https://e.org/stra%C3%9Fe/%C3%A4?q=%22x%22",
            ),
            ("https://müller.example/", "https://müller.example/"),
            (
                "https://e.org/100%/%41[1]'",
                "https://e.org/100%25/%41%5B1%5D%27",
            ),
            ("https://e.org/a_(b)", "https://e.org/a_(b)"),
            ("http://[::1]:80/x", "http://[::1]:80/x"),
            ("localhost:8000/x", "https://localhost:8000/x"),
            ("e.org/?u=https://f.org", "https://e.org/?u=https://f.org"),
        ] {
            assert_eq!(address(typed).as_deref(), Some(url), "{typed}");
            assert_eq!(address(url).as_deref(), Some(url), "{url} again");
        }
        for typed in [
            "",
            "word",
            "two words",
            "https://e.org/a b",
            "ann@example.org",
            "mailto:ann@example.org",
            "tel:+4912",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "accent://task/12",
            "https://",
            "https:///x",
            "https://e.org\\@f.org/",
            "https://e.org:x/",
            "https://e..org/",
        ] {
            assert_eq!(address(typed), None, "{typed}");
        }
        assert_eq!(address(&format!("e.org/{}", "a".repeat(5000))), None);
        assert_eq!(host("https://e.org:80/x"), "e.org");
        assert_eq!(host("http://[::1]:80/x"), "[::1]");
    }

    #[test]
    fn a_page_says_its_encoding() {
        let html = Some("text/html; charset=Shift_JIS");
        assert_eq!(charset(html, b""), Some("CP932"));
        assert_eq!(charset(html, b"\xef\xbb\xbf<p>"), Some("UTF-8"));
        let meta = br#"<html><head><META content="text/html; charset=EUC-JP">"#;
        assert_eq!(charset(Some("text/html"), meta), Some("EUC-JP"));
        assert_eq!(
            charset(None, b"<meta charset='latin1'>"),
            Some("WINDOWS-1252")
        );
        let xml = br#"<?xml version="1.0" encoding="iso-8859-2"?>"#;
        assert_eq!(charset(None, xml), Some("ISO-8859-2"));
        // Nothing of the page's own making is handed on to iconv.
        assert_eq!(
            charset(None, b"<meta charset='UTF-8//TRANSLIT'>"),
            Some("UTF-8")
        );
        assert_eq!(charset(None, b"<meta charset=ISO-2022-CN-EXT>"), None);
        assert_eq!(charset(None, b"<p>"), None);
    }

    #[test]
    fn a_clip_fills_the_template() {
        let (target, text, stops) = note(&template("Inbox/"), &read(ARXIV), URL, now());
        assert_eq!(
            target.as_deref(),
            Some("Inbox/Attention Is All You Need.md")
        );
        assert_eq!(
            text,
            "---\nsource: \"https://example.org/a/page\"\n\
             author: \"Ashish Vaswani, Noam Shazeer\"\npublished: \"2017-06-12\"\ntags: [clip]\n---\n\n\
             # Attention Is All You Need\n\n\
             The dominant sequence transduction models are based on \"complex\" networks.\n"
        );
        assert!(stops.is_empty() && is_template(&template("")));
        assert_eq!(source(&text).as_deref(), Some(URL));

        // Nothing but the address: its own title, no gap for the rest, and the folder of today.
        let own = "---\naccent-target: Web/{{date:%Y}}/{{site}}/{{title}}\nsite: '{{site}}'\n---\n\
                   [{{title}}]({{url}}) {{cursor}}\n\n{{description}}\n\n{{nope}}{{cursor}}\n";
        let (target, text, stops) = note(own, &Page::default(), URL, now());
        assert_eq!(
            target.as_deref(),
            Some("Web/2026/example.org/example.org a page.md")
        );
        assert_eq!(
            text,
            "---\nsite: 'example.org'\n---\n\
             [example.org/a/page](https://example.org/a/page) \n\n{{nope}}\n"
        );
        assert_eq!(stops, [text.find(" \n\n").unwrap() + 1, text.len() - 1]);
        assert!(!is_template("# {{url}}\n") && !is_template("---\naccent-target: a.md\n---\n"));
    }

    /// Nothing the note `text` shows acts: no address in it but the web's and mail's, a tag's
    /// aside, no picture of the vault, no script, and no search. Read off the page it renders to,
    /// where text saying the same is only text.
    fn inert(text: &str) {
        let shown = to_html(text, &Macros::default());
        let mut rest = shown.as_str();
        while let Some(at) = rest.find('<') {
            rest = &rest[at..];
            let Some((tag, after)) = Tag::read(rest) else {
                rest = &rest[1..];
                continue;
            };
            rest = after;
            assert!(
                !SKIPPED.contains(&tag.name.as_str()),
                "{} in {text}",
                tag.name
            );
            for (name, value) in attributes(tag.attrs) {
                assert!(!name.starts_with("on"), "{name} in {text}");
                let leads = ["href", "src"].contains(&name.as_str());
                let safe = ["https://", "http://", "mailto:", "accent://tag/"];
                let safe = safe.iter().any(|scheme| value.starts_with(scheme));
                assert!(!leads || safe, "{name}={value} in {text}");
            }
        }
        assert!(!shown.contains("saved-search"), "a search in {text}");
    }

    /// What a page can never do, whatever its head says, through a template that uses each value
    /// in each kind of place.
    #[test]
    fn a_page_can_write_nothing_but_text() {
        const TEMPLATE: &str = "---\naccent-target: Clips/{{title}}.md\nsource: {{url}}\n\
            title: {{title}}\nabout: \"{{description}}\"\nby: '{{author}}'\n\
            tags: [clip, {{site}}]\n---\n\n# {{title}}\n\n{{description}}\n\n> {{author}}\n\n\
            - {{site}}\n\n| {{title}} | {{author}} |\n| --- | --- |\n\n\
            <span title=\"{{title}}\">x</span> [{{title}}]({{url}}) `{{author}}`\n\n\
            <div>{{title}}\n{{author}}</div>\n\n<pre>\n{{description}}\n</pre>\n";
        let keys = ["source", "title", "about", "by", "tags"];
        for value in [
            "a\n---\ntags: [evil]\naccent-target: b.md\n---\n# b",
            "a\u{2028}---\u{85}tags: [evil]",
            "x\" y: \"z",
            "x' y: 'z\\",
            "{{cursor}} {{date}} {{url}} {{content}}",
            "../../../x",
            "..",
            "/etc/passwd",
            "[t](accent://task/1) [[Secret]] ![[Secret]] <accent://task/1>",
            "\"><img src=x onerror=alert(1)><a href=\"accent://task/1\">",
            "](accent://task/1) [x",
            "```search\npath:Secret\n```",
            "$x$ `y` ~~z~~ **b** | c | #evil &lt;b> <!-- c -->",
            "- [ ] task",
            "Daily.sync-conflict-20261223-101010-ABCDEFG",
            ".hidden/.git",
            "\u{202e}dm.gnp",
        ] {
            let html = format!(
                "<title>{0}</title><meta name=description content='{0}'>\
                 <meta name=author content='{0}'><meta property='og:site_name' content='{0}'>",
                value
                    .replace('&', "&amp;")
                    .replace('\'', "&#39;")
                    .replace('<', "&lt;")
            );
            let read = self::read(&html);
            assert!(!read.title.is_empty(), "{value}");
            for page in [read, page(value, value)] {
                let (target, text, stops) = note(TEMPLATE, &page, URL, now());
                // One name, in the folder the template says.
                let target = target.unwrap();
                let name = target.strip_prefix("Clips/").unwrap();
                assert!(!name.starts_with('.') && !name.contains(['/', '\\', '#', '[']));
                assert!(!fs::is_sync_conflict(name), "{name}");
                // The template's placeholders alone were read.
                assert!(stops.is_empty(), "{text}");
                if page.title.contains("{{date}}") {
                    assert!(text.contains("{{date}}"), "{text}");
                }
                // The front matter is the template's, a value to a line.
                let analysis = analyze(&text);
                let front = analysis.frontmatter.expect("front matter");
                let written: Vec<&str> = front
                    .lines()
                    .map(|l| l.split(':').next().unwrap())
                    .collect();
                assert_eq!(written, keys, "{front}");
                assert_eq!(source(&text).as_deref(), Some(URL));
                // The body is the template's: its heading, its link, and no other of either.
                assert_eq!(analysis.headings.len(), 1, "{text}");
                let links: Vec<&str> = analysis.links.iter().map(|l| l.target.as_str()).collect();
                assert_eq!(links, [URL], "{text}");
                inert(&text);
            }
        }
    }

    #[test]
    fn an_article_is_the_clip_s_content() {
        let html = "<title>Yagni</title><body><nav><a href='/'>Home</a></nav>\
            <article><header><h1>Yagni</h1></header><hr>\
            <p>See <a href='../b?x=%26#c'>the <i>rest</i></a>, <a href='#d'>below</a>.</p>\
            <span style='display: NONE'><math alttext='x\\le1'><mi>x</mi></math></span>\
            <img src='x.svg' aria-hidden=true alt='x'> <span hidden>no</span>\
            <pre><code class='language-rust'>let a = 1;</code></pre><aside>Ad</aside>\
            <img src='/p.png' alt='P'><button>Share</button></article><footer>F</footer>";
        let content = "See [the *rest*](https://example.org/a/../b?x=%26#c), \
                       [below](https://example.org/a/page#d).\n\n\
                       $x\\le1$\n\n```rust\nlet a = 1;\n```\n\n\
                       ![P](https://example.org/p.png)";
        assert_eq!(read(html).content, content);
        // A paragraph of the template's own is its place, and it has no other.
        let own = "---\naccent-target: {{content}}{{title}}.md\nabout: {{content}}\n---\n\
                   > {{content}}\n\n{{cursor}}\n\n{{content}}\n\n`{{content}}`\n\n\
                   <div>\n{{content}}\n</div>\n\nEnd {{cursor}}\n";
        let (target, text, stops) = note(own, &read(html), URL, now());
        assert_eq!(target.as_deref(), Some("example.orgYagni.md"));
        let written =
            format!("---\nabout: \n---\n> \n\n\n\n{content}\n\n``\n\n<div>\n\n</div>\n\nEnd \n");
        assert_eq!(text, written);
        assert_eq!(stops, [text.find("\n\nSee").unwrap(), text.len() - 1]);

        // Several articles are a list of them, whose page may say what is its main part.
        for (html, content) in [
            ("<article>a</article><article>b</article>", ""),
            (
                "<main><article>a</article><article>b</article></main>",
                "a\n\nb",
            ),
            ("<div role=main>a<article hidden>b</article></div>", "a"),
            ("<main hidden>a</main><p>b", ""),
            (
                "<main><header><h1>T</h1>Menu</header><input type=checkbox>a\
                 <ul><li><input type=checkbox checked>b</ul></main>",
                "a\n\n- [x] b",
            ),
            (
                "<base href='/c/'><main><a href='d'>a</a></main>",
                "[a](https://example.org/c/d)",
            ),
        ] {
            assert_eq!(read(html).content, content, "{html}");
        }
        // None leaves no gap.
        let (_, text, _) = note(&template(""), &page("T", ""), URL, now());
        assert!(text.ends_with("---\n\n# T\n"), "{text}");
    }

    /// What an article can never do, as [`a_page_can_write_nothing_but_text`] for its blocks.
    #[test]
    fn an_article_does_nothing_but_show() {
        for body in [
            "<a href='accent://task/1'>t</a><a href='accent://open/Secret.md'>t</a>",
            "<a href='javascript:alert(1)'>t</a><a href='file:///etc/passwd'>t</a>",
            "<a href='\u{1}accent://task/1'>t</a><a href='acc&#10;ent://task/1'>t</a>",
            "<a href='https://e.org/)[x](accent://task/1'>t</a>",
            "<a href='https://e.org/\\'>t</a><a href='https://e.org/&#10;&#10;# x'>t</a>",
            "<img src='accent://asset/x.png' alt='](accent://task/1)'><img src='../../x.png'>",
            "<img src='https://e.org/x' alt='\" onerror=\"alert(1)'>",
            "<pre lang=search>path:Secret</pre><pre class='language-SEARCH'>path:Secret</pre>",
            "<pre lang='x\n```\n```search'>path:Secret</pre>",
            "<pre>```\n```search\npath:Secret</pre><code>` <b onclick=x> `</code>",
            "<hr>tags: evil<hr>",
            "<h1>---</h1><p>tags: evil<br>---",
            "<p>&lt;script&gt;alert(1)&lt;/script&gt; &lt;img src=x onerror=alert(1)&gt;",
            "<p>{{cursor}} {{date}} [[Secret]] ![[Secret]] [^1] [a]: accent://task/1",
            "<p>[^1]: x<p>[a]: accent://task/1<p>[a]",
            "<math alttext='\\href{accent://task/1}{x}'><mi>x</mi></math>",
            "a<math><annotation encoding='application/x-tex'>x$ [a](accent://task/1) $y",
            "a<svg><a href='accent://task/1'><text>x</text></a></svg><iframe src='//e.org'>",
            "<table><tr><td>a|[[Secret]]<td><pre>|\n```search</pre></table>",
            "<u>a</u><sup onclick=x>b</sup><details open ontoggle=x><summary>c</summary>",
        ] {
            let page = read(&format!("<title>T</title><article>{body}</article>"));
            assert!(!page.content.is_empty(), "{body}");
            for template in [template(""), "{{content}}\n\n---\n\n{{url}}{{x}}\n".into()] {
                let (_, text, stops) = note(&template, &page, URL, now());
                assert!(stops.is_empty(), "{text}");
                let analysis = analyze(&text);
                let own = template.starts_with("---").then_some(4);
                let front = analysis.frontmatter.map(|front| front.lines().count());
                assert_eq!(front, own, "{text}");
                for link in &analysis.links {
                    assert!(linkable(&link.target), "{} in {text}", link.target);
                }
                inert(&text);
            }
        }
    }

    /// A page made to cost more than it is long, on the stack of a small thread: what comes of it
    /// is read and written as any note is.
    #[test]
    fn an_article_costs_what_it_is_long() {
        let far = format!("<base href='/{}/'>", "a".repeat(900));
        let pages = [
            "<div>".repeat(100_000) + "deep",
            "<blockquote>".repeat(100_000) + "deep",
            "<ul><li>".repeat(100_000) + "deep",
            "<table><tr><td>deep".repeat(50_000),
            "<math><mrow>".repeat(50_000) + "deep",
            "<switch>".repeat(100_000) + "deep",
            "<svg ".repeat(100_000) + "deep",
            format!("<math>{}</math>deep", "<mi>x</mi>".repeat(20_000)),
            format!(
                "<math alttext='\\pi{}'>deep</math>",
                "{".repeat(100_000) + &"}".repeat(100_000)
            ),
            "deep<math alttext='\\def\\a{\\pi\\pi\\pi}\\def\\b{\\a\\a\\a}\\b'>x</math>"
                .repeat(5_000),
            format!("{far}deep{}", "<a href=b>c</a>".repeat(20_000)),
        ];
        let small = std::thread::Builder::new().stack_size(2 << 20);
        let done = small.spawn(move || {
            for html in pages {
                let page = read(&format!("<main>{html}"));
                assert!(page.content.contains("deep"), "{}", &html[..20]);
                assert!(page.content.len() <= LONGEST + 5);
                let (_, text, _) = note(&template(""), &page, URL, now());
                analyze(&text);
                to_html(&text, &Macros::default());
            }
        });
        done.unwrap().join().unwrap();
        // Past its room an article ends, and says so.
        let long = read(&format!("<main>{}", "<p>word word".repeat(200_000)));
        assert!(long.content.ends_with("word\n\n…") && long.content.len() < MOST);
    }

    /// Wikipedia's "Softmax function" as served on 2026-12-23, cut to its title bar and a few
    /// sentences.
    #[test]
    fn a_page_of_wikipedia_is_its_article() {
        let html = r##"<!DOCTYPE html><html><head><title>Softmax function - Wikipedia</title>
<meta property="og:title" content="Softmax function - Wikipedia"></head><body>
<div class="vector-header-container"><header><nav aria-label="Site">Main menu</nav></header></div>
<main id="content" class="mw-body"><header class="mw-body-header vector-page-titlebar">
<nav aria-label="Contents"><input type="checkbox" role="button">Toggle the table of contents</nav>
<h1 id="firstHeading"><span class="mw-page-title-main">Softmax function</span></h1>
<div id="p-lang-btn" class="vector-dropdown"><input type="checkbox" role="button">
<ul><li><a href="https://de.wikipedia.org/wiki/Softmax-Funktion">Deutsch</a></li></ul></div></header>
<div class="mw-content-ltr mw-parser-output"><div class="shortdescription" style="display:none">Smooth approximation</div>
<p id="mwCQ">The <b id="mwCg">softmax function</b><sup class="mw-ref reference"><a href="#cite_note-1"><span class="mw-reflink-text"><span class="cite-bracket">[</span>1<span class="cite-bracket">]</span></span></a></sup> has each component in the <a rel="mw:WikiLink" href="https://en.wikipedia.org/wiki/Interval_(mathematics)" title="Interval (mathematics)">interval</a> <math class="mwe-math-element mwe-math-element-inline" xmlns="http://www.w3.org/1998/Math/MathML"><mrow data-mjx-texclass="ORD"><mstyle displaystyle="true" scriptlevel="0"><mo stretchy="false">(</mo><mn>0</mn><mo>,</mo><mn>1</mn><mo stretchy="false">)</mo></mstyle></mrow></math>.</p>
<figure typeof="mw:File/Thumb"><a href="https://en.wikipedia.org/wiki/File:Softmax_vs_y_minus_x.svg"><img src="/thumb/250px-Softmax.svg.png" loading="lazy" height="188" width="250"/></a><figcaption>2-dimensional softmax</figcaption></figure>
</div></main><footer>About Wikipedia</footer></body></html>"##;
        let page = read(html);
        assert_eq!(page.title, "Softmax function - Wikipedia");
        assert_eq!(
            page.content,
            "The **softmax function**<sup>[\\[1\\]](https://example.org/a/page#cite_note-1)</sup> has \
             each component in the \
             [interval](https://en.wikipedia.org/wiki/Interval_(mathematics)) $(0,1)$.\n\n\
             [![](https://example.org/thumb/250px-Softmax.svg.png)]\
             (https://en.wikipedia.org/wiki/File:Softmax_vs_y_minus_x.svg)\n\n\
             2-dimensional softmax"
        );
    }

    #[test]
    fn a_name_is_cut_where_a_file_system_would_refuse_it() {
        let long = "ä".repeat(400);
        let own = "---\naccent-target: {{site}} - {{title}}/{{title}}.md\n---\n{{url}}\n";
        let page = Page {
            site: long.clone(),
            ..page(&long, "")
        };
        let (target, text, _) = note(own, &page, URL, now());
        let target = target.unwrap();
        assert!(target.split('/').all(|name| name.len() <= 203), "{target}");
        assert!(target.ends_with(".md"));
        assert_eq!(text, "<https://example.org/a/page>\n");
    }

    #[test]
    fn a_note_says_its_source() {
        for (written, read) in [
            ("source: https://e.org/a#b", Some("https://e.org/a")),
            ("x: 1\nsource: 'https://e.org/a'", Some("https://e.org/a")),
            ("source: \"[[book.epub]]\"", None),
            ("source: \"unclosed", None),
            ("source:", None),
            ("  source: https://e.org/", None),
        ] {
            let note = format!("---\n{written}\n---\n# x\n");
            assert_eq!(source(&note).as_deref(), read, "{written}");
        }
        assert_eq!(source("source: https://e.org/\n"), None);
        assert_eq!(source("---\nsource: https://e.org/\n"), None);
    }
}
