//! A drawing in an ebook's page (`<svg>`) as a picture of its own: an SVG document of what it
//! draws, without its scripts, its animations and any reference out of the book, and with the
//! book's pictures it shows inside it, since a picture loads no other.

use accent_drawio::html::decode;
use quick_xml::Reader;
use quick_xml::escape::escape;
use quick_xml::events::{BytesStart, Event};

use super::{MAX_DEPTH, MAX_ENTRY, collapse};
use crate::Result;

/// What a drawing is written as.
#[derive(Debug, PartialEq)]
pub(super) enum Drawing {
    /// A picture of the book and nothing else, by its path in the zip: how a cover is wrapped.
    Picture(String),
    /// An SVG document, a picture of the book in it still [`EMBED`] and its path in the zip.
    Svg(String),
}

/// What an `<image>` of the book links to until [`embedded`] puts the picture in its place. Text
/// is written with its quotes escaped, so nothing else in the document reads as one.
const EMBED: &str = "xlink:href=\"epub:";

/// The elements left out with all inside them: what runs, what changes a reference later, and
/// what is no SVG.
const DROPPED: [&str; 9] = [
    "script",
    "foreignObject",
    "metadata",
    "handler",
    "set",
    "animate",
    "animateMotion",
    "animateTransform",
    "animateColor",
];

/// The elements that draw something, and those that only keep it for another to draw.
const DRAWS: [&str; 10] = [
    "path", "rect", "circle", "ellipse", "line", "polyline", "polygon", "text", "use", "image",
];
const KEEPS: [&str; 6] = ["defs", "symbol", "clipPath", "mask", "marker", "pattern"];

/// The drawing `xml` holds and what describes it, its title or its `aria-label`; `None` where it
/// draws nothing. `picture` gives an address in it the path in the zip of the book's picture it
/// leads to.
pub(super) fn read(
    xml: &str,
    picture: &dyn Fn(&str) -> Option<String>,
) -> Option<(Drawing, String)> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().check_end_names = false;
    let mut out = String::new();
    // The elements written and still open, and the prefix the drawing's own are written with.
    let mut open: Vec<String> = Vec::new();
    let mut prefix = None;
    let (mut label, mut title, mut css) = (String::new(), String::new(), String::new());
    // How much is drawn, the last picture of the book drawn, and whether it is drawn as it is.
    let (mut drawn, mut image, mut plain) = (0, None, true);
    loop {
        let event = reader.read_event().ok()?;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let full = tag.name();
                let (before, name) = full
                    .as_ref()
                    .rsplit_once(':')
                    .unwrap_or(("", full.as_ref()));
                let svg = *prefix.get_or_insert_with(|| before.to_string()) == before;
                let mut attrs = attributes(&tag, name, picture);
                let linked = attrs.iter().find(|(n, _)| n == "xlink:href");
                let lost = name == "image" && linked.is_none();
                if !svg || lost || DROPPED.contains(&name) || open.len() >= MAX_DEPTH {
                    if open.is_empty() {
                        return None;
                    }
                    if !empty {
                        reader.read_to_end(full).ok()?;
                    }
                    continue;
                }
                if name == "image" {
                    image = linked.and_then(|(_, at)| Some(at.strip_prefix("epub:")?.to_string()));
                }
                let kept = open.iter().any(|n| KEEPS.contains(&n.as_str()));
                drawn += usize::from(DRAWS.contains(&name) && !kept);
                plain &= matches!(name, "svg" | "g" | "image" | "title" | "desc" | "defs")
                    && !attrs.iter().any(|(n, _)| {
                        matches!(n.as_str(), "transform" | "clip-path" | "mask" | "filter")
                    });
                if open.is_empty() {
                    if hidden(&attrs) {
                        return None;
                    }
                    size(&mut attrs);
                    label = attr(&attrs, "aria-label").unwrap_or_default().to_string();
                    let space = |n: &str, at: &str| (n.to_string(), at.to_string());
                    attrs.insert(0, space("xmlns", "http://www.w3.org/2000/svg"));
                    attrs.insert(1, space("xmlns:xlink", "http://www.w3.org/1999/xlink"));
                }
                out.push_str(&format!("<{name}"));
                for (n, value) in &attrs {
                    out.push_str(&format!(" {n}=\"{}\"", escape(value.as_str())));
                }
                match empty {
                    true => out.push_str("/>"),
                    false => {
                        out.push('>');
                        open.push(name.to_string());
                    }
                }
            }
            Event::End(_) => {
                let name = open.pop()?;
                if name == "style" {
                    let css = std::mem::take(&mut css);
                    if inside(&css) {
                        out.push_str(&escape(css.as_str()));
                    }
                }
                out.push_str(&format!("</{name}>"));
            }
            Event::Eof => return None,
            event => {
                let text = match event {
                    Event::Text(text) => text.xml10_content().into_owned(),
                    Event::CData(data) => data.to_string(),
                    Event::GeneralRef(name) => decode(&format!("&{};", &*name)),
                    _ => continue,
                };
                match open.last().map(String::as_str) {
                    Some("style") => css.push_str(&text),
                    within => {
                        if within == Some("title") && open.len() == 2 {
                            title.push_str(&text);
                        }
                        out.push_str(&escape(text.as_str()));
                    }
                }
            }
        }
        if open.is_empty() && !out.is_empty() {
            break;
        }
    }
    let alt = collapse(if title.is_empty() { &label } else { &title });
    match (drawn, image) {
        (0, _) => None,
        (1, Some(at)) if plain => Some((Drawing::Picture(at), alt)),
        _ => Some((Drawing::Svg(out), alt)),
    }
}

/// What `tag`, an element named `name`, keeps of its attributes: no handler, none of another
/// vocabulary's, no value that refers out of the drawing, and one link, to a part of the drawing
/// or, from an `<image>`, to a picture of the book or one it holds itself.
fn attributes(
    tag: &BytesStart,
    name: &str,
    picture: &dyn Fn(&str) -> Option<String>,
) -> Vec<(String, String)> {
    let mut kept: Vec<(String, String)> = Vec::new();
    let mut link = None;
    for a in tag.attributes().flatten() {
        let (key, value) = (a.key.as_ref(), decode(&a.value));
        if matches!(key, "href" | "xlink:href") {
            let value = value.trim();
            let own =
                value.starts_with('#') || (name == "image" && value.starts_with("data:image/"));
            link = link.or_else(|| match own {
                true => Some(value.to_string()),
                false if name == "image" => Some(format!("epub:{}", picture(value)?)),
                false => None,
            });
        } else if (!key.contains(':') || matches!(key, "xml:space" | "xml:lang"))
            && key != "xmlns"
            && !key.starts_with("on")
            && inside(&value)
        {
            kept.push((key.to_string(), value));
        }
    }
    kept.extend(link.map(|to| ("xlink:href".to_string(), to)));
    kept
}

/// Whether the CSS of a `<style>` or an attribute's value refers to nothing outside the drawing:
/// no import, no address, and nothing an escape could hide one behind.
fn inside(css: &str) -> bool {
    let css = css.to_ascii_lowercase();
    !css.contains(['\\'])
        && !css.contains("//")
        && !css.contains("@import")
        && css.split("url(").skip(1).all(|to| {
            to.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'')
                .starts_with('#')
        })
}

fn attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    accent_drawio::model::attr(attrs, name)
}

/// Whether a drawing of these attributes is not shown, as one that only keeps parts for others.
fn hidden(attrs: &[(String, String)]) -> bool {
    let style: String = (attr(attrs, "style").unwrap_or_default().split_whitespace()).collect();
    let none = |name| attr(attrs, name).is_some_and(|v| v.trim_end_matches("px") == "0");
    attr(attrs, "display") == Some("none")
        || style.contains("display:none")
        || none("width")
        || none("height")
}

/// Give a drawing measured against its page (`width="100%"`), or not at all, the size its
/// `viewBox` has, a picture having no page to measure against.
fn size(attrs: &mut Vec<(String, String)>) {
    let view: Vec<String> = (attr(attrs, "viewBox").unwrap_or_default())
        .split([' ', ',', '\n', '\t'])
        .filter(|n| n.parse::<f64>().is_ok())
        .map(str::to_string)
        .collect();
    let [_, _, width, height] = view.as_slice() else {
        return;
    };
    let side = |n: &str| matches!(n, "width" | "height");
    attrs.retain(|(n, v)| !(side(n) && v.trim_end().ends_with('%')));
    if !attrs.iter().any(|(n, _)| side(n)) {
        attrs.push(("width".into(), width.clone()));
        attrs.push(("height".into(), height.clone()));
    }
}

/// `svg` with each picture of the book in it written out inside it, `read` giving its bytes: at
/// most [`MAX_ENTRY`] of them, and one past that or that cannot be read left out.
pub(super) fn embedded(svg: &str, read: &dyn Fn(&str) -> Result<Vec<u8>>) -> String {
    let mut parts = svg.split(EMBED);
    let mut out = parts.next().unwrap_or_default().to_string();
    let mut left = MAX_ENTRY;
    for part in parts {
        let (at, rest) = part.split_once('"').unwrap_or((part, ""));
        let at = decode(at);
        match read(&at) {
            Ok(bytes) if bytes.len() as u64 <= left => {
                left -= bytes.len() as u64;
                let kind = match at.rsplit('.').next().unwrap_or_default() {
                    "svg" => "svg+xml".to_string(),
                    "jpg" => "jpeg".to_string(),
                    kind => kind.to_ascii_lowercase(),
                };
                let data = accent_drawio::base64::encode(&bytes);
                out.push_str(&format!("xlink:href=\"data:image/{kind};base64,{data}\""));
            }
            Ok(_) => tracing::debug!("{at} is left out of a drawing already 64 MiB large"),
            Err(e) => tracing::debug!("cannot read {at} for a drawing: {e}"),
        }
        out.push_str(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drawing(xml: &str) -> Option<(Drawing, String)> {
        read(xml, &|a| a.ends_with(".png").then(|| format!("OEBPS/{a}")))
    }

    fn svg(xml: &str) -> String {
        match drawing(xml) {
            Some((Drawing::Svg(svg), _)) => svg,
            other => panic!("{other:?} for {xml}"),
        }
    }

    const HEAD: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" \
                        xmlns:xlink=\"http://www.w3.org/1999/xlink\"";

    #[test]
    fn a_drawing_keeps_what_it_draws_and_nothing_that_runs_or_reaches_out() {
        let kept = svg(
            r##"<svg:svg xmlns:svg="http://www.w3.org/2000/svg" width="100%"
viewBox="0 0 40 20" onload="run()"><svg:title>A &lt;b&gt; &eacute;</svg:title>
<svg:script>run()</svg:script><svg:foreignObject><p>html</p></svg:foreignObject>
<html:p>html</html:p><svg:defs><svg:path id="p" d="M0 0"/></svg:defs>
<svg:style>.a{fill:red}</svg:style><svg:style>@import "x.css";</svg:style>
<svg:rect class="a" fill="url(#g)" stroke="url(http://example.org/x)" style="fill:u\72l(x)"/>
<svg:use href="#p" xlink:href="#q"/><svg:use href="other.svg#p"/>
<svg:a xlink:href="https://example.org/"><svg:text>"epub:"</svg:text></svg:a>
<svg:image href="a.png" width="4"/><svg:image href="https://example.org/a.jpg"/>
<svg:set attributeName="href" to="https://example.org/"/></svg:svg>"##,
        );
        let one_line = kept.replace('\n', "");
        assert_eq!(
            one_line,
            format!(
                "{HEAD} viewBox=\"0 0 40 20\" width=\"40\" height=\"20\">\
                 <title>A &lt;b&gt; é</title><defs><path id=\"p\" d=\"M0 0\"/></defs>\
                 <style>.a{{fill:red}}</style><style></style>\
                 <rect class=\"a\" fill=\"url(#g)\"/><use xlink:href=\"#p\"/><use/>\
                 <a><text>&quot;epub:&quot;</text></a>\
                 <image width=\"4\" xlink:href=\"epub:OEBPS/a.png\"/></svg>"
            )
        );
        let whole = embedded(&one_line, &|at| Ok(at.as_bytes().to_vec()));
        assert!(
            whole.contains("xlink:href=\"data:image/png;base64,T0VCUFMvYS5wbmc=\"/>"),
            "{whole}"
        );
    }

    #[test]
    fn a_wrapped_picture_is_that_picture_and_an_empty_drawing_nothing() {
        let wrapped =
            r#"<svg viewBox="0 0 6 8" aria-label="The  cover"><g><image href="c.png"/></g></svg>"#;
        assert_eq!(
            drawing(wrapped),
            Some((Drawing::Picture("OEBPS/c.png".into()), "The cover".into()))
        );
        assert!(svg(r#"<svg><image href="c.png" transform="scale(2)"/></svg>"#).contains("epub:"));
        for nothing in [
            r#"<svg><title>Nothing</title></svg>"#,
            r#"<svg><symbol id="s"><path d="M0 0"/></symbol></svg>"#,
            r#"<svg style="display: none"><path d="M0 0"/></svg>"#,
            r#"<svg><image href="gone.jpg"/></svg>"#,
            r#"<svg><path d="M0 0"/>"#,
            r#"<svg/>"#,
        ] {
            assert_eq!(drawing(nothing), None, "{nothing}");
        }
    }
}
