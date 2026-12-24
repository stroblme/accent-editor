//! Clip Link: a web page fetched by this machine and written into the vault as a note through a
//! clip template (`accent_core::clip`, DESIGN.md, Notes).

use super::*;
use crate::bibliography::web;
use accent_core::clip::{self, Page};
use accent_core::path::basename;

/// The most of a page that is read: one site's head alone runs to 835 KB.
const LIMIT: usize = 16 << 20;

/// Why there is no page to clip.
#[derive(Debug)]
enum Refused {
    /// Something else is at the address: what it is.
    Other(&'static str),
    /// Nothing came: the reason. The address alone can still be kept.
    Failed(String),
}

impl App {
    /// Clip Link…: ask for an address, `url` or the web link at the caret or on the clipboard
    /// filled in, and for a template where the vault has several to choose from.
    pub(crate) fn clip_link(self: &Rc<Self>, url: Option<&str>) {
        let Some(vault) = self.vault().cloned() else {
            return self.needs_vault("clip a link");
        };
        let at_caret = || {
            let tab = self.active()?;
            let link = || tab.link_at_cursor().map(|link| link.target);
            tab.url_at_cursor().or_else(link).filter(|url| is_web(url))
        };
        let url = url.map(str::to_string).or_else(at_caret);
        let app = self.clone();
        glib::spawn_future_local(async move {
            let listed = crate::work::attempt("clip a link", move || vault.clip_templates());
            match listed.await {
                Ok(templates) => app.ask_link(&url.unwrap_or_default(), templates),
                Err(why) => app.toast(&why),
            }
        });
    }

    /// The dialog of [`App::clip_link`], once the vault's clip templates are in.
    fn ask_link(self: &Rc<Self>, url: &str, templates: Vec<String>) {
        let entry = dialogs::name_entry("Web address", url);
        entry.set_input_purpose(gtk::InputPurpose::Url);
        let form = dialogs::form();
        form.append(&entry);
        let names: Vec<&str> = templates.iter().map(|t| basename(t)).collect();
        let picker = gtk::DropDown::from_strings(&names);
        if templates.len() > 1 {
            form.append(&dialogs::labelled("Template", &picker));
        }
        let dialog = dialogs::name_dialog("Clip Link", "Clip", &form);
        let typed = |entry: &gtk::Entry| clip::address(&entry.text());
        dialog.set_response_enabled(dialogs::CONFIRM, typed(&entry).is_some());
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| dialog.set_response_enabled(dialogs::CONFIRM, typed(entry).is_some())
        ));
        if url.is_empty() {
            let clipboard = self.window.clipboard();
            glib::spawn_future_local(glib::clone!(
                #[weak]
                entry,
                async move {
                    let copied = clipboard.read_text_future().await.ok().flatten();
                    let copied = copied.filter(|t| is_web(t) && clip::address(t).is_some());
                    // Not over what was typed while it came.
                    if let Some(copied) = copied.filter(|_| entry.text().is_empty()) {
                        entry.set_text(copied.trim());
                        entry.select_region(0, -1);
                    }
                }
            ));
        }
        let app = self.clone();
        dialogs::choose(&dialog, Some(&self.window), move |response| {
            if let (dialogs::CONFIRM, Some(url)) = (response.as_str(), typed(&entry)) {
                let template = templates.get(picker.selected() as usize);
                app.clip(&url, template.cloned(), false);
            }
        });
    }

    /// Clip the page at `url`, an address [`clip::address`] gave, through `template`, or through
    /// the one the vault gets for its first clip. One clipped before is opened instead, unless
    /// `again`, without the network.
    pub(crate) fn clip(self: &Rc<Self>, url: &str, template: Option<String>, again: bool) {
        let Some(vault) = self.vault().cloned() else {
            return;
        };
        let (app, url) = (self.clone(), url.to_string());
        glib::spawn_future_local(async move {
            if !again {
                let at = url.clone();
                match crate::work::attempt("clip a link", move || vault.clipped(&at)).await {
                    Ok(None) => {}
                    Ok(Some(note)) => return app.clipped_before(&note, url, template),
                    Err(why) => return app.toast(&why),
                }
            }
            let cancel = gio::Cancellable::new();
            let line = format!("Fetching {}…", clip::host(&url));
            let fetching = fetch(&url, &cancel);
            let page = web::on_bar(&app, move || line.clone(), &cancel, fetching).await;
            if cancel.is_cancelled() {
                return app.toast("Clip stopped");
            }
            match page {
                Ok(page) => app.write_clip(&url, template, page),
                Err(Refused::Other(what)) => {
                    let host = clip::host(&url);
                    app.toast(&format!("{host} sent {what}, not a web page to clip"));
                }
                Err(Refused::Failed(why)) => {
                    let weak = Rc::downgrade(&app);
                    let said = format!("Cannot clip the link: {why}");
                    app.toast_with(&said, "Clip Address Only", move || {
                        if let Some(app) = weak.upgrade() {
                            app.write_clip(&url, template.clone(), Page::default());
                        }
                    });
                }
            }
        });
    }

    /// The page at `url` is the note `note` already: open it, and offer another.
    fn clipped_before(self: &Rc<Self>, note: &str, url: String, template: Option<String>) {
        self.open_path(note);
        let weak = Rc::downgrade(self);
        let said = format!("Already clipped as {}", basename(note));
        self.toast_with(&said, "Clip Again", move || {
            if let Some(app) = weak.upgrade() {
                app.clip(&url, template.clone(), true);
            }
        });
    }

    /// Write `page` as the note of `url` and open it, saying so where a template was made for it.
    /// A page with a DOI is offered to the bibliography the pane shows or the tab in front is.
    fn write_clip(self: &Rc<Self>, url: &str, template: Option<String>, page: Page) {
        let Some(ops) = self.ops().cloned() else {
            return;
        };
        let bibliography = self.bibliography_target().map(|(path, _)| path);
        let (doi, pdf) = (page.doi.clone(), page.pdf.clone().unwrap_or_default());
        let (app, url, vault) = (self.clone(), url.to_string(), ops.vault.clone());
        glib::spawn_future_local(async move {
            let write = move || vault.clip(template.as_deref(), &url, &page);
            let clipped = match crate::work::attempt("clip the link", write).await {
                Ok(clipped) => clipped,
                Err(why) => return app.toast(&why),
            };
            (ops.open)(&clipped.note, &clipped.stops);
            let weak = Rc::downgrade(&app);
            match clipped.template {
                Some(Ok(made)) => {
                    let said = format!("Made {made}, the template of your clips");
                    let weak = weak.clone();
                    app.toast_with(&said, "Open Template", move || {
                        if let Some(app) = weak.upgrade() {
                            app.open_path(&made);
                        }
                    });
                }
                Some(Err(why)) => app.cannot("make a clip template", why),
                None => {}
            }
            if let (Some(doi), Some(path)) = (doi, bibliography) {
                app.toast_with("The page has a DOI", "Add Reference…", move || {
                    if let Some(app) = weak.upgrade() {
                        app.add_reference(&path, &doi, &pdf, None);
                    }
                });
            }
        });
    }
}

/// Whether `text` starts as a web address does.
pub(crate) fn is_web(text: &str) -> bool {
    let text = text.trim_start();
    text.starts_with("https://") || text.starts_with("http://")
}

/// The page at `url`, what else is there never read.
async fn fetch(url: &str, cancel: &gio::Cancellable) -> Result<Page, Refused> {
    let accept = "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5";
    let session = web::session();
    let (message, stream) =
        (web::open(&session, url, accept, cancel).await).map_err(Refused::Failed)?;
    let header = (message.response_headers())
        .and_then(|headers| headers.one("Content-Type"))
        .map(|header| header.to_ascii_lowercase());
    let kind = header.as_deref().unwrap_or_default();
    match kind.split(';').next().unwrap_or_default().trim() {
        "" | "text/html" | "application/xhtml+xml" => {}
        "application/pdf" => return Err(Refused::Other("a PDF")),
        kind if kind.starts_with("image/") => return Err(Refused::Other("a picture")),
        _ => return Err(Refused::Other("a file")),
    }
    let bytes =
        (web::read(&message, &stream, LIMIT, cancel, None).await).map_err(Refused::Failed)?;
    // Where a redirect led, to which the page's own addresses are relative.
    let at = message.uri().and_then(|at| clip::address(&at.to_str()));
    let at = at.unwrap_or_else(|| url.to_string());
    let read = move || Page::read(&decode(&bytes, header.as_deref()), &at, &resolved);
    (crate::work::off_thread("clipped page", read).await)
        .ok_or_else(|| Refused::Failed("the page could not be read".into()))
}

/// The whole address of `address` on a page at `base`, its percent-encoding as the page has it.
fn resolved(base: &str, address: &str) -> Option<String> {
    let whole = glib::Uri::resolve_relative(Some(base), address, glib::UriFlags::ENCODED);
    whole.ok().map(|whole| whole.to_string())
}

/// A page's bytes as text, in the encoding it says it is in, else UTF-8 where it reads as that,
/// else the web's own default.
fn decode(bytes: &[u8], header: Option<&str>) -> String {
    let said = clip::charset(header, bytes);
    let text = match (said, std::str::from_utf8(bytes)) {
        (None | Some("UTF-8"), Ok(text)) => text.to_string(),
        (Some("UTF-8"), Err(_)) => String::from_utf8_lossy(bytes).into_owned(),
        (said, _) => converted(bytes, said.unwrap_or("WINDOWS-1252")),
    };
    text.trim_start_matches('\u{feff}').to_string()
}

/// `bytes` out of the encoding `from`, a `�` for each byte it has no character for: a hundred at
/// most, past which the rest is read as UTF-8, as all of it is where iconv does not know `from`.
fn converted(mut bytes: &[u8], from: &str) -> String {
    let mut out = String::new();
    for _ in 0..100 {
        let offset = match glib::convert(bytes, "UTF-8", from) {
            Ok((text, _)) => {
                out.push_str(&String::from_utf8_lossy(&text));
                return out;
            }
            Err(glib::CvtError::IllegalSequence { offset, .. }) if offset < bytes.len() => offset,
            Err(_) => break,
        };
        if let Ok((text, _)) = glib::convert(&bytes[..offset], "UTF-8", from) {
            out.push_str(&String::from_utf8_lossy(&text));
        }
        out.push(char::REPLACEMENT_CHARACTER);
        bytes = &bytes[offset + 1..];
    }
    out.push_str(&String::from_utf8_lossy(bytes));
    out
}

/// A server on localhost that answers `answers` in turn, each a status, the headers of its own
/// and a body, and hands back every request it read.
#[cfg(any(test, feature = "bench"))]
pub(crate) fn serve(
    answers: Vec<(&'static str, &'static str, Vec<u8>)>,
) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (asked, requests) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for (status, headers, body) in answers {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
            let (mut request, mut byte) = (Vec::new(), [0]);
            while !request.ends_with(b"\r\n\r\n") && stream.read_exact(&mut byte).is_ok() {
                request.push(byte[0]);
            }
            let _ = asked.send(String::from_utf8_lossy(&request).into_owned());
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    (url, requests)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_fetched_and_what_is_none_is_not() {
        const HTML: &str = "Content-Type: text/html\r\n";
        // Shift_JIS said by the page alone, as Aozora Bunko's are.
        let title = b"<meta charset=Shift_JIS><title>\x90\xe1\x8d\x91</title>".to_vec();
        let (url, requests) = serve(vec![
            ("200 OK", HTML, title),
            (
                "302 Found",
                "Set-Cookie: a=b\r\nLocation: /to\r\n",
                Vec::new(),
            ),
            (
                "200 OK",
                "",
                "<title>Straße</title><main><a href='../b?x=%26&y=ä#c'>b</a> \
                 <a href='//e.org/d e'>d</a> <a href='accent://task/1'>t</a></main>"
                    .into(),
            ),
            (
                "200 OK",
                "Content-Type: application/pdf\r\n",
                b"%PDF-1.4".to_vec(),
            ),
            ("200 OK", "Content-Type: image/png\r\n", b"\x89PNG".to_vec()),
            ("403 Forbidden", HTML, b"<title>Denied</title>".to_vec()),
        ]);
        let context = glib::MainContext::new();
        let run = async {
            let cancel = gio::Cancellable::new();
            let at = |path: &str| clip::address(&format!("{url}{path}")).unwrap();
            let page = fetch(&at("/図書/ä b".replace(' ', "").as_str()), &cancel).await;
            assert_eq!(page.unwrap().title, "雪国");
            // What was asked, and all a site is told of the reader.
            let asked = requests.recv().unwrap().to_ascii_lowercase();
            assert!(
                asked.starts_with("get /%e5%9b%b3%e6%9b%b8/%c3%a4b http/1.1"),
                "{asked}"
            );
            assert!(
                asked.contains("user-agent: accent/2 bibliography\r\n"),
                "{asked}"
            );
            assert!(
                !asked.contains("cookie:") && !asked.contains("referer:"),
                "{asked}"
            );
            // A redirect is followed, no cookie of it kept, and the page's links are its own.
            let page = fetch(&at("/from/here/"), &cancel).await.unwrap();
            assert_eq!(page.title, "Straße");
            let links = format!("[b]({url}/b?x=%26&y=%C3%A4#c) [d](http://e.org/d%20e) t");
            assert_eq!(page.content, links);
            let asked: Vec<String> = requests.iter().take(2).collect();
            assert!(asked[1].starts_with("GET /to "), "{asked:?}");
            assert!(
                !asked[1].to_ascii_lowercase().contains("cookie:"),
                "{asked:?}"
            );
            for what in ["a PDF", "a picture"] {
                let page = fetch(&at("/file"), &cancel).await;
                assert!(
                    matches!(page, Err(Refused::Other(said)) if said == what),
                    "{page:?}"
                );
            }
            let page = fetch(&at("/refused"), &cancel).await;
            let said = "127.0.0.1 answered HTTP 403";
            assert!(
                matches!(&page, Err(Refused::Failed(why)) if why == said),
                "{page:?}"
            );
            // Nobody there.
            let page = fetch("http://127.0.0.1:1/", &cancel).await;
            assert!(matches!(page, Err(Refused::Failed(_))), "{page:?}");
        };
        context
            .with_thread_default(|| context.block_on(run))
            .unwrap();
    }

    #[test]
    fn bytes_no_encoding_has_are_marked() {
        assert_eq!(decode(b"caf\xe9 \x81 \x80", None), "café \u{fffd} €");
        assert_eq!(
            decode(b"\xff\xfeh\0i\0", Some("text/html; charset=utf-8")),
            "hi"
        );
        assert_eq!(decode(b"\xef\xbb\xbfhi", None), "hi");
        let bad = decode(&[0x81; 5000], None);
        assert_eq!(bad.chars().count(), 5000);
    }
}
