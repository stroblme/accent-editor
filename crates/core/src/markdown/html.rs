//! A page ([`html_page`]) as HTML: for the preview pane, wikilinks and tags become `accent://`
//! anchors, math becomes MathML, every block carries the source line it starts on, and a
//! conflict block its sides in boxes; for an exported file, what only the app can follow goes.

use super::atoms::{Macros, atoms, roomed};
use super::links::{is_external, is_url, percent_decode, percent_encode};
use super::mtable;
use super::options;
use super::page::{Asked, Block, Footnote, Node, Side, footnotes, html_page, is_plate};
use super::uri::outside_href;
use crate::path::{parent_dir, resolve};
use accent_drawio::html::{Tag, attributes};
use pulldown_cmark::{Event, LinkType, Parser, Tag as Cm, TagEnd};
use pulldown_latex::{Event as LatexEvent, ParserError, Storage};
use std::error::Error;
use std::ops::Range;

/// An in-progress task's box: a checkbox has no such state without a script, so the preview's
/// stylesheet draws this one itself. The newline is pulldown-cmark's after a task's own box.
const IN_PROGRESS: &str = "<input disabled=\"\" type=\"checkbox\" class=\"in-progress\"/>\n";

fn esc_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

/// A picture's tag at the address `src`, with `attrs` and in the `size` a note asks for. The
/// stylesheets' `height: auto`, which has a picture held to the page's width shrink whole, wins
/// over a `height` attribute beside a width, so that height is given as the picture's shape.
fn img(src: &str, attrs: &str, size: Asked) -> String {
    let size = match size {
        (Some(w), Some(h)) => format!(" width=\"{w}\" style=\"aspect-ratio: {w} / {h}\""),
        (Some(w), None) => format!(" width=\"{w}\""),
        (None, Some(h)) => format!(" height=\"{h}\""),
        (None, None) => String::new(),
    };
    format!("<img src=\"{src}\"{attrs}{size}>")
}

/// The address an exported file fetches the picture at `dest` by, its vault path, being read away
/// from the note's folder `dir`; `None` for one on the web.
fn vault_src(dir: &str, dest: &str) -> Option<String> {
    if is_external(dest) {
        return None;
    }
    let mut rel = resolve(dir, &percent_decode(dest));
    // A note from outside a vault is known by its whole path, and so is a picture beside it, which
    // the app holds to the note's folder.
    if dir.starts_with('/') {
        rel.insert(0, '/');
    }
    Some(format!("accent://file/{}", percent_encode(&rel)))
}

fn open_href(target: &str, anchor: Option<&str>) -> String {
    let mut h = format!("accent://open/{}", percent_encode(target));
    if let Some(a) = anchor {
        h.push('#');
        // A `%` of its own as `%25`, since a web view encodes none and `click` decodes the
        // anchor: a quoted `50%` comes back as written.
        h.push_str(&esc_attr(&a.replace('%', "%25")));
    }
    h
}

/// A formula's LaTeX as parser events, or why it does not parse: the one test of whether a
/// formula renders, which [`mathml`] and [`math_errors`] both ask of the TeX [`atoms`] rewrites.
fn latex<'a>(src: &'a str, storage: &'a Storage) -> Result<Vec<LatexEvent<'a>>, ParserError> {
    pulldown_latex::Parser::new(src, storage).collect()
}

/// A `$…$` or `$$…$$` formula as MathML, read after `macros`, or `None` if the LaTeX does not
/// parse.
///
/// The renderer itself never reports a failure — it writes `<merror>` and carries on — so the
/// parser events are collected first, and that is what decides between MathML and the caller's
/// raw-source fallback. A browser draws MathML natively, so no stylesheet or script goes with it.
/// The result is well-formed XML, which the renderer's own output is not (see [`well_formed`]).
pub fn mathml(src: &str, display: bool, macros: &Macros) -> Option<String> {
    use pulldown_latex::RenderConfig;
    use pulldown_latex::config::DisplayMode;

    let storage = Storage::new();
    let tex = atoms(src, macros).ok()?;
    let events = latex(&tex, &storage).ok()?;
    let mut out = String::new();
    pulldown_latex::push_mathml(
        &mut out,
        events.into_iter().map(Ok::<_, ParserError>),
        RenderConfig {
            display_mode: if display {
                DisplayMode::Block
            } else {
                DisplayMode::Inline
            },
            ..Default::default()
        },
    )
    .ok()?;
    Some(roomed(mtable::tagged(mtable::styled(well_formed(&out)))?))
}

/// pulldown-latex 0.8's MathML repaired for an XML parser (ISSUES.md): a space before `minsize`,
/// `&#160;` for the HTML-only `&nbsp;`, which it escapes where `~` or `\ ` stands for it, and a
/// `<` or `&` symbol escaped. The thin space before a function's name that takes a script, which
/// is no base of it, goes out of the script's element, which a browser sets as a row otherwise.
fn well_formed(mathml: &str) -> String {
    const THIN: &str = "<mspace width=\"0.1667em\" />";
    let mut mathml = mathml
        .replace("\"minsize=", "\" minsize=")
        .replace("&amp;nbsp;", "&#160;")
        .replace("&nbsp;", "&#160;");
    for script in ["msub", "msup", "msubsup", "munder", "mover", "munderover"] {
        let (inside, before) = (
            format!("<{script}>{THIN}<mi"),
            format!("{THIN}<{script}><mi"),
        );
        mathml = mathml.replace(&inside, &before);
    }
    let mut out = String::with_capacity(mathml.len());
    for (i, c) in mathml.char_indices() {
        let rest = &mathml[i + c.len_utf8()..];
        // Every tag starts with a letter or a `/`: any other `<` is the symbol.
        let tag = rest.starts_with(|n: char| n.is_ascii_alphabetic() || n == '/');
        // The renderer writes no other entity, and text it escapes itself.
        let entity = ["amp;", "lt;", "gt;", "#"]
            .iter()
            .any(|e| rest.starts_with(e));
        match c {
            '<' if !tag => out.push_str("&lt;"),
            '&' if !entity => out.push_str("&amp;"),
            _ => out.push(c),
        }
    }
    out
}

/// Every formula in `text` the preview shows as source instead of MathML, read after `macros`:
/// where it is written, `$` delimiters included, and why its LaTeX does not parse.
///
/// Meant to run on every edit, so a note without a `$` is not parsed at all.
pub fn math_errors(text: &str, macros: &Macros) -> Vec<(Range<usize>, String)> {
    if !text.contains('$') {
        return Vec::new();
    }
    let formulas = formulas_in(text);
    // Read as the page reads them, after the definitions any of them makes.
    let page = macros.with(formulas.iter().map(|(_, src)| &**src));
    formulas
        .into_iter()
        .filter_map(|(r, src)| {
            let display = text[r.clone()].starts_with("$$");
            Some((r, math_error(&src, display, &page)?))
        })
        .collect()
}

/// Each formula of `text`, where it is written and its LaTeX.
pub(crate) fn formulas_in(text: &str) -> Vec<(Range<usize>, pulldown_cmark::CowStr<'_>)> {
    Parser::new_ext(text, options())
        .into_offset_iter()
        .filter_map(|(ev, r)| match ev {
            Event::InlineMath(src) | Event::DisplayMath(src) => Some((r, src)),
            _ => None,
        })
        .collect()
}

/// Why the formula `tex` does not render after `macros`, or `None` where it does.
pub(crate) fn math_error(tex: &str, display: bool, macros: &Macros) -> Option<String> {
    let err = match atoms(tex, macros) {
        Ok(read) => match latex(&read, &Storage::new()) {
            Err(err) => err,
            // Whether a tag has a line to stand at the edge of, its MathML alone tells.
            Ok(_) if read.contains(mtable::TAG) && mathml(tex, display, macros).is_none() => {
                return Some(mtable::UNTAGGED.to_string());
            }
            Ok(_) => return None,
        },
        Err(reason) => return Some(reason.to_string()),
    };
    // Its `Display` draws the offending text with carets under it; the source is the reason
    // alone, which is what fits on the end of an editor line.
    Some(
        err.source()
            .map_or_else(|| err.to_string(), ToString::to_string),
    )
}

/// Render preview HTML with `accent://` wikilinks and percent-encoded `accent://tag/<tag>`
/// links. Tag classes distinguish their styling.
///
/// Block `data-line` markers synchronise preview scrolling with the editor. Heading IDs use
/// [`slugs`](super::slugs); links naming heading text are rewritten to those IDs.
/// [`block_ids`](super::block_ids) appear as `^id` anchors on markers and are hidden from
/// rendered text.
///
/// Render conflict sides in labelled `conflict-current`, `-base` and `-incoming` boxes without
/// git markers, which markdown would otherwise misinterpret ([`html_page`]).
pub fn to_html(text: &str, macros: &Macros) -> String {
    write(&html_page(text, macros), Mode::Preview { note: None })
}

/// [`to_html`] of the note at `note`, a vault path, its markdown links out of the vault going to
/// `accent://open/` as they are written ([`outside_href`]): a web view resolves any other against
/// the note's folder, which folds these back into the vault.
pub fn to_html_of(text: &str, note: &str, macros: &Macros) -> String {
    let mode = Mode::Preview { note: Some(note) };
    write(&html_page(text, macros), mode)
}

/// The note at `note`, a vault path, as an exported file holds it, read outside the app: no line
/// markers, a link into the vault and a tag as anchors with no address, which keep their look but
/// go nowhere, a relative picture as an `accent://file/` address the app inlines, and no
/// `<script>`. A mermaid fence stays its code block. Its formulas are read after `macros`.
pub fn to_html_file(text: &str, note: &str, macros: &Macros) -> String {
    write(
        &html_page(text, macros),
        Mode::File {
            dir: parent_dir(note),
        },
    )
}

/// `html` without its `<script>` elements, found in any case. The writer escapes every `<` of
/// text and code, so each one is the note's own HTML; one left open runs to the end, as it does
/// in a browser.
fn without_scripts(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let (mut kept, mut from) = (0, 0);
    while let Some(i) = lower[from..].find("<script").map(|i| from + i) {
        from = i + "<script".len();
        if !lower[from..].starts_with(|c: char| c == '>' || c == '/' || c.is_ascii_whitespace()) {
            continue;
        }
        out.push_str(&html[kept..i]);
        kept = lower[from..]
            .find("</script")
            .and_then(|j| lower[from + j..].find('>').map(|k| from + j + k + 1))
            .unwrap_or(html.len());
        from = kept;
    }
    out.push_str(&html[kept..]);
    out
}

/// Who a page is written for.
#[derive(Clone, Copy)]
pub(crate) enum Mode<'a> {
    /// The preview pane, in the app, of the vault's `note`, or of a text that is none.
    Preview { note: Option<&'a str> },
    /// An exported file of a note in the vault directory `dir`, read outside the app.
    File { dir: &'a str },
}

/// `blocks` as HTML for `mode`: each node as the event or HTML it stands for, all written by
/// pulldown-cmark in one go, so table state runs on across blocks.
pub(crate) fn write(blocks: &[Block], mode: Mode) -> String {
    let mut events = Vec::new();
    // Whether an exported file keeps each open markdown link, or only its look.
    let mut kept = Vec::new();
    // The line of the element last started, a task's box being on its item's.
    let mut line = 0;
    for (block, notes) in blocks.iter().zip(footnotes(blocks)) {
        let mut notes = notes.into_iter();
        let plate = is_plate(block);
        for node in &block.nodes {
            if let Node::Line { at, .. } = node {
                line = block.lines.start + at;
            }
            match footnote(node, &mut notes) {
                Some(html) => events.push(Event::Html(html.into())),
                None if plate && matches!(node, Node::Event(Event::Start(Cm::Paragraph))) => {
                    events.push(Event::Html("<p class=\"plate\">".into()));
                }
                None => node_events(node, block.lines.start, line, mode, &mut kept, &mut events),
            }
        }
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, events.into_iter());
    match mode {
        Mode::Preview { .. } => html,
        Mode::File { dir } => fetched(&without_scripts(&html), dir),
    }
}

/// `html` with each picture of the note's own HTML at the address an exported file fetches it by,
/// as [`vault_src`] gives a Markdown one's, which is there already.
fn fetched(html: &str, dir: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let img = (rest.get(1..4)).is_some_and(|name| name.eq_ignore_ascii_case("img"));
        let tag = Tag::read(rest).filter(|(tag, _)| img && tag.name == "img");
        let picture = tag.and_then(|(tag, after)| {
            let attrs = attributes(tag.attrs);
            let src = attrs.iter().find(|(name, _)| name == "src")?;
            Some((vault_src(dir, &src.1)?, attrs, after))
        });
        let Some((src, attrs, after)) = picture else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        out.push_str(&format!("<img src=\"{src}\""));
        for (name, value) in attrs.iter().filter(|(name, _)| name != "src") {
            out.push_str(&format!(" {name}=\"{}\"", esc_attr(value)));
        }
        out.push('>');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// A footnote's reference, or the start of its definition, as a link to the other: the next of
/// its block's `notes`.
fn footnote(node: &Node, notes: &mut impl Iterator<Item = Footnote>) -> Option<String> {
    let link =
        |to: &str, label: &str, n: usize| format!("<a href=\"#{to}:{}\">{n}</a>", esc_attr(label));
    match node {
        Node::Event(Event::FootnoteReference(label)) => {
            let Footnote { number, paired } = notes.next()?;
            let id = match paired {
                true => format!(" id=\"fnref:{}\"", esc_attr(label)),
                false => String::new(),
            };
            let link = link("fn", label, number);
            Some(format!(
                "<sup class=\"footnote-reference\"{id}>{link}</sup>"
            ))
        }
        Node::Event(Event::Start(Cm::FootnoteDefinition(label))) => {
            let Footnote { number, paired } = notes.next()?;
            let number = match paired {
                true => link("fnref", label, number),
                false => number.to_string(),
            };
            Some(format!(
                "<div class=\"footnote-definition\" id=\"fn:{}\">\
                 <sup class=\"footnote-definition-label\">{number}</sup>",
                esc_attr(label)
            ))
        }
        _ => None,
    }
}

/// The events `node` of a block starting on line `top` is written as for `mode`, `line` being the
/// line of the element it is in.
fn node_events<'a>(
    node: &Node<'a>,
    top: u32,
    line: u32,
    mode: Mode,
    kept: &mut Vec<bool>,
    out: &mut Vec<Event<'a>>,
) {
    let html = |s: String| Event::Html(s.into());
    let preview = matches!(mode, Mode::Preview { .. });
    // A link the app follows: in an exported file an anchor with no address, which keeps the
    // link's look but goes nowhere, as on paper.
    let ours = |class: &str, href: String| match preview {
        true => html(format!("<a href=\"{href}\" class=\"{class}\">")),
        false => html(format!("<a class=\"{class}\">")),
    };
    // A task's box in the preview is a link to itself, which a tap flips (`Click::Task`).
    let task = |out: &mut Vec<Event<'a>>, ev: Event<'a>| {
        if preview {
            let href = format!("<a class=\"task\" href=\"accent://task/{line}\">");
            out.extend([html(href), ev, html("</a>".into())]);
        } else {
            out.push(ev);
        }
    };
    match node {
        Node::Event(ev @ Event::TaskListMarker(_)) => task(out, ev.clone()),
        Node::Event(ev) => match (ev, mode) {
            // A link into the vault goes nowhere from an exported file, so its look is left. Its
            // end is HTML too, as an image's alt text counts the link events it holds.
            (
                Event::Start(Cm::Link {
                    dest_url,
                    link_type,
                    ..
                }),
                Mode::File { .. },
            ) => {
                let keep =
                    dest_url.starts_with('#') || is_url(dest_url) || *link_type == LinkType::Email;
                kept.push(keep);
                out.push(match keep {
                    true => ev.clone(),
                    false => html("<a>".into()),
                });
            }
            (Event::End(TagEnd::Link), Mode::File { .. }) => out.push(match kept.pop() {
                Some(false) => html("</a>".into()),
                _ => ev.clone(),
            }),
            (
                Event::Start(Cm::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }),
                Mode::Preview { note: Some(note) },
            ) if let Some(outside) = outside_href(note, dest_url) => {
                // The slashes encoded too, or the view would resolve the `..` between them.
                let part = |s| percent_encode(s).replace('/', "%2F");
                let href = match outside.split_once('#') {
                    Some((path, at)) => format!("accent://open/{}#{}", part(path), part(at)),
                    None => format!("accent://open/{}", part(&outside)),
                };
                out.push(Event::Start(Cm::Link {
                    link_type: *link_type,
                    dest_url: href.into(),
                    title: title.clone(),
                    id: id.clone(),
                }));
            }
            (
                Event::Start(Cm::Image {
                    link_type,
                    dest_url,
                    title,
                    id,
                }),
                Mode::File { dir },
            ) => {
                let src = vault_src(dir, dest_url).map(Into::into);
                out.push(Event::Start(Cm::Image {
                    link_type: *link_type,
                    dest_url: src.unwrap_or_else(|| dest_url.clone()),
                    title: title.clone(),
                    id: id.clone(),
                }));
            }
            _ => out.push(ev.clone()),
        },
        // An exported file keeps a block's id alone.
        Node::Line { at, id } => {
            let id = id
                .as_deref()
                .map_or(String::new(), |id| format!(" id=\"{}\"", esc_attr(id)));
            if preview {
                out.push(html(format!(
                    "<span data-line=\"{}\"{id}></span>",
                    top + at
                )));
            } else if !id.is_empty() {
                out.push(html(format!("<span{id}></span>")));
            }
        }
        Node::WikiLink { target, anchor } => {
            out.push(ours("wikilink", open_href(target, anchor.as_deref())))
        }
        Node::Embed { target, anchor } => {
            out.push(ours("embed", open_href(target, anchor.as_deref())))
        }
        Node::LinkEnd => out.push(html("</a>".into())),
        Node::Tag { name, text } => {
            let href = format!("accent://tag/{}", percent_encode(name));
            out.extend([
                ours("tag", href),
                Event::Text(text.clone()),
                html("</a>".into()),
            ]);
        }
        Node::Image { target, size } => {
            let src = format!("accent://file/{}", percent_encode(target));
            out.push(html(img(&src, "", *size)));
        }
        Node::Sized {
            dest,
            alt,
            title,
            size,
        } => {
            let src = match mode {
                Mode::File { dir } => vault_src(dir, dest),
                Mode::Preview { .. } => None,
            };
            let mut attrs = format!(" alt=\"{}\"", esc_attr(alt));
            if !title.is_empty() {
                attrs.push_str(&format!(" title=\"{}\"", esc_attr(title)));
            }
            let src = esc_attr(src.as_deref().unwrap_or(dest));
            out.push(html(img(&src, &attrs, *size)));
        }
        // A picture of the page the anchor names, which the app draws, inside the link a click
        // follows to that page; an exported file has the picture alone.
        Node::Diagram {
            target,
            anchor,
            size,
        } => {
            let page = anchor
                .as_deref()
                .map_or_else(String::new, |a| format!("?page={}", percent_encode(a)));
            let src = format!("accent://file/{}{page}", percent_encode(target));
            let img = img(&src, "", *size);
            out.push(html(match preview {
                true => format!(
                    "<a href=\"{}\" class=\"embed\">{img}</a>",
                    open_href(target, anchor.as_deref())
                ),
                false => img,
            }));
        }
        Node::Math { mathml, .. } => out.push(html(mathml.clone())),
        // GitHub's class for a task, for which the preview draws the box in place of the bullet.
        Node::TaskItem => out.push(html("<li class=\"task-list-item\">".into())),
        Node::Counted { value, task } => {
            let class = if *task {
                " class=\"task-list-item\""
            } else {
                ""
            };
            out.push(html(format!("<li{class} value=\"{value}\">")))
        }
        Node::TaskDoing => task(out, html(IN_PROGRESS.into())),
        Node::Callout { kind } => out.push(html(format!(
            "<blockquote class=\"callout\" data-callout=\"{kind}\">\n"
        ))),
        Node::CalloutTitle(title) => out.push(html(format!(
            "<p class=\"callout-title\">{}</p>\n",
            esc_attr(title)
        ))),
        Node::Underline => out.push(html("<u>".into())),
        Node::UnderlineEnd => out.push(html("</u>".into())),
        Node::Center => out.push(html("<div style=\"text-align: center\">\n".into())),
        Node::CenterEnd => out.push(html("</div>\n".into())),
        // Org's own: a heading's TODO keyword, which the stylesheet dims once done, and the place
        // of a `<<target>>`, which shows nothing.
        Node::Keyword { text, done } => {
            let class = if *done { "done" } else { "todo" };
            out.push(html(format!(
                "<span class=\"{class}\">{}</span>",
                esc_attr(text)
            )))
        }
        Node::Anchor(name) => out.push(html(format!("<span id=\"{}\"></span>", esc_attr(name)))),
        // A saved search is its query as code under a caption, the results being the vault's
        // (user decision 2026-11-03); the preview's page links them, which the app opens in its
        // own search (`Click::Search`). The block's end closes the code.
        Node::SavedSearch { query, .. } => {
            let link = match preview {
                true => format!(
                    " · <a href=\"accent://search/{}\">Show Results</a>",
                    percent_encode(query)
                ),
                false => String::new(),
            };
            out.push(html(format!(
                "<p class=\"saved-search\">Saved search{link}</p>\n\
                 <pre><code class=\"language-search\">{}",
                esc_attr(query)
            )));
        }
        Node::Conflict => out.push(html("<div class=\"conflict\">\n".into())),
        Node::Side { side, label, at } => {
            let side = match side {
                Side::Current => "current",
                Side::Base => "base",
                Side::Incoming => "incoming",
            };
            let marker = match preview {
                true => format!("<span data-line=\"{}\"></span>", top + at),
                false => String::new(),
            };
            out.push(html(format!(
                "<div class=\"conflict-{side}\"><div class=\"conflict-label\">\
                 {marker}{}</div>\n",
                esc_attr(label)
            )));
        }
        Node::SideEnd | Node::ConflictEnd => out.push(html("</div>\n".into())),
        // Only a notebook's paper holds one; its HTML page is `Notebook::to_html_file`.
        Node::Output(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markdown::slugs;
    use std::borrow::Cow;

    /// A saved search is its query as code under a caption; the preview's page links its results,
    /// an exported one cannot.
    #[test]
    fn a_saved_search_is_its_query_under_a_caption() {
        let text = "```search\n#paper -#read <b>\n```\n";
        let h = to_html(text, &Macros::default());
        assert!(
            h.contains(
                "<p class=\"saved-search\">Saved search · <a href=\"accent://search/\
                 %23paper%20-%23read%20%3Cb%3E\">Show Results</a></p>"
            ),
            "{h}"
        );
        assert!(
            h.contains(
                "<code class=\"language-search\">#paper -#read &lt;b><span data-line=\"1\">"
            ),
            "{h}"
        );
        assert!(h.trim_end().ends_with("</code></pre>"), "{h}");
        let file = to_html_file(text, "a.md", &Macros::default());
        assert!(
            file.starts_with("<p class=\"saved-search\">Saved search</p>\n<pre><code class=\"language-search\">#paper -#read &lt;b></code></pre>"),
            "{file}"
        );
    }

    #[test]
    fn html_rewrites_wikilinks() {
        let h = bare("[[Note#Head|alias]]");
        assert_eq!(
            h.trim(),
            "<p><a href=\"accent://open/Note#Head\" class=\"wikilink\">alias</a></p>"
        );

        let h = bare("[[Other Note]]");
        assert!(
            h.contains("<a href=\"accent://open/Other%20Note\" class=\"wikilink\">Other Note</a>"),
            "{h}"
        );

        let h = bare("| a |\n|---|\n| [[Note#Head\\|alias]] |");
        assert!(
            h.contains("<a href=\"accent://open/Note#Head\" class=\"wikilink\">alias</a>"),
            "{h}"
        );

        let h = bare("![[img.png]]");
        assert!(h.contains("<img src=\"accent://file/img.png\">"), "{h}");
        assert!(!h.contains("alt="), "embed alt text is dropped: {h}");

        // non-image embeds fall back to a link
        let h = bare("![[paper.pdf#page=3&selection=4,0,4,11]]");
        assert!(
            h.contains(
                "<a href=\"accent://open/paper.pdf#page=3&amp;selection=4,0,4,11\" class=\"embed\">"
            ),
            "{h}"
        );

        // ordinary markdown is untouched
        let h = bare("# Hi\n\n[x](y.md)\n");
        assert!(h.contains("<h1 id=\"hi\">Hi</h1>"), "{h}");
        assert!(h.contains("<a href=\"y.md\">x</a>"), "{h}");
    }

    /// A `#tag` is a link the app follows to the tag, by the rule the index reads tags with: not
    /// in code, a link's text or the front matter, not mid-word and not a bare number.
    #[test]
    fn html_links_a_tag_to_its_notes() {
        let h = bare("Read #inbox, then #area/work-1 and #café.\n");
        for (href, text) in [
            ("inbox", "inbox"),
            ("area/work-1", "area/work-1"),
            ("caf%C3%A9", "café"),
        ] {
            assert!(
                h.contains(&format!(
                    "<a href=\"accent://tag/{href}\" class=\"tag\">#{text}</a>"
                )),
                "{h}"
            );
        }
        assert!(h.starts_with("<p>Read <a "), "{h}");
        assert!(h.contains("</a>, then <a "), "{h}");

        // A heading keeps the anchor its whole text makes, and a block keeps its tag before its id.
        let h = bare("# Plan #draft\n\nNotes on #x ^para\n");
        assert!(
            h.contains("<h1 id=\"plan-draft\">Plan <a href=\"accent://tag/draft\""),
            "{h}"
        );
        assert!(
            h.contains("<p>Notes on <a href=\"accent://tag/x\" class=\"tag\">#x</a></p>"),
            "{h}"
        );

        let src = "---\ntags: [meta]\n---\n`#code` [#text](x.md) [[N|#alias]] a#b #123 \\#esc\n\n\
                   ```\n#fenced\n```\n";
        assert!(!bare(src).contains("accent://tag/"), "{}", bare(src));
    }

    /// A diagram shows as a picture of its page, inside the link that opens it there.
    #[test]
    fn html_shows_an_embedded_diagram_as_a_picture_of_its_page() {
        let h = bare("![[Figures/flow.drawio#Page 2]]");
        assert!(
            h.contains(
                "<a href=\"accent://open/Figures/flow.drawio#Page 2\" class=\"embed\">\
                 <img src=\"accent://file/Figures/flow.drawio?page=Page%202\"></a>"
            ),
            "{h}"
        );
        let h = bare("![[flow.drawio]]");
        assert!(
            h.contains("<img src=\"accent://file/flow.drawio\"></a>"),
            "{h}"
        );
    }

    /// A number after a picture's bar is its width, two its width and height, and any other text
    /// what it was: an embed's is dropped, a picture's its alternative text.
    #[test]
    fn html_gives_a_picture_the_size_after_its_bar() {
        for (src, want) in [
            (
                "![[a.png|300]]",
                "<img src=\"accent://file/a.png\" width=\"300\">",
            ),
            (
                "![[a.png|300x200]]",
                "<img src=\"accent://file/a.png\" width=\"300\" style=\"aspect-ratio: 300 / 200\">",
            ),
            ("![[a.png|a cat]]", "<img src=\"accent://file/a.png\">"),
            ("![[a.png|300px]]", "<img src=\"accent://file/a.png\">"),
            ("![[a.png|0]]", "<img src=\"accent://file/a.png\">"),
            ("![[a.png|+3x4]]", "<img src=\"accent://file/a.png\">"),
            (
                "![[d.drawio#P 2|300]]",
                "<img src=\"accent://file/d.drawio?page=P%202\" width=\"300\">",
            ),
            (
                "![a \"b\"|300](p/a.png \"t\")",
                "<img src=\"p/a.png\" alt=\"a &quot;b&quot;\" title=\"t\" width=\"300\">",
            ),
            (
                "| a |\n|---|\n| ![a\\|30](b.png) |",
                "<td><img src=\"b.png\" alt=\"a\" width=\"30\"></td>",
            ),
            (
                "| a |\n|---|\n| ![[a.png\\|30]] |",
                "<td><img src=\"accent://file/a.png\" width=\"30\"></td>",
            ),
            ("![a|b](a.png)", "<img src=\"a.png\" alt=\"a|b\" />"),
            ("![300](a.png)", "<img src=\"a.png\" alt=\"300\" />"),
            (
                "![a *b*|300](a.png)",
                "<img src=\"a.png\" alt=\"a b|300\" />",
            ),
        ] {
            let h = bare(src);
            assert!(h.contains(want), "{src}: {h}");
        }
        // An exported file fetches it by its vault path, and one on the web from there.
        let file = to_html_file(
            "![a|300](p.png) ![b|30](https://x.org/b.png)",
            "d/n.md",
            &Macros::default(),
        );
        assert!(
            file.contains(
                "<p class=\"plate\"><img src=\"accent://file/d/p.png\" alt=\"a\" width=\"300\"> \
                 <img src=\"https://x.org/b.png\" alt=\"b\" width=\"30\"></p>"
            ),
            "{file}"
        );
    }

    /// The note's own HTML shows a picture of the vault in an exported file as a Markdown one's
    /// does, however its tag is written, and one on the web from there.
    #[test]
    fn an_exported_html_picture_is_fetched_by_its_vault_path() {
        for (src, want) in [
            (
                "<p>\n<IMG alt='a \"b\"'\nsrc = 'my p.png' height=24 />\n</p>",
                "<p>\n<img src=\"accent://file/d/my%20p.png\" alt=\"a &quot;b&quot;\" height=\"24\">",
            ),
            (
                "A <img src=../q.png> b",
                "A <img src=\"accent://file/q.png\"> b",
            ),
            (
                "<img src=\"https://x.org/b.png\"> <img alt=\"none\">",
                "<img src=\"https://x.org/b.png\"> <img alt=\"none\">",
            ),
            ("`<img src=\"p.png\">`", "&lt;img src=\"p.png\"&gt;"),
        ] {
            let h = to_html_file(src, "d/n.md", &Macros::default());
            assert!(h.contains(want), "{src}: {h}");
        }
    }

    #[test]
    fn html_renders_math_as_mathml() {
        let h = bare("$x^2$");
        assert!(h.contains("<math display=\"inline\">"), "{h}");
        assert!(h.contains("<msup>"), "{h}");

        let h = bare("$$\\frac{a}{b}$$");
        assert!(h.contains("<math display=\"block\">"), "{h}");
        assert!(h.contains("<mfrac>"), "{h}");

        // A formula the parser rejects keeps its source on screen rather than rendering as
        // nothing, so a typo is visible and fixable.
        let h = bare("$\\nosuchcommand$");
        assert!(h.contains("class=\"math math-inline\""), "{h}");
        assert!(h.contains("\\nosuchcommand"), "{h}");
    }

    /// An operator one formula declares is known to every formula of the note, one above it
    /// too, and the editor reports none of them; another note knows nothing of it.
    #[test]
    fn a_declared_operator_holds_for_the_note() {
        let src =
            "$\\argmax_x f$\n\n$$\\DeclareMathOperator*{\\argmax}{arg\\,max}$$\n\n$\\argmax_y g$\n";
        let h = bare(src);
        assert_eq!(h.matches("<math").count(), 3, "{h}");
        assert!(!h.contains("argmax"), "{h}");
        assert!(math_errors(src, &Macros::default()).is_empty());
        assert!(bare("$\\argmax_x f$").contains("class=\"math math-inline\""));
    }

    /// The MathML of each formula on `page`, and none of them shown as its source.
    fn formulas_of(page: &str) -> Vec<String> {
        let h = bare(page);
        assert!(!h.contains("class=\"math"), "{page}: {h}");
        let mut out = Vec::new();
        let mut rest = &h[..];
        while let Some(i) = rest.find("<math") {
            let end = rest[i..].find("</math>").unwrap() + i + "</math>".len();
            out.push(rest[i..end].to_string());
            rest = &rest[end..];
        }
        out
    }

    /// A macro any formula defines holds for every formula of the note, one above it too, in
    /// each spelling LaTeX takes, and the editor reports none of them.
    #[test]
    fn a_defined_macro_holds_for_the_note() {
        let r = mathml(r"\mathbb{R}^n", false, &Macros::default()).unwrap();
        for def in [
            r"\newcommand{\R}{\mathbb{R}}",
            r"\newcommand\R{\mathbb{R}}",
            r"\newcommand*{\R}{\mathbb{R}}",
            r"\newcommand{\R}[0]{\mathbb{R}}",
            r"\renewcommand{\R}{\mathbb{R}}",
            r"\providecommand{\R}{\mathbb{R}}",
            r"\def\R{\mathbb{R}}",
        ] {
            let src = format!("$\\R^n$\n\n$${def}$$\n\n$\\R^n$\n");
            let math = formulas_of(&src);
            assert_eq!(math.len(), 3, "{def}: {math:?}");
            assert_eq!([&math[0], &math[2]], [&r, &r], "{def}");
            // A formula of definitions alone is an empty one, as MathJax shows it.
            assert!(!math[1].contains("<mi"), "{def}: {}", math[1]);
            assert!(
                math_errors(&src, &Macros::default()).is_empty(),
                "{def}: {:?}",
                math_errors(&src, &Macros::default())
            );
        }
    }

    /// A macro takes its arguments, the first one optional where it has a default, as `\def`
    /// takes its parameters, delimited ones too, and `\let` names again what a command is at
    /// the time, which a later definition of that command leaves as it was. An argument
    /// loses its braces, as TeX takes them off, and a command's name does not run on into a
    /// letter beside it.
    #[test]
    fn a_macro_takes_its_arguments() {
        for (page, plain) in [
            (r"$\newcommand{\pair}[2]{(#1, #2)}\pair{a}{b}$", "(a, b)"),
            (
                r"$\newcommand{\pair}[2][x]{(#1, #2)}\pair{b} \pair[a]{b} \pair[{[c]}]{d}$",
                "(x, b) (a, b) ([c], d)",
            ),
            (r"$\def\abs#1{\left|#1\right|}\abs{x}$", r"\left|x\right|"),
            (r"$\def\p(#1,#2){#1+#2}\p({a,b},c)$", "a,b+c"),
            (r"$\let\eps\varepsilon \eps$", r"\varepsilon"),
            (r"$\def\a{x}\let\b\a \def\a{y}\b$", "x"),
            (r"$\def\x{y}\alpha\x$", r"\alpha y"),
            (
                r"$\newcommand{\abs}[1]{\left|#1\right|}\newcommand{\nn}[1]{\abs{\abs{#1}}}\nn{x}$",
                r"\left|\left|x\right|\right|",
            ),
            (
                r"$\newcommand{\twice}[1]{\def\inner##1{#1##1}}\twice{a}\inner{b}$",
                "ab",
            ),
            (r"$\newcommand{\f}[1]{\alpha#1}\f{x}$", r"\alpha x"),
            (r"$\newcommand{\g}[1]{#1x}\g{\beta}$", r"\beta x"),
            (r"$\newcommand{\h}[1]{\gamma}\h{1}y$", r"\gamma y"),
        ] {
            assert_eq!(
                formulas_of(page),
                [mathml(plain, false, &Macros::default()).unwrap()],
                "{page}"
            );
            assert!(math_errors(page, &Macros::default()).is_empty(), "{page}");
        }
    }

    /// `\let` names what a command is at the time: a swap of two names through a third holds.
    #[test]
    fn let_keeps_what_a_command_was() {
        let swap = r"\let\t\phi \let\phi\varphi \let\varphi\t \phi\varphi";
        assert_eq!(
            mathml(swap, false, &Macros::default()),
            mathml(r"\varphi\phi", false, &Macros::default())
        );
    }

    /// `\let` on a page names what a command is where the page defines it, as in one formula:
    /// the swap through a third name holds, and so does a command redefined through its old self.
    #[test]
    fn let_holds_on_a_page() {
        for (page, plain) in [
            (
                r"$\let\t\phi \let\phi\varphi \let\varphi\t \phi\varphi$",
                r"\varphi\phi",
            ),
            (
                r"$\let\old\vec \renewcommand{\vec}[1]{\old{\mathbf{#1}}}\vec{v}$",
                r"\vec{\mathbf{v}}",
            ),
        ] {
            let plain = mathml(plain, false, &Macros::default()).unwrap();
            assert_eq!(formulas_of(page), [plain], "{page}");
        }
    }

    /// A vault's preamble holds for every formula, its comments and anything but a definition
    /// passed over and a definition there that does not hold dropped alone; a page's own
    /// definition of a name wins, and a formula that uses none of it is read as it is.
    #[test]
    fn a_preamble_holds_for_every_formula() {
        let preamble = Macros::preamble(
            "\\usepackage{amsmath}\n% \\newcommand{\\N}{X}\n\\newcommand{\\R}{\\mathbb{R}}% reals\n\
             \\newcommand{\\bad}[x]{B}\\DeclareMathOperator{\\rank}{rank}\n\
             \\def\\pct{5\\%}\n\\let\\old\\vec \\renewcommand{\\vec}[1]{\\old{\\mathbf{#1}}}\n",
        );
        let plain = |tex| mathml(tex, false, &Macros::default()).unwrap();
        let h = to_html("$\\R^n$ $\\rank A$ $\\pct$ $\\vec{v}$\n", &preamble);
        for tex in [
            r"\mathbb{R}^n",
            r"\operatorname{rank} A",
            r"5\%",
            r"\vec{\mathbf{v}}",
        ] {
            assert!(h.contains(&plain(tex)), "{tex}: {h}");
        }
        assert!(math_errors("$\\R$ $\\rank$ $\\pct$", &preamble).is_empty());
        for unknown in ["$\\N$", "$\\bad$"] {
            assert_eq!(math_errors(unknown, &preamble).len(), 1, "{unknown}");
        }
        let h = to_html("$\\R$ and $\\newcommand{\\R}{Q}$\n", &preamble);
        assert!(h.contains(&plain("Q")) && !h.contains("mathbb"), "{h}");
        assert!(matches!(atoms("x^2", &preamble), Ok(Cow::Borrowed(_))));
    }

    /// A macro's arguments are put in before the formula is read, so a class command on one is
    /// spaced as it is anywhere, an argument is no group, and a macro standing alone as the
    /// argument of what precedes it takes its own arguments and is that whole argument.
    #[test]
    fn a_macro_is_expanded_before_its_formula_is_read() {
        let defs = r"$\newcommand{\op}[1]{\mathbin{#1}}\newcommand{\p}[1]{(#1)}\def\abs#1{|#1|}$";
        for (tex, plain) in [
            (r"a\op{\times}b", r"a\mathbin{\times}b"),
            (r"\p{+}", "(+)"),
            (r"x^\abs{y}", r"x^{|y|}"),
            (r"\frac\abs{a}2", r"\frac{|a|}2"),
            (r"\mathop{A}_\abs{y} x", r"\mathop{A}_{|y|} x"),
        ] {
            let page = format!("{defs} ${tex}$\n");
            let math = formulas_of(&page);
            assert_eq!(
                math[1],
                mathml(plain, false, &Macros::default()).unwrap(),
                "{tex}"
            );
            assert!(math_errors(&page, &Macros::default()).is_empty(), "{tex}");
        }
    }

    /// mathtools' `\DeclarePairedDelimiter` defines a pair at its own size, grown to what it holds
    /// where starred and as large as it is told in brackets, in a formula or a preamble.
    #[test]
    fn a_paired_delimiter_is_a_macro() {
        let defs = r"\DeclarePairedDelimiter\abs{|}{\rvert}\DeclarePairedDelimiter{\set}{\{}{\}}
            \DeclarePairedDelimiter\at{.}{\rvert}";
        let plain = |tex| mathml(tex, false, &Macros::default()).unwrap();
        for (tex, as_written) in [
            (r"\abs{x}^2", r"\lvert x\rvert^2"),
            (r"\abs*{\frac12}", r"\left|\frac12\right|"),
            (r"\abs[\Big]{x}y", r"\Bigl|x\Bigr|y"),
            (r"y_\abs{\abs{x}}", r"y_{\lvert\lvert x\rvert\rvert}"),
            (r"\set{x}", r"\{x\}"),
            (r"\set*{x}", r"\left\{x\right\}"),
            (r"\at{x}_0", r"x\rvert_0"),
            (r"\at*{x}_0", r"\left.x\right|_0"),
            (r"\at[\bigg]{x}_0", r"x\biggr|_0"),
        ] {
            let page = format!("${defs}$ ${tex}$\n");
            assert_eq!(formulas_of(&page)[1], plain(as_written), "{tex}");
            assert_eq!(math_errors(&page, &Macros::default()), [], "{tex}");
            let page = to_html(&format!("${tex}$\n"), &Macros::preamble(defs));
            assert!(page.contains(&plain(as_written)), "{tex}: {page}");
        }
        let preamble = Macros::preamble(defs);
        for tex in [r"\abs[\huge]{x}", r"\abs[0,1]", r"\abs*[\big]{x}", r"\abs"] {
            assert_eq!(mathml(tex, false, &preamble), None, "{tex}");
        }
    }

    /// A formula may use a macro any number of times.
    #[test]
    fn a_macro_may_be_used_often() {
        let page = format!(
            "$\\newcommand{{\\R}}{{\\mathbb{{R}}}}{}\\R$\n",
            r"\R + ".repeat(300)
        );
        assert!(
            math_errors(&page, &Macros::default()).is_empty(),
            "{:?}",
            math_errors(&page, &Macros::default())
        );
        assert_eq!(formulas_of(&page).len(), 1);
    }

    /// The same macro defined in two formulas, or a command pulldown-latex has built in defined
    /// again, is no error: a formula reads its own definition, any other the page's last.
    #[test]
    fn a_macro_may_be_defined_again() {
        let src = "$\\newcommand{\\R}{A}\\R$ $\\newcommand{\\R}{B}\\R$ $\\R$\n\n\
                   $\\renewcommand{\\vec}[1]{\\mathbf{#1}}\\vec{v}$\n";
        assert!(
            math_errors(src, &Macros::default()).is_empty(),
            "{:?}",
            math_errors(src, &Macros::default())
        );
        let math = formulas_of(src);
        let ab: Vec<bool> = math[..3].iter().map(|m| m.contains("A")).collect();
        assert_eq!(ab, [true, false, false], "{math:?}");
        assert_eq!(
            math[3],
            mathml(r"\mathbf{v}", false, &Macros::default()).unwrap()
        );
    }

    /// A macro that uses itself stops, however it grows, and so does one used without the
    /// arguments it takes, which the editor reports; a definition that does not hold breaks its
    /// own formula alone.
    #[test]
    fn a_broken_definition_breaks_only_its_formula() {
        for (page, reason) in [
            (r"$\newcommand{\x}{\x}\x$", "limit exceeded"),
            (r"$\newcommand{\d}{\d\d}\d$", "limit exceeded"),
            (r"$\newcommand{\d}[1]{\d{#1#1}}\d{x}$", "limit exceeded"),
            (r"$\newcommand{\x}{\mathbin{\x}}\x$", "limit exceeded"),
            (
                r"$\newcommand{\pair}[2]{(#1,#2)}\pair{a}$",
                "expected an argument",
            ),
            (r"$\def\p(#1){#1}\p x$", "expected an argument"),
            (r"$\def\S#2{S}\S$", "parameter #2 but expected #1"),
            (r"$\newcommand{\x}[1]{#2}\x$", "parameter #2 but expected"),
        ] {
            let errors = math_errors(page, &Macros::default());
            assert_eq!(errors.len(), 1, "{page}: {errors:?}");
            assert!(errors[0].1.contains(reason), "{page}: {errors:?}");
        }
        let src =
            "$\\newcommand{\\R}[x]{\\mathbb{R}}\\R$ and $\\newcommand{\\N}{\\mathbb{N}}\\N$\n";
        let errors = math_errors(src, &Macros::default());
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert_eq!(errors[0], (0..34, "expected a number".to_string()));
        let h = bare(src);
        assert!(
            h.contains(&mathml(r"\mathbb{N}", false, &Macros::default()).unwrap()),
            "{h}"
        );
    }

    /// A macro without arguments, or one `\let` names, is the whole argument where it stands as
    /// one, as TeX takes it, which pulldown-latex alone fails to expand.
    #[test]
    fn a_macro_is_a_whole_argument() {
        let defs =
            r"$\newcommand{\T}{\mathsf{T}}\newcommand{\Rn}{\mathbb{R}^n}\let\eps\varepsilon$";
        for (tex, plain) in [
            (r"A^\T", r"A^{\mathsf{T}}"),
            (r"x_\Rn", r"x_{\mathbb{R}^n}"),
            (r"\frac\Rn 2", r"\frac{\mathbb{R}^n} 2"),
            (r"\hat\eps", r"\hat{\varepsilon}"),
            (r"\sqrt\T", r"\sqrt{\mathsf{T}}"),
            (r"\eps_1 \T", r"\varepsilon_1 \mathsf{T}"),
            (r"A", r"A"),
        ] {
            let page = format!("{defs} ${tex}$\n");
            assert_eq!(
                formulas_of(&page)[1],
                mathml(plain, false, &Macros::default()).unwrap(),
                "{tex}"
            );
        }
    }

    /// A formula opening on a script sets it as on a page that defines nothing.
    #[test]
    fn a_definition_leaves_a_leading_script_alone() {
        let math = formulas_of("$\\newcommand{\\R}{\\mathbb{R}}$ $^{14}C$ $\\def\\x{y}_a b$\n");
        assert_eq!(
            math[1],
            mathml("^{14}C", false, &Macros::default()).unwrap()
        );
        assert_eq!(math[2], mathml("_a b", false, &Macros::default()).unwrap());
    }

    /// A macro whose body uses an operator the page declares in a later formula finds it.
    #[test]
    fn a_macro_finds_an_operator_declared_after_it() {
        let src = "$\\newcommand{\\am}[1]{\\argmax_{#1}}\\am{x} f$\n\n\
                   $$\\DeclareMathOperator*{\\argmax}{arg\\,max}$$\n";
        assert!(
            math_errors(src, &Macros::default()).is_empty(),
            "{:?}",
            math_errors(src, &Macros::default())
        );
        let math = formulas_of(src);
        assert!(
            math[0].contains("<msub>") && !math[0].contains("argmax"),
            "{math:?}"
        );
    }

    /// braket's simple forms, which MathJax loads by itself, and `\bm` are known without a
    /// definition, `\set`'s first bar a `\mid` as MathJax's braket sets it; commands their names
    /// begin are not theirs, and a page may define them again.
    #[test]
    fn braket_and_bm_are_known() {
        for (tex, plain) in [
            (r"\bra{\psi}", r"{\langle{\psi}|}"),
            (r"\ket{0}", r"{|{0}\rangle}"),
            (r"\braket{a|b}", r"{\langle{a|b}\rangle}"),
            (r"\set{x}", r"{\{\,{x}\,\}}"),
            (r"\set{x | x>0}", r"{\{\,{x }\mid{ x>0}\,\}}"),
            (r"\set{x | |x|<1}", r"{\{\,{x }\mid{ |x|<1}\,\}}"),
            (
                r"\set{\left|x\right| < 1}",
                r"{\{\,{\left|x\right| < 1}\,\}}",
            ),
            (r"\set{\big| x | y}", r"{\{\,{\big| x }\mid{ y}\,\}}"),
            (r"\bm{x}", r"\boldsymbol{x}"),
        ] {
            assert_eq!(
                mathml(tex, false, &Macros::default()),
                mathml(plain, false, &Macros::default()),
                "{tex}"
            );
        }
        let m = mathml(r"a \bmod b \setminus c", false, &Macros::default()).unwrap();
        assert!(m.contains("mod") && m.contains('∖'), "{m}");
        for def in [r"\newcommand{\ket}[1]{K#1}", r"\renewcommand{\ket}[1]{K#1}"] {
            let src = format!("${def}\\ket{{0}}$ $\\ket{{0}}$\n");
            let k = mathml("K0", false, &Macros::default()).unwrap();
            assert_eq!(formulas_of(&src), [k.clone(), k], "{def}");
        }
    }

    /// A command that sets the room its argument takes is the elements that do, round the whole of
    /// it and no more, one in another too; a lone operator in it takes no space of its own.
    #[test]
    fn a_command_sets_the_room_of_its_argument() {
        let math = |tex| mathml(tex, false, &Macros::default()).unwrap();
        let m = math(r"\sqrt{\smash[b]{y}\mathllap{\phantom{x^{2}}}}");
        for part in [
            r#"<mrow><mpadded depth="0"><mi>y</mi></mpadded></mrow>"#,
            r#"<mpadded width="0"><mrow style="transform: translateX(-100%)"><mrow><mphantom>"#,
            "</msup></mphantom></mrow></mrow></mpadded></mrow></mrow></msqrt>",
        ] {
            assert!(m.contains(part), "{part} in {m}");
        }
        let m = math(r"\boxed{\sum}^2");
        assert!(m.contains("border: 0.06em solid; padding: 0.3em"), "{m}");
        assert!(m.contains(r#"displaystyle="true""#), "{m}");
        assert_eq!(math(r"\phantom{=}"), math(r"\phantom{\mathord{=}}"));
        assert_eq!(math(r"\mathscr{L}"), math(r"\mathcal{L}"));
        assert_eq!(
            math(r"\newcommand{\smash}[1]{#1} \smash{y}"),
            math(r"{} y").replace("<mrow></mrow>", "")
        );
        // A mark outside any group stays a space, and neither of the last two is a formula.
        assert!(math(r"\Space{0em}{-8191em}{1em}").contains("-8191em"));
        for tex in [r"\smash[x]{y}", r"\prescript{}{}{\prescript{}{}{x}}"] {
            assert!(mathml(tex, false, &Macros::default()).is_none(), "{tex}");
        }
    }

    /// The renderer's MathML is only good enough for an HTML parser; an XML parser has to read it.
    #[test]
    fn mathml_is_well_formed_xml() {
        let m = mathml(r"\big( x \big)", false, &Macros::default()).unwrap();
        assert!(m.contains("stretchy=\"true\" minsize=\"1.2em\""), "{m}");
        let m = mathml(r"\text{ a }", false, &Macros::default()).unwrap();
        assert!(m.contains("<mtext>&#160;a&#160;</mtext>"), "{m}");
        for space in ["a~b", r"a\ b"] {
            let m = mathml(space, false, &Macros::default()).unwrap();
            assert!(m.contains("<mtext>&#160;</mtext>"), "{m}");
        }
        for (tex, script) in [
            (r"2\sin^2 x", "<msup><mi>sin"),
            (r"a\max_x f", "<munder><mi>max"),
        ] {
            let m = mathml(tex, true, &Macros::default()).unwrap();
            let thin = "<mspace width=\"0.1667em\" />";
            assert!(m.contains(&format!("{thin}{script}")), "{m}");
        }
        let m = mathml(r"a < b \not< c \& d", false, &Macros::default()).unwrap();
        assert!(m.contains("<mo>&lt;</mo>"), "{m}");
        assert!(m.contains("<mo>&lt;\u{338}</mo>"), "{m}");
        assert!(m.contains("<mi>&amp;</mi>"), "{m}");
        // What the renderer escaped itself stays as it is.
        let m = mathml(r"\text{<&>}", false, &Macros::default()).unwrap();
        assert!(m.contains("<mtext>&lt;&amp;&gt;</mtext>"), "{m}");
    }

    /// Exactly the formulas the preview shows as source are reported, where they are written,
    /// dollars included; a `$` in code is not a formula.
    #[test]
    fn math_errors_are_the_formulas_the_preview_cannot_render() {
        let src = "ok $x^2$ and $\\left( x$\n\n$$\\frac{a}{b}$$\n\n$$\n\\nosuchcommand\n$$\n\n\
                   `$\\left( x$`\n\n```\n$\\left( x$\n```\n";
        let errors = math_errors(src, &Macros::default());
        let written: Vec<&str> = errors.iter().map(|(r, _)| &src[r.clone()]).collect();
        assert_eq!(
            written,
            ["$\\left( x$", "$$\n\\nosuchcommand\n$$"],
            "{errors:?}"
        );
        assert_eq!(errors[0].0, 13..23);
        assert!(errors[0].1.starts_with("unbalanced group"), "{errors:?}");
        // The reason alone, not the parser's drawing of where it happened.
        assert!(!errors[1].1.contains('\n'), "{errors:?}");
        for (r, _) in &errors {
            assert!(bare(&src[r.clone()]).contains("class=\"math"), "{r:?}");
        }
        assert!(math_errors("no formulas, `$\\left( x$` in code", &Macros::default()).is_empty());
    }

    /// A task item carries the class the preview drops the bullet for, so it shows the checkbox
    /// alone; a plain item beside it, nested or not, keeps its bullet.
    #[test]
    fn html_marks_task_items() {
        let h = bare("- [ ] todo\n- plain\n  - [x] nested\n");
        assert_eq!(h.matches("<li class=\"task-list-item\">").count(), 2, "{h}");
        assert!(
            h.contains("<li class=\"task-list-item\"><input disabled=\"\" type=\"checkbox\"/>"),
            "{h}"
        );
        assert!(h.contains("<li>plain"), "{h}");

        // A loose list puts the checkbox inside a paragraph; the item still takes the class.
        let h = bare("1. [x] one\n\n2. [ ] two\n");
        assert_eq!(h.matches("<li class=\"task-list-item\">").count(), 2, "{h}");
    }

    /// `[/]` opening an item is a task in progress, with a box of its own and its brackets gone;
    /// anywhere else it is text.
    #[test]
    fn html_draws_an_in_progress_task() {
        let h = bare("- [/] doing #x\n\n1. [/] loose\n\n2. two\n\nnot [/] here\n");
        let item = format!("<li class=\"task-list-item\">{IN_PROGRESS}doing <a href=");
        assert!(h.contains(&item), "{h}");
        assert!(h.contains(&format!("<p>{IN_PROGRESS}loose</p>")), "{h}");
        assert_eq!(h.matches("[/]").count(), 1, "{h}");
    }

    /// Both embed forms have to end up as a URL the preview's `accent:` scheme can serve: a
    /// markdown image relative to the note's directory, a wikilink embed rooted at the vault.
    #[test]
    fn html_resolves_both_image_forms() {
        let h = bare("![alt](Attachments/img-0.png)");
        assert!(
            h.contains("<img src=\"Attachments/img-0.png\" alt=\"alt\" />"),
            "{h}"
        );

        let h = bare("![[Attachments/img 1.png]]");
        assert!(
            h.contains("<img src=\"accent://file/Attachments/img%201.png\">"),
            "{h}"
        );

        // A space needs the pointy-bracket form in markdown, and is escaped the same way.
        let h = bare("![alt](<Attachments/img 0.png>)");
        assert!(h.contains("src=\"Attachments/img%200.png\""), "{h}");
    }

    /// A heading's `id` is the anchor `[text](#…)` completes and the editor resolves, so a click
    /// on one lands where Ctrl+click does: a repeat takes its suffix, markup and embeds count.
    #[test]
    fn html_gives_each_heading_its_anchor() {
        let src = "# Notes\n## Notes\n## `C++` and ![[logo.png]]\n";
        let h = bare(src);
        let ids: Vec<&str> = h
            .match_indices(" id=\"")
            .map(|(i, m)| {
                let rest = &h[i + m.len()..];
                &rest[..rest.find('"').unwrap()]
            })
            .collect();
        let headings = crate::markdown::analyze(src).headings;
        assert_eq!(ids, slugs(headings.iter().map(|h| h.text.as_str())), "{h}");
        assert_eq!(ids, ["notes", "notes-1", "c-and-logopng"]);
    }

    /// A same-page link written with a heading's text, as the editor resolves it, points at that
    /// heading's `id`, which is where a browser scrolls; one naming no heading is left as written.
    #[test]
    fn html_points_a_text_anchor_at_its_heading() {
        let h = bare(
            "[a](#My%20Section) [b](<#my section>) [c](#MY-SECTION) [d](#nowhere)\n\n\
             ## My Section\n",
        );
        for text in ["a", "b", "c"] {
            assert!(
                h.contains(&format!("<a href=\"#my-section\">{text}</a>")),
                "{h}"
            );
        }
        assert!(h.contains("<a href=\"#nowhere\">d</a>"), "{h}");
    }

    /// A block with an id carries it on its line marker, so an in-note `[text](#^id)` scrolls to
    /// it, and the `^id` itself is not shown, as Obsidian's reading view shows none.
    #[test]
    fn html_gives_a_block_its_id_and_hides_it() {
        let h = to_html(
            "Some prose. ^para\n\n- a\n- b\n\n^list\n",
            &Macros::default(),
        );
        assert!(
            h.contains("<p><span data-line=\"1\" id=\"^para\"></span>Some prose.</p>"),
            "{h}"
        );
        assert!(
            h.contains("<li><span data-line=\"3\" id=\"^list\"></span>a</li>"),
            "{h}"
        );
        assert!(!h.contains("^list<") && !h.contains(" ^para"), "{h}");
    }

    /// The source lines of the markers in `h`, top to bottom.
    fn lines(h: &str) -> Vec<&str> {
        h.match_indices("<span data-line=\"")
            .map(|(i, m)| {
                let rest = &h[i + m.len()..];
                &rest[..rest.find('"').unwrap()]
            })
            .collect()
    }

    /// A conflict block is its sides in tinted boxes, each captioned with its marker's label and
    /// rendered as the markdown it is, with no marker on the page: read as markdown, `=======`
    /// would make the current side a heading and `>>>>>>>` a quote.
    #[test]
    fn html_shows_a_conflict_as_its_sides() {
        let src = "intro\n<<<<<<< HEAD\nours *here*\n=======\n# Theirs\n\n- item\n\
                   >>>>>>> feature/<x>\nafter\n";
        let h = to_html(src, &Macros::default());
        assert_eq!(
            h,
            "<p><span data-line=\"1\"></span>intro</p>\n\
             <div class=\"conflict\">\n\
             <div class=\"conflict-current\">\
             <div class=\"conflict-label\"><span data-line=\"2\"></span>HEAD</div>\n\
             <p><span data-line=\"3\"></span>ours <em>here</em></p>\n\
             </div>\n\
             <div class=\"conflict-incoming\">\
             <div class=\"conflict-label\"><span data-line=\"4\"></span>feature/&lt;x></div>\n\
             <h1 id=\"theirs\"><span data-line=\"5\"></span>Theirs</h1>\n\
             <ul>\n<li><span data-line=\"7\"></span>item</li>\n</ul>\n\
             </div>\n\
             </div>\n\
             <p><span data-line=\"9\"></span>after</p>\n"
        );
    }

    /// A diff3 block's base sits between the two, and a side that deleted every line is an empty
    /// box under its label.
    #[test]
    fn html_shows_a_diff3_base_between_the_sides() {
        let h = to_html(
            "<<<<<<< HEAD\nours\n||||||| base\n## Base\n=======\n>>>>>>> side\n",
            &Macros::default(),
        );
        let order: Vec<usize> = ["conflict-current", "conflict-base", "conflict-incoming"]
            .iter()
            .map(|class| h.find(&format!("<div class=\"{class}\">")).expect(class))
            .collect();
        assert!(order.is_sorted(), "{h}");
        assert!(
            h.contains("<span data-line=\"3\"></span>base</div>\n<h2 id=\"base\">"),
            "{h}"
        );
        assert!(h.contains("side</div>\n</div>\n</div>"), "{h}");
        assert_eq!(lines(&h), ["1", "2", "3", "4", "5"]);
        for marker in ["<<<", "|||", "===", "&gt;&gt;", "blockquote"] {
            assert!(!h.contains(marker), "{marker} in {h}");
        }
    }

    /// Each stretch of a conflicted note is parsed with the whole note's definitions, so a
    /// reference link and a footnote find theirs across a block's edge, and the footnote is shown
    /// once, where it is written.
    #[test]
    fn html_resolves_definitions_across_a_conflict_block() {
        let src = "See [the docs][d] and a note[^n].\n\
                   <<<<<<< HEAD\n[^n]: The note.\n=======\n[d] too\n>>>>>>> side\n\n\
                   [d]: docs.md\n";
        let h = bare(src);
        assert_eq!(h.matches("<a href=\"docs.md\">").count(), 2, "{h}");
        assert!(
            h.contains("<sup class=\"footnote-reference\" id=\"fnref:n\"><a href=\"#fn:n\">1</a>"),
            "{h}"
        );
        assert_eq!(h.matches("class=\"footnote-definition\"").count(), 1, "{h}");
        assert!(!h.contains('['), "{h}");
    }

    /// An exported file stands outside the vault: no line markers, a vault link and a tag in their
    /// look with no address, which the stylesheet's `a` draws in the accent as on paper, a
    /// relative picture rooted at the vault, and none of the note's scripts.
    #[test]
    fn html_file_leaves_the_vault_behind() {
        let src = "# Head\n\nSee [[N]], #tag, [x](y.md), ![[paper.pdf]], [h](#Head) and \
                   [w](https://example.org). ^p\n\n\
                   ![a](../img%201.png) ![b](https://example.org/b.png) ![[c.png]] \
                   ![[d.drawio#P 2]]\n\n\
                   <script>alert(1)</script>\n<div>kept</div>\n\n\
                   In <SCRIPT src=x></Script>line, `<script>` shown\n\n\
                   <<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> side\n";
        let h = to_html_file(src, "a/b.md", &Macros::default());
        assert!(!h.contains("data-line"), "{h}");
        assert!(
            h.contains(
                "<p><span id=\"^p\"></span>See <a class=\"wikilink\">N</a>, \
                 <a class=\"tag\">#tag</a>, <a>x</a>, <a class=\"embed\">paper.pdf</a>, \
                 <a href=\"#head\">h</a> and <a href=\"https://example.org\">w</a>.</p>"
            ),
            "{h}"
        );
        // A picture's alt text holds such a link's text whole.
        let alt = to_html_file("![a [x](y.md) b](c.png)", "n.md", &Macros::default());
        assert!(alt.contains("alt=\"a x b\""), "{alt}");
        assert!(
            h.contains(
                "<p class=\"plate\"><img src=\"accent://file/img%201.png\" alt=\"a\" /> \
                 <img src=\"https://example.org/b.png\" alt=\"b\" /> \
                 <img src=\"accent://file/c.png\"> \
                 <img src=\"accent://file/d.drawio?page=P%202\"></p>"
            ),
            "{h}"
        );
        assert!(!h.to_ascii_lowercase().contains("<script"), "{h}");
        assert!(h.contains("<div>kept</div>"), "{h}");
        // Outside a vault the note's folder is a whole path, which the picture keeps.
        let loose = to_html_file("![a](img.png)", "/home/me/a/b.md", &Macros::default());
        assert!(
            loose.contains("<img src=\"accent://file//home/me/a/img.png\" alt=\"a\" />"),
            "{loose}"
        );
        assert!(
            h.contains("<p>In line, <code>&lt;script&gt;</code> shown</p>"),
            "{h}"
        );
        assert!(
            h.contains("<div class=\"conflict-label\">HEAD</div>"),
            "{h}"
        );
    }

    /// A quote opening with `[!type]` is a callout: its type on the quote, its title first inside
    /// and its header line gone. `[!x]` anywhere else is text.
    #[test]
    fn html_shows_a_callout() {
        // The body goes on in the header's paragraph, which keeps its marker.
        assert_eq!(
            to_html("> [!Note]\n> Body.\n", &Macros::default()),
            "<blockquote class=\"callout\" data-callout=\"note\">\n\
             <span data-line=\"1\"></span><p class=\"callout-title\">Note</p>\n\
             <p><span data-line=\"1\"></span>Body.</p>\n</blockquote>\n"
        );
        // A header alone takes its paragraph along; a title is plain text past the fold marker.
        assert_eq!(
            bare("> [!tip]- Read *this* & that\n>\n> Body.\n"),
            "<blockquote class=\"callout\" data-callout=\"tip\">\n\
             <p class=\"callout-title\">Read *this* &amp; that</p>\n<p>Body.</p>\n</blockquote>\n"
        );
        let h = bare("- > > [!my-type]\n");
        assert!(
            h.contains(
                "<blockquote>\n<blockquote class=\"callout\" data-callout=\"my-type\">\n\
                 <p class=\"callout-title\">My-type</p>\n</blockquote>"
            ),
            "{h}"
        );
        for src in ["> a [!x]\n", "> a\n> [!x]\n", "[!x]\n", ">     [!x]\n"] {
            let h = bare(src);
            assert!(!h.contains("callout") && h.contains("[!x]"), "{h}");
        }
    }

    /// The preview markers, a block's line and a task's link, are tested on their own; strip
    /// them so the older assertions stay about the HTML the renderer produces.
    fn bare(text: &str) -> String {
        let mut out = to_html(text, &Macros::default());
        while let Some(i) = out.find("<span data-line=\"") {
            let j = out[i..].find("></span>").unwrap() + i + "></span>".len();
            out.replace_range(i..j, "");
        }
        while let Some(i) = out.find("<a class=\"task\"") {
            let j = out[i..].find("\">").unwrap() + i + 2;
            out.replace_range(i..j, "");
            let k = out[i..].find("</a>").unwrap() + i;
            out.replace_range(k..k + 4, "");
        }
        out
    }

    /// A task's box links to its item's line, which a tap on Android's page flips; an exported
    /// file's is the box alone.
    #[test]
    fn a_tasks_box_links_to_its_line_on_the_page_alone() {
        let text = "intro\n\n- [ ] open\n- [/] doing\n  - [x] nested\n";
        let h = to_html(text, &Macros::default());
        for (line, input) in [
            (3, "<input disabled=\"\" type=\"checkbox\"/>\n"),
            (4, IN_PROGRESS),
            (5, "<input disabled=\"\" type=\"checkbox\" checked=\"\"/>\n"),
        ] {
            let link = format!("<a class=\"task\" href=\"accent://task/{line}\">{input}</a>");
            assert!(h.contains(&link), "{h}");
        }
        let file = to_html_file(text, "n.md", &Macros::default());
        assert!(!file.contains("accent://task"), "{file}");
        assert!(file.contains("<input disabled"), "{file}");
    }

    #[test]
    fn html_marks_block_source_lines() {
        let src = "# Title\n\nFirst para.\n\nSecond para.\n\n- item\n\n```rs\ncode\n```\n";
        let h = to_html(src, &Macros::default());
        assert_eq!(lines(&h), ["1", "3", "5", "7", "9"], "{h}");
        assert!(
            h.contains("<h1 id=\"title\"><span data-line=\"1\"></span>Title</h1>"),
            "{h}"
        );
        assert!(
            h.contains("<p><span data-line=\"5\"></span>Second para.</p>"),
            "{h}"
        );
    }

    /// A note of block ids renders in time linear in its length: four times the paragraphs take
    /// about four times as long, where looking every id up afresh per parser event took sixteen.
    #[test]
    #[ignore = "timing-sensitive; run with --release"]
    fn html_of_block_ids_scales_linearly() {
        let ms = |paragraphs: usize| {
            let note: String = (0..paragraphs)
                .map(|i| format!("Paragraph {i} with some prose in it. ^block-{i}\n\n"))
                .collect();
            (0..3)
                .map(|_| {
                    let t = std::time::Instant::now();
                    to_html(&note, &Macros::default());
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .fold(f64::MAX, f64::min)
        };
        let (small, large) = (ms(6_000), ms(24_000));
        assert!(large < 8.0 * small, "6k: {small:.1} ms, 24k: {large:.1} ms");
    }
}
