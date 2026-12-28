use super::*;

#[test]
fn field_edits_preserve_every_unrelated_byte() {
    let raw = "% @article{ignored,}\n@string{j = {A Journal}}\n@article(old,\n TITLE = {A {Protected} title}, % keep\n journal=j # { Supplement},\n custom = \"a {\\\"o} b\",\n year=2020\n)\n";
    let bib = Library::parse(raw).unwrap();
    assert_eq!(bib.entries.len(), 1);
    assert_eq!(
        bib.value(&bib.entries[0], "journal"),
        "A Journal Supplement"
    );
    let changed = bib.set_field(0, "year", "2026").unwrap();
    assert_eq!(changed, raw.replace("year=2020", "year={2026}"));
    assert!(Library::parse("@article{x,title={broken}").is_err());
    assert!(Library::parse("@article{x,title={a},title={b}}").is_err());
}

#[test]
fn copy_keeps_dependencies_and_refuses_collisions() {
    let raw = "@string{j={Journal}}\n@book{parent,title=j,year={2020}}\n@inbook{child,crossref={parent},title={Chapter}}\n@book{other,title={Unselected}}";
    let bib = Library::parse(raw).unwrap();
    let copied = bib.copy_entries(&[1], "% destination\n").unwrap();
    assert!(copied.starts_with("% destination\n"));
    assert!(copied.contains("@string"));
    assert!(copied.contains("@book{parent"));
    assert!(!copied.contains("@book{other"));
    assert!(
        bib.copy_entries(&[1], "@book{parent,title={Different}}")
            .is_err()
    );
    assert!(bib.copy_entries(&[1], "@string{j={Different}}").is_err());
}

#[test]
fn identity_and_keys_preserve_distinct_versions() {
    let raw = "@article{a,author={Smith, Jane},title={The Quantum Paper},year=2024,doi={https://doi.org/10.1234/ABC}}\n@article{b,author={Smith, Jane},title={The Quantum Paper},year=2024,doi={10.1234/abc}}\n@article{c,author={Smith, Jane},title={The Quantum Paper},year=2024,doi={10.1234/other}}";
    let bib = Library::parse(raw).unwrap();
    assert_eq!(bib.duplicates(), vec![(0, 1)]);
    assert_eq!(
        bib.generate_key(0, "{author}_{title}_{year}").unwrap(),
        "smith_quantum_2024"
    );
    assert!(bib.generate_key(0, "{unknown}").is_err());
    assert_eq!(
        doi("https://doi.org/10.1234/ABC%28x%29").unwrap(),
        "10.1234/abc(x)"
    );
    assert!(doi("https://example.org/10.1234/a").is_none());
}

/// A book or a PubMed record without a DOI is known by its title, author and year, as Merge
/// Duplicates knows it, however its braces and case are; a paper whose DOI is another is not.
#[test]
fn an_entry_without_a_doi_is_known_by_its_title_author_and_year() {
    let held = "@book{knuth,author={Knuth, Donald E.},title={The {TeX}book},date={1984-01}}\n@article{draft,author={Smith, Jane},title={The Quantum Paper},year=2024,doi={10.1234/abc}}";
    let held = Library::parse(held).unwrap();
    let again = |raw: &str| {
        let new = Library::parse(raw).unwrap();
        held.holding(&new, &new.entries[0]).map(|e| e.key.clone())
    };
    let book = |year: &str| {
        format!("@book{{new,author={{Knuth, Donald E.}},title={{The TeXbook}},year={year}}}")
    };
    assert_eq!(again(&book("1984")).as_deref(), Some("knuth"));
    assert_eq!(again(&book("1986")), None);
    let paper = |doi: &str| {
        format!("@article{{new,author={{Smith, Jane}},title={{The quantum paper}},year=2024{doi}}}")
    };
    assert_eq!(again(&paper("")).as_deref(), Some("draft"));
    assert_eq!(again(&paper(",doi={10.1234/other}")), None);
    assert_eq!(again("@book{new,title={The TeXbook},year=1984}"), None);
}

#[test]
fn arxiv_identifiers_map_to_arxivs_own_pdf() {
    let pdf = |id: &str| Some(format!("https://arxiv.org/pdf/{id}"));
    for (input, id) in [
        ("https://doi.org/10.48550/arXiv.2611.11858", "2611.11858"),
        ("10.48550/ARXIV.2611.11858", "2611.11858"),
        ("10.48550/arXiv.hep-th/9901001", "hep-th/9901001"),
        ("arXiv:2611.11858v2", "2611.11858v2"),
        ("0704.0001", "0704.0001"),
        ("math.GT/0309136", "math/0309136"),
        ("solv-int/9901001v1", "solv-int/9901001v1"),
        ("https://arxiv.org/abs/2611.11858", "2611.11858"),
        ("https://arxiv.org/html/2611.11858v3#S1", "2611.11858v3"),
        (
            "http://www.arxiv.org/pdf/hep-th/9901001v1.pdf",
            "hep-th/9901001v1",
        ),
    ] {
        assert_eq!(arxiv_pdf(input), pdf(id), "{input}");
    }
    for input in [
        "10.1234/2611.11858",
        "https://example.org/abs/2611.11858",
        "2611.118",
        "hep-th/990100",
        "",
    ] {
        assert_eq!(arxiv_pdf(input), None, "{input}");
    }
    // `c`'s arXiv copy is found beside its publisher DOI; a download tries it after the DOI's.
    let bib = Library::parse(
        "@misc{a,eprint={2611.11858},archivePrefix={arXiv}}\n@misc{b,eprint={hep-th/9901001},eprinttype={arxiv}}\n@misc{c,doi={10.1103/x},url={https://arxiv.org/abs/2611.11858}}\n@misc{d,eprint={2611.11858},archivePrefix={HAL}}\n@misc{e,doi={10.1103/x}}\n@misc{f,doi={10.48550/ARXIV.2611.11858},version={2}}\n@misc{g,url={https://arxiv.org/abs/2611.11858v1},version={2.0 beta}}",
    )
    .unwrap();
    let found: Vec<_> = bib.entries.iter().map(|e| bib.arxiv_pdf(e)).collect();
    assert_eq!(
        found,
        [
            pdf("2611.11858"),
            pdf("hep-th/9901001"),
            pdf("2611.11858"),
            None,
            None,
            pdf("2611.11858v2"),
            pdf("2611.11858v1")
        ]
    );
}

#[test]
fn an_identifier_is_known_by_its_shape() {
    let arxiv = |id: &str, version: Option<&str>| Identifier::Arxiv {
        id: id.into(),
        version: version.map(str::to_string),
    };
    for (input, id) in [
        (" 10.1234/ABC ", Identifier::Doi("10.1234/abc".into())),
        (
            "https://doi.org/10.1234/abc",
            Identifier::Doi("10.1234/abc".into()),
        ),
        ("1706.03762v7", arxiv("1706.03762", Some("7"))),
        ("arXiv: math.DG/0309136", arxiv("math/0309136", None)),
        ("10.48550/arXiv.1706.03762", arxiv("1706.03762", None)),
        ("8668867", Identifier::Pubmed("8668867".into())),
        ("PMID: 8668867", Identifier::Pubmed("8668867".into())),
        (
            "https://pubmed.ncbi.nlm.nih.gov/8668867/?from=x",
            Identifier::Pubmed("8668867".into()),
        ),
        ("PMC3531190", Identifier::Pmc("3531190".into())),
        ("pmcid: PMC3531190", Identifier::Pmc("3531190".into())),
        ("PMCID 3531190", Identifier::Pmc("3531190".into())),
        (
            "https://www.ncbi.nlm.nih.gov/pmc/articles/PMC3531190/",
            Identifier::Pmc("3531190".into()),
        ),
        (
            "978-0-262-03384-8",
            Identifier::Isbn("9780262033848".into()),
        ),
        (
            "ISBN-13: 978 0 262 03384 8",
            Identifier::Isbn("9780262033848".into()),
        ),
        ("isbn 0-8044-2957-x", Identifier::Isbn("080442957X".into())),
    ] {
        assert_eq!(Identifier::parse(input), Some(id), "{input}");
    }
    for input in [
        "",
        "Attention Is All You Need",
        "https://example.org/a",
        "0123",
        "123456789",
        "https://pubmed.ncbi.nlm.nih.gov/",
        "978-0-262-03384-7",
        "0-8044-2957-1",
        "X804429570",
    ] {
        assert_eq!(Identifier::parse(input), None, "{input}");
    }
}

#[test]
fn a_pdfs_text_gives_the_identifier_it_is_known_by() {
    for (text, found) in [
        // The stamp before the DOI of a paper on the same page, and its version with it.
        (
            "doi:10.1234/cited\narXiv:1706.03762v7 [cs.CL] 2 Aug 2023",
            Some(("1706.03762v7", 1)),
        ),
        // A cover first, and the sentence's own punctuation.
        (
            "Downloaded from here\x0cPhys. (https://doi.org/10.1016/0006-2944(75)90147-7).",
            Some(("10.1016/0006-2944(75)90147-7", 2)),
        ),
        // A figure's DOI goes on from its paper's.
        (
            "10.1371/journal.pone.0000308.g001 and 10.1371/journal.pone.0000308",
            Some(("10.1371/journal.pone.0000308", 1)),
        ),
        (
            "Title\x0cISBN-13: 978-0-306-40615-7 1 2 3\nISBN 0-306-40615-2 pbk",
            Some(("9780306406157", 2)),
        ),
        // A chapter's DOI says more than its book's number.
        (
            "ISBN 978-0-306-40615-7\x0c10.1234/chapter",
            Some(("10.1234/chapter", 2)),
        ),
        ("See arXiv:1706.03762 and ISBN 978-0-306-40615-8", None),
        ("a\x0cb\x0cc\x0cd\x0c10.1234/reference", None),
    ] {
        let known = Identifier::find(text).map(|(id, page)| (id.to_string(), page));
        assert_eq!(known, found.map(|(id, n)| (id.to_string(), n)), "{text}");
    }
}

#[test]
fn a_draft_holds_what_a_pdf_says_of_itself() {
    for (author, names) in [
        (
            "Ada Doe, Sam Jones, and Kim Lee",
            "Ada Doe and Sam Jones and Kim Lee",
        ),
        ("Doe, Ada; Jones, Sam", "Doe, Ada and Jones, Sam"),
        ("Doe, Ada", "Doe, Ada"),
        ("Ada Doe & Sam Jones", "Ada Doe and Sam Jones"),
        ("", ""),
    ] {
        let bib = Library::parse(&draft("50% of }{ it", author)).unwrap();
        assert_eq!(bib.value(&bib.entries[0], "title"), r"50\% of  it");
        assert_eq!(bib.value(&bib.entries[0], "author"), names);
    }
}

#[test]
fn a_pubmed_record_gives_its_doi_or_an_entry() {
    let doi =
        r#"{"title":"A","DOI":"10.1002/(SICI)1097-0258(19960229)15:4<361::AID-SIM168>3.0.CO;2-4"}"#;
    assert_eq!(
        pubmed(doi).unwrap(),
        Pubmed::Doi("10.1002/(sici)1097-0258(19960229)15:4<361::aid-sim168>3.0.co;2-4".into())
    );
    let Pubmed::Entry(text) = pubmed(
        r#"{"title":"R&D of <i>E. coli</i> \\input{x}\n}, note={y","type":"article-journal",
        "author":[{"family":"Harrell","given":"F E","suffix":"Jr"},{"family":"Lee","given":"K L"},
        {"literal":"Trials and Errors Group"}],"container-title":"Statistics in medicine",
        "publisher-place":"England","issued":{"date-parts":[[1996,2,28]]},"page":"361-87",
        "volume":"15","issue":"4","PMID":"8668867"}"#,
    )
    .unwrap() else {
        panic!("no DOI is named");
    };
    let bib = Library::parse(&text).unwrap();
    let [entry] = &bib.entries[..] else {
        panic!("{text}");
    };
    assert_eq!(entry.kind, "article");
    let fields: Vec<_> = (entry.fields.iter())
        .map(|f| (f.name.as_str(), bib.value(entry, &f.name)))
        .collect();
    let expected = [
        ("title", r"R\&D of E. coli inputx , note=y"),
        (
            "author",
            "Harrell, Jr, F E and Lee, K L and {Trials and Errors Group}",
        ),
        ("journal", "Statistics in medicine"),
        ("year", "1996"),
        ("volume", "15"),
        ("number", "4"),
        ("pages", "361--87"),
        ("eprint", "8668867"),
        ("eprinttype", "pubmed"),
    ];
    assert_eq!(
        fields,
        expected.map(|(name, value)| (name, value.to_string()))
    );
    assert!(pubmed("[]").is_err());
}

#[test]
fn an_open_library_record_gives_a_book_naming_each_author_once() {
    let json = r#"{"ISBN:9780306406157":{"title":"Error-correction coding","subtitle":"A primer",
        "authors":[{"name":"George C. Clark"},{"name":"George C. Clark Jr."},{"name":"J. Bibb Cain III"}],
        "publishers":[{"name":"Plenum Press"},{"name":"Other"}],"publish_places":[{"name":"New York"}],
        "publish_date":"07-01-1981"}}"#;
    let text = book(json, "9780306406157").unwrap();
    let bib = Library::parse(&text).unwrap();
    let entry = &bib.entries[0];
    assert_eq!(entry.kind, "book");
    for (name, value) in [
        ("title", "Error-correction coding: A primer"),
        ("author", "George C. Clark and Cain, III, J. Bibb"),
        ("publisher", "Plenum Press"),
        ("address", "New York"),
        ("year", "1981"),
        ("isbn", "9780306406157"),
    ] {
        assert_eq!(bib.value(entry, name), value);
    }
    assert!(book("{}", "9780306406157").is_err());
}

#[test]
fn attachments_rebase_and_escape_jabref_separators() {
    let files = Attachment::parse("Paper:papers/a\\;b.pdf:PDF;:papers/other.pdf:PDF").unwrap();
    assert_eq!(files[0].path, "papers/a;b.pdf");
    let rebased = rebase_files("library/main.bib", "projects/paper/refs.bib", &files).unwrap();
    assert_eq!(rebased[0].path, "../../library/papers/a;b.pdf");
    assert_eq!(
        Attachment::parse(&Attachment::format(&rebased)).unwrap(),
        rebased
    );
    assert!(attachment_path("main.bib", "../../escape.pdf").is_err());
}

#[test]
fn comments_preambles_and_quoted_parentheses_survive_edits() {
    let raw = "@comment{a, b {nested}}\n@preamble{\"a\" # {b}}\n@article(key,title=\"a ) {b}\",year=2020)";
    let bib = Library::parse(raw).unwrap();
    assert_eq!(bib.entries.len(), 1);
    assert_eq!(
        bib.set_field(0, "year", "2021").unwrap(),
        raw.replace("year=2020", "year={2021}")
    );
    assert!(bib.set_field(0, "title", "x}, injected={bad").is_err());
}

#[test]
fn field_insertion_respects_comments_and_rejects_invalid_expressions() {
    let raw = "@article{x,title={A} % comment\n}";
    let bib = Library::parse(raw).unwrap();
    let after = bib.set_field(0, "year", "2024").unwrap();
    assert_eq!(
        Library::parse(&after)
            .unwrap()
            .value(&Library::parse(&after).unwrap().entries[0], "year"),
        "2024"
    );
    assert!(Library::parse("@article{x, title={A} nonsense}").is_err());
}

#[test]
fn transfers_preserve_preambles_and_protect_remaining_children() {
    let bib = Library::parse("@string{prefix={A}}\n@preamble{prefix # { command}}\n@book{parent,title={Book}}\n@inbook{child,crossref={parent}}").unwrap();
    let copied = bib.copy_entries(&[1], "").unwrap();
    assert!(copied.contains("@preamble{prefix # { command}}"));
    assert!(copied.contains("@string{prefix={A}}"));
    assert_eq!(bib.copy_entries(&[1], &copied).unwrap(), copied);
    assert!(bib.move_remainder(&[0]).is_err());
    assert!(bib.move_remainder(&[1]).unwrap().contains("@book{parent"));
    assert!(
        !bib.move_remainder(&[0, 1])
            .unwrap()
            .contains("@book{parent")
    );
}

#[test]
fn attachment_rebasing_normalizes_destination() {
    let files = Attachment::parse(":paper.pdf:PDF").unwrap();
    let rebased = rebase_files("library/main.bib", "project/../refs.bib", &files).unwrap();
    assert_eq!(rebased[0].path, "library/paper.pdf");
    assert!(rebase_files("library/main.bib", "../refs.bib", &files).is_err());
}

#[test]
fn a_citation_is_written_as_the_document_reads_one() {
    assert_eq!(citation(&["a", "b:2"], false), "\\cite{a,b:2}");
    assert_eq!(
        citation(&["knuth84", "doe:2020"], true),
        "@knuth84 @doe:2020"
    );
    // A key `@` cannot spell is cited by its label, quoted as a Typst string.
    assert_eq!(
        citation(&["10.1000/x", "end.", "a\"b"], true),
        "#cite(label(\"10.1000/x\")) #cite(label(\"end.\")) #cite(label(\"a\\\"b\"))"
    );
}
