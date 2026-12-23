//! A web page as a note: what its head says of it, and a clip template filled with that
//! (DESIGN.md, Notes). The apps fetch the page; everything read from it is hostile input, so a
//! value stands in the note as text and in its path as one name, whatever it holds.

use accent_drawio::html::{Tag, attributes, decode};
use chrono::{NaiveDate, NaiveDateTime};

use crate::markdown::{
    after_markup, escape, escape_pipes, find_ignoring_case, link_destination, percent_decode,
};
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
         {{{{description}}}}\n"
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
fn encode(out: &mut String, part: &str) {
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

/// What a page says of itself, each value on one line and no longer than a note can use. All of
/// it is empty for a page nothing could be fetched of.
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
    /// What the head of the page `html` says, from `<title>` and its `<meta>` tags: a scholarly
    /// page's `citation_…` ones, Open Graph's and the plain ones, in that order.
    pub fn read(html: &str) -> Page {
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
        Page {
            title: if cited_title.is_empty() {
                title
            } else {
                cited_title
            },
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

/// `text` on one line, each stretch of whitespace and control characters one space, `most`
/// characters at most. The marks that turn the text after them round go: a name could read as
/// another with one.
fn line(text: &str, most: usize) -> String {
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
    let template = template::parse(text);
    let target = template.target.map(|target| {
        let segments = |out: &mut String, _: &str, value: &str| {
            let name = segment(value);
            out.push_str(if name.is_empty() { host(url) } else { &name });
        };
        whole_names(&values.fill(&target, now, &segments).0)
    });
    let (head, body) = template.body.split_at(front_matter_end(&template.body));
    let (mut note, mut stops) = values.fill(head, now, &|out, _, value| yaml(out, value));
    let (body, more) = values.fill(&without_empty(body, &values), now, &markdown);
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
    let line = line_so_far(out);
    // Between a tag's `<` and `>`, a template's own HTML, or an address it wraps itself.
    let in_tag = line.rfind('<') > line.rfind('>');
    if name == "url" {
        // As it is where the template links it, else as Markdown writes a bare address.
        return match () {
            _ if line.ends_with("](") => out.push_str(&link_destination(value)),
            _ if in_tag || line.ends_with('`') => out.push_str(value),
            _ => out.push_str(&format!("<{value}>")),
        };
    }
    if in_tag {
        for c in value.chars() {
            match c {
                '&' | '<' | '>' | '"' | '\'' => out.push_str(&format!("&#{};", c as u32)),
                c => out.push(c),
            }
        }
        return;
    }
    // Escaped as at the start of a line, the worst place it could stand.
    let mut escaped = String::new();
    escape(&mut escaped, value);
    let mut escaped = after_markup(&escaped);
    if line.trim_start().starts_with('|') {
        escaped = escape_pipes(&escaped);
    }
    out.push_str(&escaped);
}

/// `value` as one name in a path: what a path, a link or a file system reads as more than a name
/// is a space, and no dot starts or ends it. Empty where nothing is left.
fn segment(value: &str) -> String {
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
        let page = Page::read(ARXIV);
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
        let page = Page::read(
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
        let page = Page::read(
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
        assert_eq!(Page::read("<title>x"), super::tests::page("x", ""));
    }

    /// Tags that never end, in the megabytes: read once, not once a tag.
    #[test]
    fn a_page_of_unfinished_tags_is_read_at_once() {
        let started = std::time::Instant::now();
        for unit in [
            "<a ", "<title ", "<!--", "<a '", "</", "<script>", "<title>",
        ] {
            Page::read(&unit.repeat((1 << 20) / unit.len()));
        }
        assert!(started.elapsed().as_secs() < 5, "{:?}", started.elapsed());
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
        let (target, text, stops) = note(&template("Inbox/"), &Page::read(ARXIV), URL, now());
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
            <span title=\"{{title}}\">x</span> [{{title}}]({{url}}) `{{author}}`\n";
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
            let read = Page::read(&html);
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
