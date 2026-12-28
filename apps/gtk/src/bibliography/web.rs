//! A reference's metadata, from its identifier, and optional full text are separate, cancellable
//! network operations.
use super::edit::edited;
use super::*;
use crate::statusbar::Bytes;
use accent_api::link::Stop;
use soup::prelude::*;

pub(crate) fn session() -> soup::Session {
    // GIO's first look for a proxy and its first file wait for each other for good on two threads
    // (GLib 2.88.0). GTK opens a file long before a download, which the tests run without.
    #[cfg(test)]
    gio::Vfs::default();
    let session = soup::Session::new();
    session.set_timeout(30);
    session.set_user_agent("Accent/2 bibliography");
    #[cfg(target_os = "macos")]
    if let Ok(anchors) = gio::TlsFileDatabase::new("/etc/ssl/cert.pem") {
        session.set_tls_database(Some(&anchors));
    }
    session
}

/// `url`'s body, at most `limit` bytes, counted into `counted` as they come.
pub(crate) async fn get(
    session: &soup::Session,
    url: &str,
    accept: &str,
    limit: usize,
    cancel: &gio::Cancellable,
    counted: Option<&Bytes>,
) -> Result<Vec<u8>, String> {
    let (message, stream) = open(session, url, accept, cancel).await?;
    read(&message, &stream, limit, cancel, counted).await
}

/// Ask for `url`: the answer's headers and the stream its body comes on, for a 200 alone.
pub(crate) async fn open(
    session: &soup::Session,
    url: &str,
    accept: &str,
    cancel: &gio::Cancellable,
) -> Result<(soup::Message, gio::InputStream), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("Use an HTTP or HTTPS URL".into());
    }
    let message = soup::Message::new("GET", url).map_err(|e| e.to_string())?;
    if let Some(headers) = message.request_headers() {
        headers.append("Accept", accept);
    }
    let stream = gio::CancellableFuture::new(
        session.send_future(&message, glib::Priority::DEFAULT),
        cancel.clone(),
    )
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())?;
    if cancel.is_cancelled() {
        return Err("Cancelled".into());
    }
    if message.status_code() != 200 {
        let host = message.uri().and_then(|u| u.host()).unwrap_or_default();
        return Err(format!("{host} answered HTTP {}", message.status_code()));
    }
    Ok((message, stream))
}

/// The body of what [`open`] answered, at most `limit` bytes, counted into `counted`.
pub(crate) async fn read(
    message: &soup::Message,
    stream: &gio::InputStream,
    limit: usize,
    cancel: &gio::Cancellable,
    counted: Option<&Bytes>,
) -> Result<Vec<u8>, String> {
    let total = message.response_headers().map_or(0, |h| h.content_length());
    let mut bytes = Vec::new();
    loop {
        if cancel.is_cancelled() {
            return Err("Cancelled".into());
        }
        let chunk = gio::CancellableFuture::new(
            stream.read_bytes_future(65536, glib::Priority::DEFAULT),
            cancel.clone(),
        )
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        if chunk.is_empty() {
            break;
        }
        if bytes.len() + chunk.len() > limit {
            return Err("Download exceeds the size limit".into());
        }
        bytes.extend_from_slice(&chunk);
        if let Some(counted) = counted {
            counted.set(bytes.len() as u64, total.max(0) as u64);
        }
    }
    Ok(bytes)
}

pub(super) fn encoded(text: &str) -> String {
    glib::Uri::escape_string(text, None, false).to_string()
}

/// The DOI resolver, which hands a request for metadata on to the DOI's registry.
const DOI: &str = "doi.org";
/// NCBI's citation exporter, for PubMed and PubMed Central.
const NCBI: &str = "pmc.ncbi.nlm.nih.gov";
/// Open Library, for books.
const BOOKS: &str = "openlibrary.org";

/// What `id` is, and whom [`metadata`] asks about it.
pub(super) fn asked(id: &Identifier) -> (String, &'static str) {
    let ncbi = "pmc.ncbi.nlm.nih.gov, then doi.org for its DOI";
    let (what, whom) = match id {
        Identifier::Doi(_) => ("DOI", DOI),
        Identifier::Arxiv { version: None, .. } => ("arXiv number", DOI),
        Identifier::Arxiv {
            version: Some(version),
            ..
        } => return (format!("arXiv number, version {version}"), DOI),
        Identifier::Pubmed(_) => ("PubMed ID", ncbi),
        Identifier::Pmc(_) => ("PubMed Central ID", ncbi),
        Identifier::Isbn(_) => ("ISBN", BOOKS),
    };
    (what.into(), whom)
}

/// The BibTeX entry of `id`.
pub(super) async fn metadata(id: &Identifier, cancel: &gio::Cancellable) -> Result<String, String> {
    match id {
        Identifier::Doi(doi) => by_doi(doi, cancel).await,
        // The DOI is every version's, so the entry says which one was asked for.
        Identifier::Arxiv { id, version } => {
            let text = by_doi(&format!("10.48550/arxiv.{id}"), cancel).await?;
            match version {
                Some(version) => edited(&text, |bib| bib.set_field(0, "version", version)),
                None => Ok(text),
            }
        }
        Identifier::Pubmed(id) => by_pubmed("pubmed", id, cancel).await,
        Identifier::Pmc(id) => by_pubmed("pmc", id, cancel).await,
        Identifier::Isbn(isbn) => {
            let url =
                format!("https://{BOOKS}/api/books?bibkeys=ISBN:{isbn}&format=json&jscmd=data");
            let bytes = get(&session(), &url, "application/json", 2 << 20, cancel, None).await?;
            bib::book(&String::from_utf8_lossy(&bytes), isbn).map_err(|e| e.to_string())
        }
    }
}

/// The BibTeX entry of record `id` in NCBI's database `db`, its DOI's where it has one.
async fn by_pubmed(db: &str, id: &str, cancel: &gio::Cancellable) -> Result<String, String> {
    let url = format!("https://{NCBI}/api/ctxp/v1/{db}/?format=csl&id={id}");
    // It answers a request for JSON by that name with a 406.
    let bytes = get(&session(), &url, "*/*", 2 << 20, cancel, None).await?;
    match bib::pubmed(&String::from_utf8_lossy(&bytes)).map_err(|e| e.to_string())? {
        bib::Pubmed::Doi(doi) => by_doi(&doi, cancel).await,
        bib::Pubmed::Entry(text) => Ok(text),
    }
}

/// The BibTeX entry `doi`'s registry gives.
pub(super) async fn by_doi(doi: &str, cancel: &gio::Cancellable) -> Result<String, String> {
    let bytes = get(
        &session(),
        &format!("https://{DOI}/{}", encoded(doi)),
        "application/x-bibtex",
        2 << 20,
        cancel,
        None,
    )
    .await?;
    let text = String::from_utf8(bytes).map_err(|e| e.to_string())?;
    let bib = Library::parse(&text).map_err(|e| e.to_string())?;
    if bib.entries.len() != 1 {
        return Err("The DOI service did not return one BibTeX entry".into());
    }
    Ok(text)
}

/// The DOI's open-access copies, Unpaywall's when the reader gave an email, then Crossref's PDF
/// links. An arXiv DOI is DataCite's, which neither knows, so it is not sent.
pub(super) async fn pdf_urls(doi: &str, email: &str, cancel: &gio::Cancellable) -> Vec<String> {
    let mut urls = Vec::new();
    if bib::arxiv_pdf(doi).is_some() {
        return urls;
    }
    let session = session();
    if !email.trim().is_empty() {
        let url = format!(
            "https://api.unpaywall.org/v2/{}?email={}",
            encoded(doi),
            encoded(email.trim())
        );
        if let Ok(bytes) = get(&session, &url, "application/json", 2 << 20, cancel, None).await
            && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            if let Some(url) = json["best_oa_location"]["url_for_pdf"].as_str() {
                urls.push(url.to_string());
            }
            for location in json["oa_locations"].as_array().into_iter().flatten() {
                if let Some(url) = location["url_for_pdf"].as_str()
                    && !urls.iter().any(|u| u == url)
                {
                    urls.push(url.to_string());
                }
            }
        }
    }
    let url = format!("https://api.crossref.org/works/{}", encoded(doi));
    if let Ok(bytes) = get(&session, &url, "application/json", 2 << 20, cancel, None).await
        && let Ok(json) = serde_json::from_slice::<serde_json::Value>(&bytes)
    {
        for link in json["message"]["link"].as_array().into_iter().flatten() {
            if link["content-type"].as_str() == Some("application/pdf")
                && let Some(url) = link["URL"].as_str()
            {
                urls.push(url.to_string());
            }
        }
    }
    urls
}

/// The first of `urls` that answers with a PDF, its bytes counted into `counted`.
pub(super) async fn pdf(
    urls: &[String],
    cancel: &gio::Cancellable,
    counted: &Bytes,
) -> Result<Vec<u8>, String> {
    let session = session();
    let mut error =
        "No PDF found. Enter a direct PDF URL or attach a file from your browser.".to_string();
    for url in urls {
        match get(
            &session,
            url,
            "application/pdf",
            100 << 20,
            cancel,
            Some(counted),
        )
        .await
        {
            Ok(bytes) if bytes.windows(5).take(1024).any(|w| w == b"%PDF-") => return Ok(bytes),
            Ok(_) => {
                error =
                    "The server returned a web page. Download the PDF in your browser and attach it"
                        .into()
            }
            Err(why) => error = why,
        }
        if cancel.is_cancelled() {
            break;
        }
    }
    Err(error)
}

/// Await `work` with `line()` on the status bar and a Stop beside it that cancels `cancel`, as
/// a copy's line has.
pub(crate) async fn on_bar<T>(
    app: &Rc<App>,
    line: impl Fn() -> String + 'static,
    cancel: &gio::Cancellable,
    work: impl std::future::Future<Output = T>,
) -> T {
    let stop = Stop::default();
    let (bar, retold, cancel, stopped) = (app.clone(), app.clone(), cancel.clone(), stop.clone());
    crate::statusbar::counting(
        move |text, running| bar.statusbar.set_stoppable(text, running, &stop),
        move |from, to| retold.statusbar.retell_transfer(from, to),
        // A Stop only raises its flag, so the bar's tick is where it reaches the request.
        move || {
            if stopped.stopped() {
                cancel.cancel();
            }
            Some(line())
        },
        work,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_check_status_size_and_pdf_content() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/paper", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for (status, body) in [
                ("200 OK", "%PDF-1.4\nfixture"),
                ("200 OK", "<html>Login required</html>"),
                ("200 OK", "too large"),
                ("403 Forbidden", "denied"),
            ] {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                write!(
                    stream,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    let cancel = gio::Cancellable::new();
                    let counted = Bytes::default();
                    assert!(
                        pdf(std::slice::from_ref(&url), &cancel, &counted)
                            .await
                            .unwrap()
                            .starts_with(b"%PDF-")
                    );
                    assert_eq!(counted.line("PDF").as_deref(), Some("PDF… 0.0/0.0 MB"));
                    assert!(
                        pdf(std::slice::from_ref(&url), &cancel, &counted)
                            .await
                            .unwrap_err()
                            .contains("web page")
                    );
                    assert!(
                        get(&session(), &url, "*/*", 3, &cancel, None)
                            .await
                            .unwrap_err()
                            .contains("size limit")
                    );
                    assert_eq!(
                        get(&session(), &url, "*/*", 100, &cancel, None)
                            .await
                            .unwrap_err(),
                        "127.0.0.1 answered HTTP 403"
                    );
                    cancel.cancel();
                    assert!(
                        get(&session(), &url, "*/*", 100, &cancel, None)
                            .await
                            .is_err()
                    );
                })
            })
            .unwrap();
        server.join().unwrap();
    }

    #[test]
    #[ignore = "network: cargo test -p accent -- --ignored arxiv"]
    fn downloads_an_arxiv_doi_from_arxiv() {
        let url = bib::arxiv_pdf("https://doi.org/10.48550/arXiv.2611.11858").unwrap();
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let counted = Bytes::default();
                let bytes = context.block_on(pdf(&[url], &gio::Cancellable::new(), &counted));
                assert!(bytes.unwrap().starts_with(b"%PDF-"));
            })
            .unwrap();
    }

    #[test]
    #[ignore = "network: cargo test -p accent -- --ignored every_service"]
    fn every_service_gives_one_entry() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                for (typed, field, value) in [
                    ("arXiv:1706.03762v5", "version", "5"),
                    (
                        "978-0-306-40615-7",
                        "author",
                        "George C. Clark and J. Bibb Cain",
                    ),
                    ("PMC3531190", "journal", "Nucleic Acids Research"),
                    // A record without a DOI.
                    ("20301295", "eprint", "20301295"),
                ] {
                    let id = Identifier::parse(typed).unwrap();
                    let text = context.block_on(metadata(&id, &gio::Cancellable::new()));
                    let bib = Library::parse(&text.unwrap()).unwrap();
                    assert_eq!(bib.value(&bib.entries[0], field), value, "{}", bib.source);
                }
            })
            .unwrap();
    }
}
