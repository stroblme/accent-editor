//! Which pages a file read again shows otherwise, one kind of change at a time.

use std::sync::Arc;

use accent_pdf::{Object, Pdf, Ref, Stream, Update};

use super::*;

/// Three pages under one node that gives them a box and, to the first, its resources: the first
/// with a square of its own appearance, the second, saying `second`, with a link to the third, the
/// first two sharing a font and the third with one of its own.
fn three_pages(second: &str) -> Vec<u8> {
    let content = |text: &str| {
        let s = format!("BT /F1 12 Tf 20 50 Td ({text}) Tj ET");
        format!("<</Length {}>>stream\n{s}\nendstream", s.len())
    };
    pdf_of(&[
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        "<</Type/Pages/Kids[3 0 R 6 0 R 9 0 R]/Count 3/MediaBox[0 0 200 100]/Resources 13 0 R>>"
            .to_string(),
        "<</Type/Page/Parent 2 0 R/Contents 5 0 R/Annots[11 0 R]>>".to_string(),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string(),
        content("one"),
        "<</Type/Page/Parent 2 0 R/Contents 7 0 R/Resources<</Font<</F1 4 0 R>>>>/Annots[14 0 R]>>"
            .to_string(),
        content(second),
        content("three"),
        "<</Type/Page/Parent 2 0 R/Contents 8 0 R/Resources<</Font<</F1 10 0 R>>>>>>".to_string(),
        "<</Type/Font/Subtype/Type1/BaseFont/Courier>>".to_string(),
        "<</Type/Annot/Subtype/Square/Rect[10 10 60 40]/C[1 0 0]/AP<</N 12 0 R>>/P 3 0 R>>"
            .to_string(),
        "<</Type/XObject/Subtype/Form/BBox[0 0 50 30]/Length 13>>stream\n0 0 50 30 re S\nendstream"
            .to_string(),
        "<</Font<</F1 4 0 R>>>>".to_string(),
        "<</Type/Annot/Subtype/Link/Rect[10 10 60 40]/Dest[9 0 R/XYZ 0 100 0]/P 6 0 R>>"
            .to_string(),
    ])
}

fn r(num: u32) -> Ref {
    Ref { num, generation: 0 }
}

/// What [`PdfDoc::changed_pages`] says of `base` with what `edit` writes appended to it.
fn changed(base: &[u8], edit: impl FnOnce(&Pdf, &mut Update)) -> Option<Vec<usize>> {
    let now = doc_of(updated(base, edit)).unwrap();
    now.changed_pages(&doc_of(base.to_vec()).unwrap())
}

/// `base` with what `edit` writes appended to it.
fn updated(base: &[u8], edit: impl FnOnce(&Pdf, &mut Update)) -> Vec<u8> {
    let pdf = Pdf::open(Arc::new(base.to_vec())).unwrap();
    let mut update = Update::new(&pdf);
    edit(&pdf, &mut update);
    [base, &update.section()].concat()
}

/// Object `num` written again with `key` set to `value`.
fn set(pdf: &Pdf, update: &mut Update, num: u32, key: &[u8], value: Object) {
    let mut object = pdf.get(r(num)).unwrap();
    match &mut object {
        Object::Dict(d) => d.set(key, value),
        Object::Stream(s) => s.dict.set(key, value),
        _ => panic!("object {num} has no dictionary"),
    }
    update.set(r(num), object);
}

/// Object `num`, a stream, written again with other data.
fn restream(pdf: &Pdf, update: &mut Update, num: u32, raw: &[u8]) {
    let Object::Stream(s) = pdf.get(r(num)).unwrap() else {
        panic!("object {num} is no stream");
    };
    let raw = raw.to_vec();
    update.set(r(num), Object::Stream(Stream { raw, ..s }));
}

#[test]
fn a_file_read_again_names_the_pages_its_update_changed() {
    if !available() {
        return eprintln!("skipping: no libpdfium");
    }
    let base = three_pages("two");
    let name = |n: &[u8]| Object::Name(n.to_vec());
    let box_of = |w: f32| Object::Array([0.0, 0.0, w, 100.0].map(cos_real).to_vec());
    let annot_added = changed(&base, |pdf, u| {
        let square = pdf.get(r(11)).unwrap();
        let added = u.add(square);
        set(
            pdf,
            u,
            6,
            b"Annots",
            Object::Array(vec![Object::Ref(r(14)), Object::Ref(added)]),
        );
    });
    assert_eq!(annot_added, Some(vec![1]), "an annotation added");
    let edited = |pdf: &Pdf, u: &mut Update| set(pdf, u, 11, b"C", box_of(1.0));
    assert_eq!(
        changed(&base, edited),
        Some(vec![0]),
        "an annotation edited"
    );
    let removed = |pdf: &Pdf, u: &mut Update| set(pdf, u, 3, b"Annots", Object::Array(vec![]));
    assert_eq!(
        changed(&base, removed),
        Some(vec![0]),
        "an annotation removed"
    );
    let appearance = |pdf: &Pdf, u: &mut Update| restream(pdf, u, 12, b"0 0 50 30 re f");
    assert_eq!(
        changed(&base, appearance),
        Some(vec![0]),
        "an appearance alone"
    );
    let content = |pdf: &Pdf, u: &mut Update| restream(pdf, u, 8, b"BT ET");
    assert_eq!(changed(&base, content), Some(vec![2]), "a content stream");
    let font = |pdf: &Pdf, u: &mut Update| set(pdf, u, 4, b"BaseFont", name(b"Times-Roman"));
    assert_eq!(
        changed(&base, font),
        Some(vec![0, 1]),
        "a font two pages share"
    );
    let inherited = |pdf: &Pdf, u: &mut Update| set(pdf, u, 13, b"ExtGState", Object::Null);
    assert_eq!(
        changed(&base, inherited),
        Some(vec![0]),
        "resources a page inherits"
    );
    // The link on the second page names the third, which is no change of the second.
    let own_box = |pdf: &Pdf, u: &mut Update| set(pdf, u, 9, b"CropBox", box_of(150.0));
    assert_eq!(changed(&base, own_box), Some(vec![2]), "a page's own box");
    let node_box = |pdf: &Pdf, u: &mut Update| set(pdf, u, 2, b"MediaBox", box_of(150.0));
    assert_eq!(changed(&base, node_box), None, "a box the page tree gives");
    let optional = |pdf: &Pdf, u: &mut Update| {
        set(pdf, u, 1, b"OCProperties", Object::Dict(Default::default()))
    };
    assert_eq!(changed(&base, optional), None, "optional content");
    let fewer = |pdf: &Pdf, u: &mut Update| {
        set(
            pdf,
            u,
            2,
            b"Kids",
            Object::Array(vec![Object::Ref(r(3)), Object::Ref(r(6))]),
        );
        set(pdf, u, 2, b"Count", Object::Int(2));
    };
    assert_eq!(changed(&base, fewer), None, "a page taken out");
    assert_eq!(changed(&base, |_, _| {}), Some(vec![]), "nothing");

    // A second save of a session writes its one section again with more in it, and a file
    // written anew moves every object: what they hold says which pages changed all the same.
    let edited_too = |pdf: &Pdf, u: &mut Update| {
        edited(pdf, u);
        content(pdf, u);
    };
    let (first, second) = (updated(&base, edited), updated(&base, edited_too));
    let again = doc_of(second)
        .unwrap()
        .changed_pages(&doc_of(first).unwrap());
    assert_eq!(again, Some(vec![2]), "a session's section written again");
    let anew = doc_of(three_pages("the second page")).unwrap();
    assert_eq!(
        anew.changed_pages(&doc_of(base.clone()).unwrap()),
        Some(vec![1]),
        "a file written anew"
    );
    // Strokes the tab had not saved are in neither file.
    let mut drawn = doc_of(base.clone()).unwrap();
    let red = InkStyle {
        width: 2.0,
        rgba: [255, 0, 0, 255],
        multiply: false,
    };
    drawn
        .add_ink(1, &[(20.0, 20.0), (60.0, 40.0)], red, 1.0)
        .unwrap();
    assert_eq!(
        doc_of(base).unwrap().changed_pages(&drawn),
        None,
        "strokes not saved"
    );
}

fn cos_real(v: f32) -> Object {
    Object::Real(f64::from(v))
}
