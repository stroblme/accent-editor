//! A page's text in reading order, the links a selection makes and where they land, and search.

use super::*;

#[test]
fn glyphs_are_non_empty_and_in_reading_order() {
    let Some((_d, doc)) = open_tiny() else { return };
    let glyphs = doc.page_text(0).unwrap();
    assert!(!glyphs.is_empty());
    let text: String = glyphs.iter().map(|g| g.ch).collect();
    assert!(text.contains("Hello accent"), "got {text:?}");
    // Single line of left-to-right text: boxes advance, and none is degenerate.
    let inked: Vec<_> = glyphs.iter().filter(|g| !g.ch.is_whitespace()).collect();
    assert!(inked.windows(2).all(|w| w[0].rect.left <= w[1].rect.left));
    assert!(inked.iter().all(|g| g.rect.height() > 0.0));
    // Indices are pdfium's and must line up with the vector positions we index by.
    assert!(glyphs.iter().enumerate().all(|(i, g)| g.index == i));
}

#[test]
fn selection_link_has_the_obsidian_shape() {
    let Some((_d, doc)) = open_tiny() else { return };
    let sel = Selection {
        page: 0,
        start: 0,
        end: 40,
    };
    let glyphs = doc.page_text(0).unwrap();
    let out = selection_link(&glyphs, "notes/paper.pdf", &sel);
    // Stand-in for ^\[\[.+\.pdf#page=\d+&selection=\d+,\d+,\d+,\d+\]\]$ without a regex dep.
    let body = out
        .link
        .strip_prefix("[[")
        .and_then(|s| s.strip_suffix("]]"))
        .expect("wrapped in [[ ]]");
    let (file, rest) = body.split_once("#page=").expect("#page=");
    assert!(file.ends_with(".pdf") && !file.is_empty());
    let (page, sel_part) = rest.split_once("&selection=").expect("&selection=");
    assert!(page.parse::<u32>().is_ok(), "page {page:?}");
    let nums: Vec<_> = sel_part.split(',').collect();
    assert_eq!(nums.len(), 4, "{sel_part:?}");
    assert!(
        nums.iter().all(|n| n.parse::<usize>().is_ok()),
        "{sel_part:?}"
    );

    assert!(out.text.starts_with("Hello"), "{:?}", out.text);
    assert!(!out.quads.is_empty());
}

#[test]
fn selection_quads_round_trips_selection_link() {
    let Some((_d, doc)) = open_tiny() else { return };
    let glyphs = doc.page_text(0).unwrap();
    let sel = Selection {
        page: 0,
        start: 0,
        end: 12,
    };
    let out = selection_link(&glyphs, "paper.pdf", &sel);
    let anchor = out.link.split_once('#').unwrap().1.trim_end_matches("]]");
    let at = crate::markdown::pdf_anchor(anchor).unwrap();
    assert_eq!(at.page, 0);

    let (range, quads) = selection_quads(&glyphs, at.selection.unwrap()).unwrap();
    assert_eq!(range, 0..12);
    assert!(same_quads(&quads, &out.quads), "{quads:?} {:?}", out.quads);

    // Numbers past the page's lines are a link from another engine, not a panic.
    assert!(selection_quads(&glyphs, [99, 0, 99, 3]).is_none());
    assert!(selection_quads(&glyphs, [0, 0, 0, 0]).is_none());
}

/// A note link lands by its numbers, or failing them by the text it quotes; one pointing at
/// nothing paints nothing, and one exported into the file steps aside for the annotation.
#[test]
fn a_note_link_lands_by_its_numbers_then_its_text() {
    let Some((_d, mut doc)) = open_tiny() else {
        return;
    };
    let link = |selection: [usize; 4], alias: Option<&str>| crate::index::PdfLink {
        src_rel_path: "Note.md".to_string(),
        byte_start: 0,
        page: 0,
        selection,
        alias: alias.map(str::to_string),
    };
    let links = [
        link([0, 0, 0, 5], None),
        // Numbers from another edition of the document: the quoted text still finds it.
        link([7, 0, 7, 6], Some("accent")),
        link([7, 0, 7, 6], Some("not on the page")),
    ];
    let mut glyphs = std::collections::HashMap::new();
    let found = highlight_quads(&doc, &mut glyphs, &links);
    let on_page: Vec<usize> = found[&0].iter().map(|(_, at)| *at).collect();
    assert_eq!(on_page, [0, 1], "{found:?}");
    assert!(
        glyphs.contains_key(&0),
        "the page's text is kept for the next ask"
    );

    let exported = Highlight {
        page: 0,
        quads: found[&0][0].0.clone(),
        color: [255, 255, 0, 255],
        contents: None,
    };
    doc.add_highlights(&[exported]).unwrap();
    let after = highlight_quads(&doc, &mut glyphs, &links);
    let on_page: Vec<usize> = after[&0].iter().map(|(_, at)| *at).collect();
    assert_eq!(
        on_page,
        [1],
        "the exported one is in the page's own pixels now"
    );
}

/// A page pdfium would not read is not kept as one without text: the page's glyphs, which the
/// selection's `Request::Text` reads from the same cache, are read again on the next ask.
#[test]
fn a_page_that_would_not_read_is_not_kept_empty() {
    let Some((_d, doc)) = open_tiny() else {
        return;
    };
    let past_the_last = crate::index::PdfLink {
        src_rel_path: "Note.md".to_string(),
        byte_start: 0,
        page: 9,
        selection: [0, 0, 0, 5],
        alias: None,
    };
    assert!(doc.page_text(9).is_err());
    let mut glyphs = std::collections::HashMap::new();
    assert!(highlight_quads(&doc, &mut glyphs, &[past_the_last]).is_empty());
    assert!(!glyphs.contains_key(&9), "{glyphs:?}");
}

#[test]
fn link_with_alias_quotes_the_text_on_one_line() {
    let link = "[[a.pdf#page=1&selection=0,0,0,5]]";
    assert_eq!(
        link_with_alias(link, " a |b]]\n c "),
        "[[a.pdf#page=1&selection=0,0,0,5|a b c]]"
    );
    assert_eq!(link_with_alias(link, "  \n "), link);
}

#[test]
fn search_is_case_insensitive_and_empty_safe() {
    let Some((_d, doc)) = open_tiny() else { return };
    let plain = Options::default();
    let hits = doc.search(1, "second", plain).unwrap();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert!(
        hits[0].iter().any(|r| r.width() > 0.0 && r.height() > 0.0),
        "{:?}",
        hits[0]
    );
    assert!(doc.search(1, "", plain).unwrap().is_empty(), "empty query");
    assert!(
        doc.search(0, "second", plain).unwrap().is_empty(),
        "other page"
    );
}

/// The find bar's Match Case and Match Whole Word, over "Second page".
#[test]
fn search_matches_case_and_whole_words_when_asked() {
    let Some((_d, doc)) = open_tiny() else { return };
    let count = |query, case, word| {
        let options = Options {
            case,
            word,
            regex: false,
        };
        doc.search(1, query, options).unwrap().len()
    };
    assert_eq!(count("second", true, false), 0);
    assert_eq!(count("Second", true, false), 1);
    assert_eq!(count("Secon", false, false), 1);
    assert_eq!(count("Secon", false, true), 0);
    assert_eq!(count("second", false, true), 1);
}

/// Match Whole Word ends a word where the editor's `\b` does, `_`, `é` and digits being word
/// characters and brackets not, whatever pdfium's own rule says; and a mark is the box round its
/// glyphs a line of the font high, where `search` gives the inked extent.

#[test]
fn whole_words_are_the_editors_and_marks_are_a_line_high() {
    let content = "BT /F1 14 Tf 60 700 Td (beta_gamma [x] caf\\351 3x . end) Tj ET";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]\
         /Resources<</Font<</F1 4 0 R>>>>/Contents 5 0 R>>"
            .to_string(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".to_string(),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
    ];
    let Some((_d, doc)) = open_pdf(&accent_pdf::fixtures::document_of(&objects)) else {
        return;
    };
    let word = Options {
        word: true,
        ..Options::default()
    };
    let count = |query| doc.search(0, query, word).unwrap().len();
    assert_eq!(count("beta"), 0, "`_` goes on with the word");
    assert_eq!(count("beta_gamma"), 1);
    assert_eq!(count("x"), 1, "a bracket ends a word");
    assert_eq!(count("caf"), 0, "`é` goes on with the word");
    assert_eq!(count("3"), 0, "a digit goes on with the word");
    assert_eq!(
        count("."),
        0,
        "nor has a `.` between spaces an edge, as in a buffer"
    );
    assert_eq!(
        doc.search(0, "caf", Options::default()).unwrap().len(),
        1,
        "only under Match Whole Word"
    );
    // The mark round `.` is the line its glyph stands in, its box as a selection paints it.
    let glyphs = doc.page_text(0).unwrap();
    let dot = glyphs.iter().find(|g| g.ch == '.').unwrap().rect;
    let tight = doc.search(0, ".", Options::default()).unwrap()[0][0];
    let marks = doc.search_marks(0, ".", Options::default()).unwrap();
    assert!(tight.height() < dot.height() / 3.0, "{tight:?} {dot:?}");
    assert_eq!(marks, [vec![dot]]);
}

/// A match that runs onto the next line is marked by a box on each line, round its glyphs there,
/// and a line set in two text objects is still one box.
#[test]
fn a_match_over_two_lines_is_marked_a_box_a_line() {
    let content = "BT /F1 14 Tf 60 700 Td (alpha done) Tj 0 -20 Td (second ) Tj (line) Tj ET";
    let objects = [
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]\
         /Resources<</Font<</F1 4 0 R>>>>/Contents 5 0 R>>"
            .to_string(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string(),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
    ];
    let Some((_d, doc)) = open_pdf(&accent_pdf::fixtures::document_of(&objects)) else {
        return;
    };
    let glyphs = doc.page_text(0).unwrap();
    let text: String = glyphs.iter().map(|g| g.ch).collect();
    let boxed = |words: &str| {
        let at = text[..text.find(words).unwrap()].chars().count();
        (glyphs[at..at + words.chars().count()].iter())
            .filter(|g| !g.ch.is_whitespace())
            .map(|g| g.rect)
            .reduce(Rect::union)
            .unwrap()
    };
    let marks = |query| doc.search_marks(0, query, Options::default()).unwrap();
    assert_eq!(marks("done second"), [vec![boxed("done"), boxed("second")]]);
    assert_eq!(marks("second line"), [vec![boxed("second line")]]);
}

#[test]
fn a_word_edge_is_where_the_editors_backslash_b_is() {
    let edge = |a: Option<char>, b: Option<char>| crate::pdf::text::word_edge(a, b);
    assert!(edge(None, Some('x')) && edge(Some('x'), None) && edge(Some('['), Some('x')));
    assert!(!edge(Some('a'), Some('_')) && !edge(Some('f'), Some('é')));
    assert!(!edge(Some('3'), Some('x')) && !edge(Some(' '), Some('.')) && !edge(None, None));
}

#[test]
fn line_groups_end_where_pdfium_ends_a_line() {
    let g = |ch| Glyph {
        ch,
        rect: Rect::ZERO,
        index: 0,
    };
    // A line end, then a word pdfium joined across one with its U+0002 for the hyphen.
    let glyphs: Vec<Glyph> = "ab\r\ncd\u{2}ef".chars().map(g).collect();
    assert_eq!(line_groups(&glyphs), vec![0..4, 4..7, 7..9]);
    assert_eq!(item_offset(&line_groups(&glyphs), 4), (1, 0));
    assert_eq!(line_groups(&[]), Vec::<Range<usize>>::new());
}

#[test]
fn a_double_click_takes_the_word_and_a_triple_click_the_line() {
    // Two lines as pdfium reads them, its line break a zero box at the first one's baseline.
    let line = |text: &str, top: f32| {
        let glyph = |(i, ch)| Glyph {
            ch,
            rect: Rect::from_corners((i as f32 * 5.0, top), (i as f32 * 5.0 + 5.0, top + 10.0)),
            index: 0,
        };
        text.chars().enumerate().map(glyph).collect::<Vec<_>>()
    };
    let mut glyphs = line("an a_b, cd", 0.0);
    let corner = Rect::from_corners((50.0, 8.0), (50.0, 8.0));
    for ch in ['\r', '\n'] {
        glyphs.push(Glyph {
            ch,
            rect: corner,
            index: 0,
        });
    }
    glyphs.extend(line("ef gh", 12.0));
    // The space a page set none of, which pdfium adds with a box of no height on the baseline.
    glyphs[14].rect = Rect::from_corners((70.0, 20.0), (70.0, 20.0));
    let text = |r: Range<usize>| glyphs[r].iter().map(|g| g.ch).collect::<String>();
    // An underscore is part of the word, a comma ends it.
    assert_eq!(text(word_at(&glyphs, 4)), "a_b");
    // Between words, the run of everything that is none.
    assert_eq!(text(word_at(&glyphs, 7)), ", ");
    // A word at the line's end stops there, before the line break.
    assert_eq!(text(word_at(&glyphs, 9)), "cd");
    assert_eq!(text(word_at(&glyphs, 12)), "ef");
    assert_eq!(text(line_at(&glyphs, 3)), "an a_b, cd");
    assert_eq!(text(line_at(&glyphs, 15)), "ef gh");
}

/// A page set as TeX sets one: every word placed by `TJ` with no space between them, three lines,
/// the second ending in a word hyphenated onto the third.
fn tex_pdf() -> Vec<u8> {
    let content = "BT /F1 12 Tf 20 170 Td [(The)-333(quick)-333(brown)-333(fox)] TJ \
                   0 -16 Td [(jumps)-333(over)-333(the)-333(lazy)-333(hy-)] TJ \
                   0 -16 Td [(phenated)-333(dog)] TJ ET";
    super::pdf_of(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R]/Count 1>>".to_string(),
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]\
         /Resources<</Font<</F1 4 0 R>>>>/Contents 5 0 R>>"
            .to_string(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string(),
        format!("<</Length {}>>stream\n{content}\nendstream", content.len()),
    ])
}

/// What a selection of these glyphs quotes.
fn text_of(glyphs: &[Glyph], range: Range<usize>) -> String {
    glyphs[range].iter().map(|g| g.ch).collect()
}

/// On a page TeX set, a link counts lines, and a highlight has a quad a line.
#[test]
fn a_link_on_a_tex_page_counts_lines() {
    let Some((_d, doc)) = open_pdf(&tex_pdf()) else {
        return;
    };
    let glyphs = doc.page_text(0).unwrap();
    let all = text_of(&glyphs, 0..glyphs.len());
    assert!(all.contains("The quick brown fox\r\njumps"), "{all:?}");
    let at = |word: &str| all[..all.find(word).unwrap()].chars().count();
    let sel = |start, end| Selection {
        page: 0,
        start,
        end,
    };
    let brown = selection_link(&glyphs, "tex.pdf", &sel(at("brown"), at("brown") + 5));
    assert_eq!(brown.link, "[[tex.pdf#page=1&selection=0,10,0,15]]");
    assert_eq!(brown.quads.len(), 1);
    // Across the hyphen pdfium joined the word with: two lines, a quad each.
    let joined = selection_link(&glyphs, "tex.pdf", &sel(at("lazy"), at("dog")));
    assert_eq!(joined.link, "[[tex.pdf#page=1&selection=1,15,2,9]]");
    assert_eq!(joined.quads.len(), 2, "{:?}", joined.quads);
    assert!(joined.quads[0].bottom <= joined.quads[1].top + 0.5);
    let (range, quads) = selection_quads(&glyphs, [1, 15, 2, 9]).unwrap();
    assert_eq!(text_of(&glyphs, range), "lazy hy\u{2}phenated ");
    assert!(same_quads(&quads, &joined.quads));
    // A search's marks are a box a line too.
    let marks = doc
        .search_marks(0, "fox jumps", Default::default())
        .unwrap();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].len(), 2, "{marks:?}");
}

/// A link accent wrote while it counted a TeX page's words still lands on the text it quotes, its
/// numbers fitting the page's lines today or not, and a highlight it exported then, a quad a word,
/// still stands for it: the overlay steps aside and a second export writes nothing.
#[test]
fn an_old_link_counted_by_words_still_lands_on_its_text() {
    let Some((_d, mut doc)) = open_pdf(&tex_pdf()) else {
        return;
    };
    let glyphs = doc.page_text(0).unwrap();
    let all = text_of(&glyphs, 0..glyphs.len());
    let at = |word: &str| all[..all.find(word).unwrap()].chars().count();
    let link = |selection, alias: &str| crate::index::PdfLink {
        src_rel_path: "Note.md".to_string(),
        byte_start: 0,
        page: 0,
        selection,
        alias: Some(alias.to_string()),
    };
    // What `selection_link` wrote before 2026-12-23: `quick` was the page's third run (`The`, the
    // space pdfium adds, `quick`), which today is the third line's first five glyphs; `brown` and
    // the hyphenated pair counted past the page's three lines.
    let word = |left, top, right, bottom| Rect {
        left,
        top,
        right,
        bottom,
    };
    let links = [
        link([2, 0, 2, 5], "quick"),
        link([4, 0, 4, 5], "brown"),
        link([14, 0, 17, 8], "lazy hy\u{2}phenated"),
    ];
    let old_quads = vec![
        word(104.01, 34.66, 125.35, 48.69),
        word(129.34, 46.0, 129.34, 46.0),
        word(129.34, 34.66, 146.01, 48.69),
        word(20.0, 50.66, 70.04, 64.69),
    ];
    let mut cache = std::collections::HashMap::new();
    let found = highlight_quads(&doc, &mut cache, &links);
    let landed: Vec<usize> = found[&0].iter().map(|(_, i)| *i).collect();
    assert_eq!(landed, [0, 1, 2], "{found:?}");
    let today = |word: &str, len| {
        let (start, end) = (at(word), at(word) + len);
        selection_link(
            &glyphs,
            "",
            &Selection {
                page: 0,
                start,
                end,
            },
        )
        .quads
    };
    let quads = |i: usize| &found[&0][i].0;
    assert!(same_quads(quads(0), &today("quick", 5)), "{:?}", quads(0));
    assert!(same_quads(quads(1), &today("brown", 5)), "{:?}", quads(1));
    assert!(same_quads(quads(2), &old_quads), "{:?}", quads(2));

    let exported = Highlight {
        page: 0,
        quads: old_quads,
        color: [255, 255, 0, 255],
        contents: None,
    };
    doc.add_highlights(std::slice::from_ref(&exported)).unwrap();
    let after = highlight_quads(&doc, &mut cache, &links);
    let landed: Vec<usize> = after[&0].iter().map(|(_, i)| *i).collect();
    assert_eq!(
        landed,
        [0, 1],
        "the exported one is in the page's own pixels"
    );
    let again = Highlight {
        quads: quads(2).clone(),
        ..exported
    };
    doc.add_highlights(&[again]).unwrap();
    assert_eq!(
        doc.highlights_on(0).unwrap().len(),
        1,
        "no second annotation"
    );
}

/// Following that link selects the text it quotes, where its numbers alone pick the third line's
/// first five glyphs: it lands by the rule its highlight lands by.
#[test]
fn an_old_link_counted_by_words_is_followed_to_its_text() {
    let Some((_d, doc)) = open_pdf(&tex_pdf()) else {
        return;
    };
    let glyphs = doc.page_text(0).unwrap();
    let all = text_of(&glyphs, 0..glyphs.len());
    let quick = all[..all.find("quick").unwrap()].chars().count();
    let (range, _) = locate(&glyphs, [2, 0, 2, 5], Some("quick")).unwrap();
    assert_eq!(range, quick..quick + 5);
    let (numbered, _) = locate(&glyphs, [2, 0, 2, 5], None).unwrap();
    assert_ne!(numbered, range, "the numbers alone fit the page elsewhere");
}
