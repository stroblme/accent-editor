//! What the `explore` tool answers.

use serde_json::{Value, json};

use super::{Client, Scratch};

/// Explore ranks linked notes, returns whole cards for explicit paths, and respects its budget.
#[test]
fn explore_ranks_by_links_and_answers_a_path_with_its_card() {
    let scratch = Scratch::new("explore");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    write("plain.md", "quince\n").unwrap();
    write("x.md", "quince [[linked]]\n").unwrap();
    write("y.md", "quince [[linked]]\n").unwrap();
    let long = "a longer note that says more about other things than fruit ".repeat(4);
    write("linked.md", &format!("{long}quince\n")).unwrap();
    let big: String = (1..=900).map(|n| format!("quince line {n}\n")).collect();
    write("big.md", &big).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let (said, error) = c.call("explore", json!({"query": "quince"}));
    assert!(!error, "{said:?}");
    let at = |rel: &str| said[0].find(&format!("### `{rel}`"));
    assert!(
        at("linked.md").unwrap() < at("plain.md").unwrap(),
        "{}",
        said[0]
    );

    let (said, _) = c.call("explore", json!({"query": "a.md"}));
    let card = &said[0];
    for row in [
        "### `a.md` — Title (4 lines)",
        "Outline:\n  1  # Title\n  3  ## Part\n",
        "Links out:\n  4 → `b.md`\n",
        "Backlinks:\n  `b.md`:2  see [[a#Part]]\n",
        "1\t# Title\n2\tintro\n3\t## Part\n4\tbody about kumquat [[b]]\n",
    ] {
        assert!(card.contains(row), "{row:?} not in {card}");
    }

    // A path alone comes whole where the most an answer takes holds it, else says where it stops.
    let (said, _) = c.call("explore", json!({"query": "big.md"}));
    assert!(said[0].len() > 16_000, "{} chars", said[0].len());
    assert!(
        said[0].contains("\n900\tquince line 900\n```"),
        "{}",
        said[0]
    );
    let (said, _) = c.call("explore", json!({"query": "big.md", "max_chars": 4000}));
    assert!(said[0].len() <= 4000, "{} chars", said[0].len());
    let last = said[0].split("... (cut at line ").nth(1).unwrap();
    let (last, rest) = last.split_once(' ').unwrap();
    assert!(rest.starts_with("of 900: read_note `big.md`"), "{rest}");
    assert!(
        said[0].contains(&format!("\n{last}\tquince line {last}\n...")),
        "{last}"
    );
    c.close();
}

/// A phrase in double quotes is one text: a file holding it comes before the declarations of a word
/// of it, which that word bare finds still. One no shown file holds is read as its words.
#[test]
fn explore_reads_a_quoted_phrase_as_one_text() {
    let scratch = Scratch::new("phrase");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    write("keep.rs", "pub struct Keep;\nfn row(k: &Keep) {}\n").unwrap();
    write("ui.rs", "fn ui() {\n    title(\"Keep Awake\");\n}\n").unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut explore = |query: &str| c.call("explore", json!({"query": query})).0.remove(0);

    let named = "- `Keep` struct (keep.rs:1)";
    for query in ["\"Keep Awake\"", "the \"keep  awake\" row"] {
        let said = explore(query);
        let first = said.split("### ").nth(1).unwrap_or_default();
        assert!(first.starts_with("`ui.rs`"), "{query}: {said}");
        assert!(first.contains("2\t    title(\"Keep Awake\");"), "{said}");
        assert!(!said.contains(named), "{query}: {said}");
    }
    for query in ["Keep", "Keep \"Keep Awake\""] {
        let said = explore(query);
        assert!(said.contains(named), "{query}: {said}");
    }
    assert!(explore("\"Keep nowhere\"").contains("### `keep.rs`"));
    // A file outside, which a symlink brings in, holds this one, and that goes unsaid.
    let said = explore("\"secret kumquat\"");
    assert!(
        said.contains("### `a.md`") && !said.contains("link/"),
        "{said}"
    );
    c.close();
}

#[test]
fn explore_notebook_lines_match_searchable_cell_sources() {
    let scratch = Scratch::new("notebook-explore");
    std::fs::write(
        scratch.dir.join("vault/analysis.ipynb"),
        r#"{"nbformat":4,"cells":[{"cell_type":"markdown","source":["alpha\n"]},{"cell_type":"code","source":["needle line\n"],"outputs":[{"text":"hidden output"}]}],"metadata":{"name":"hidden metadata"}}"#,
    )
    .unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let (hits, error) = c.call("search_notes", json!({"query": "needle"}));
    assert!(!error, "{hits:?}");
    let hits: Value = serde_json::from_str(&hits[0]).unwrap();
    assert_eq!(hits[0]["path"], "analysis.ipynb");
    assert_eq!(hits[0]["line"], 3);

    for query in ["needle", "analysis.ipynb"] {
        let (said, error) = c.call("explore", json!({"query": query}));
        assert!(!error, "{said:?}");
        assert!(said[0].contains("3\tneedle line"), "{}", said[0]);
        assert!(!said[0].contains("hidden output"), "{}", said[0]);
        assert!(!said[0].contains("hidden metadata"), "{}", said[0]);
    }
    for args in [
        json!({"path": "analysis.ipynb"}),
        json!({"path": "analysis.ipynb", "view": "sources"}),
    ] {
        let (source, error) = c.call("read_note", args);
        assert!(!error, "{source:?}");
        let head: Value = serde_json::from_str(&source[0]).unwrap();
        assert_eq!(head["view"], "sources");
        assert!(head.get("etag").is_none(), "{head}");
        assert_eq!(source[1], "alpha\n\nneedle line\n");
        let (said, error) = c.call(
            "write_note",
            json!({"path": "analysis.ipynb", "content": source[1]}),
        );
        assert!(error && said[0].contains("pass the etag"), "{said:?}");
    }
    let (raw, error) = c.call(
        "read_note",
        json!({"path": "analysis.ipynb", "view": "raw"}),
    );
    assert!(!error, "{raw:?}");
    let head: Value = serde_json::from_str(&raw[0]).unwrap();
    assert!(head["etag"].is_string());
    assert!(raw[1].contains("hidden output"), "{}", raw[1]);
    let (_, error) = c.call(
        "write_note",
        json!({"path": "analysis.ipynb", "content": raw[1], "etag": head["etag"]}),
    );
    assert!(!error);
    c.close();
}

/// Explore shows named declarations, callers, callees, test reachability, paths, and file outlines.
/// By name a call is one in the declaration's language, a variable of its name none, and a type
/// is referenced and implemented.
#[test]
fn explore_follows_code_by_name() {
    let scratch = Scratch::new("code");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    write(
        "lib.rs",
        "pub struct Index;\n\nimpl Index {\n    /// Finds the links.\n    pub fn backlinks(&self) -> \
         usize {\n        helper()\n    }\n}\n\nfn helper() -> usize {\n    1\n}\n\n\
         #[cfg(test)]\nmod tests {\n    #[test]\n    fn counts() {\n        \
         assert_eq!(super::Index.backlinks(), 1);\n    }\n}\n",
    )
    .unwrap();
    write(
        "use.rs",
        "fn caller(ix: &Index) -> usize {\n    ix.backlinks()\n}\n\nfn other() -> usize {\n    \
         let helper = 2;\n    helper\n}\n\npub trait Counts {}\nimpl Counts for Index {}\n",
    )
    .unwrap();
    write("Use.kt", "fun use(): Int = helper()\n").unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let (said, error) = c.call("explore", json!({"query": "Index::backlinks helper"}));
    assert!(!error, "{said:?}");
    for row in [
        "- `Index::backlinks` method (lib.rs:5) — 2 calls in 2 files; tested by `counts` \
         (lib.rs)\n  lib.rs:18 (counts) assert_eq!(super::Index.backlinks(), 1);\n  use.rs:2 \
         (caller) ix.backlinks()\n  calls `helper`\n",
        "- `helper` fn (lib.rs:10) — 1 call; tested via `backlinks` (lib.rs)\n  lib.rs:6 \
         (Index::backlinks) helper()\n",
        "**Call paths**\n- `Index::backlinks` → `helper`",
        "4\t    /// Finds the links.\n5\t    pub fn backlinks(&self) -> usize {",
    ] {
        assert!(said[0].contains(row), "{row:?} not in {}", said[0]);
    }

    let (said, _) = c.call("explore", json!({"query": "Counts"}));
    let row = "- `Counts` trait (use.rs:10) — no references found; no tests found within 3 caller \
               hops\n  subtypes `Index` (use.rs:11)\n";
    assert!(said[0].contains(row), "{}", said[0]);
    let (said, _) = c.call("explore", json!({"query": "Index::nothing"}));
    assert!(
        said[0].contains("Nothing is declared as `Index::nothing`."),
        "{}",
        said[0]
    );

    let (said, _) = c.call("explore", json!({"query": "lib.rs"}));
    assert!(
        said[0].contains(
            "Outline:\n  1  struct Index\n  5  method Index::backlinks\n  10  fn helper\n  \
             15  mod tests\n  17  fn counts\n"
        ),
        "{}",
        said[0]
    );
    c.close();
}

/// A name a string puts in is used there, and a call whose receiver is another type's, or nothing
/// tells, is not named as one of the vault's.
#[test]
fn explore_reads_calls_and_uses_by_what_stands_around_them() {
    let scratch = Scratch::new("around");
    std::fs::write(
        scratch.dir.join("vault/lib.rs"),
        "const EDITION: u32 = 6;\n\nfn key(id: &str) -> String {\n    // {EDITION}\n    \
         format!(\"{EDITION}/{id}\")\n}\n\nstruct Shelf;\n\nimpl Shelf {\n    fn len(&self) -> usize \
         {\n        1\n    }\n    fn get(&self) -> usize {\n        2\n    }\n}\n\nfn matches() {}\n\n\
         fn weigh(book: &str, shelf: &Shelf) -> bool {\n    let n = book.len() + pick().len();\n    \
         matches!(n + shelf.get(), 1)\n}\n\nfn pick() -> String {\n    key(\"\")\n}\n",
    )
    .unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);
    let answer = said("EDITION");
    let row = "— 1 reference; no tests found within 3 caller hops\n  lib.rs:5 (key) \
               format!(\"{EDITION}/{id}\")\n";
    assert!(answer.contains(row), "{answer}");
    let answer = said("weigh");
    assert!(answer.contains("  calls `pick`, `get`\n"), "{answer}");
    c.close();
}

/// A name is found as an enum's constant, a module or a file by its own name or the tail of its
/// path, and what names nothing is said to.
#[test]
fn explore_finds_constants_modules_and_files_by_name() {
    let scratch = Scratch::new("names");
    let write = |rel: &str, text: &str| {
        let path = scratch.dir.join("vault").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "core/src/lib.rs",
        "pub enum Event {\n    /// A file is new.\n    #[allow(unused)]\n    Changed(String),\n    \
         Gone { rel: String },\n}\n\npub struct Web;\n",
    );
    write("core/src/org/page.rs", "pub fn render() {}\n");
    write("core/src/web.rs", "pub fn draw() {}\n");
    write("app/src/refs/web.rs", "pub fn lookup_doi() {}\n");
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);

    let answer = said("Event::Changed Event::Gone Event::Moved");
    for row in [
        "- `Event::Changed` variant (core/src/lib.rs:4)",
        "- `Event::Gone` variant (core/src/lib.rs:5)",
        "Nothing is declared as `Event::Moved`.",
    ] {
        assert!(answer.contains(row), "{row:?} not in {answer}");
    }
    assert!(said("org::page").contains("### `core/src/org/page.rs`"));
    assert!(said("refs/web.rs").contains("### `app/src/refs/web.rs`"));
    // A path is in the case of what it names, and an org keyword is no tag.
    let answer = said("core::web");
    assert!(answer.contains("### `core/src/web.rs`"), "{answer}");
    assert!(!answer.contains("`Web`"), "{answer}");
    assert!(said("how is #+lookup_doi read").contains("### `app/src/refs/web.rs`"));
    // The one nearest the other words, the rest named.
    let answer = said("web.rs lookup_doi");
    assert!(
        answer.contains("`web.rs` is also `core/src/web.rs`."),
        "{answer}"
    );
    let first = answer.lines().find(|l| l.starts_with("### "));
    assert_eq!(first, Some("### `app/src/refs/web.rs` (1 lines)"));
    let answer = said("missing.rs other_name");
    assert!(
        answer.contains("No file is called `missing.rs`."),
        "{answer}"
    );
    assert!(
        answer.contains("Nothing is declared as `other_name`."),
        "{answer}"
    );
    c.close();
}

/// A name nothing declares is said to be the field, the text or the line of a macro it is, and one
/// that is nowhere is not.
#[test]
fn explore_says_where_a_name_nothing_declares_is_written() {
    let scratch = Scratch::new("written");
    std::fs::write(
        scratch.dir.join("vault/lib.rs"),
        "pub struct App {\n    /// The copies.\n    pub(crate) fetching: u8,\n}\n\nimpl App {\n    \
         fn go(&self) -> u8 {\n        let App { fetching: n } = self;\n        *n\n    }\n}\n\n\
         methods! {\n    find_all(query: str);\n}\n\nfn drill() {\n    \
         std::env::var(\"APP_DRILL\");\n}\n",
    )
    .unwrap();
    let other = "struct Shelf;\n\nimpl Shelf {\n    fn restock(&self) {}\n}\n";
    std::fs::write(scratch.dir.join("vault/shelf.rs"), other).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    for (query, is) in [
        (
            "App::fetching",
            "`App::fetching` is a field of `App` at lib.rs:3.\n",
        ),
        (
            "App::find_all",
            "`App::find_all` is no declaration, and is written at lib.rs:14.\n",
        ),
        (
            "APP_DRILL",
            "`APP_DRILL` is no declaration, and is written at lib.rs:18.\n",
        ),
        ("App::copies", "Nothing is declared as `App::copies`.\n"),
    ] {
        let said = c.call("explore", json!({ "query": query })).0.remove(0);
        assert!(said.contains(is), "{is:?} not in {said}");
        assert!(said.contains("### `lib.rs`"), "{said}");
    }
    // A method its type does not have is answered with those that have its name.
    let said = c.call("explore", json!({"query": "App::restock"}));
    let answer = &said.0[0];
    for is in [
        "Nothing is declared as `App::restock`.\n",
        "- `Shelf::restock` method (shelf.rs:4)",
    ] {
        assert!(answer.contains(is), "{is:?} not in {answer}");
    }
    c.close();
}

/// A note whose title is the question comes before one whose title holds a word of it.
#[test]
fn explore_shows_the_note_of_the_title_first() {
    let scratch = Scratch::new("title");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    let body = "slides on a cryostat and its capacity\n\n";
    write(
        "b.md",
        &format!("# Slides Cryostat Capacity\n{}", "other text\n".repeat(400)),
    )
    .unwrap();
    for i in 0..60 {
        write(
            &format!("n{i}.md"),
            &format!("# Cryostat {i}\n{}", body.repeat(9)),
        )
        .unwrap();
    }
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let said = c
        .call("explore", json!({"query": "slides cryostat capacity"}))
        .0
        .remove(0);
    let first = said.lines().find(|l| l.starts_with("### "));
    assert!(first.is_some_and(|l| l.starts_with("### `b.md`")), "{said}");
    c.close();
}

/// A question in plain words leads to the declaration whose name, file and doc comment hold the most
/// of it together, not to those one common word names, and to a test or a drill only where it asks
/// for one.
#[test]
fn explore_weighs_what_a_declaration_holds_of_the_question() {
    let scratch = Scratch::new("weigh");
    let write = |rel: &str, text: &str| {
        let path = scratch.dir.join("vault").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "clipboard.rs",
        "pub const HTML: &str = \"text/html\";\npub struct Preview;\n",
    );
    write(
        "style.rs",
        "/// What a run of raw HTML in a note shows in the preview.\n#[inline]\nfn classify() {}\n",
    );
    write(
        "book.rs",
        "/// The first render of an ebook.\npub fn put() {}\n",
    );
    write(
        "bench/time.rs",
        "/// How long an ebook's first render takes,\n/// a large one's.\nfn time() {}\n",
    );
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);
    for (query, first) in [
        (
            "Where is a note's raw HTML shown in the preview?",
            "style.rs",
        ),
        (
            "How long does a large ebook's first rendering take?",
            "book.rs",
        ),
        (
            "Which drill times a large ebook's first render?",
            "bench/time.rs",
        ),
    ] {
        let answer = said(query);
        let card = answer.lines().find(|l| l.starts_with("### "));
        let is = format!("### `{first}`");
        assert!(card.is_some_and(|l| l.starts_with(&is)), "{answer}");
        assert!(!answer.contains("- `HTML` const"), "{answer}");
    }
    c.close();
}

/// An answer that has shown what the question is about ends there: a file holding little of it is
/// pointed at.
#[test]
fn explore_points_at_what_holds_little_of_the_question() {
    let scratch = Scratch::new("little");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    write("kiln.md", "the glaze runs at cone nine\n").unwrap();
    write("cone.md", "a traffic cone\n").unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let said = c
        .call("explore", json!({"query": "glaze of a kiln at cone nine"}))
        .0
        .remove(0);
    assert!(said.contains("### `kiln.md`"), "{said}");
    assert!(!said.contains("### `cone.md`"), "{said}");
    assert!(said.contains("- `cone.md`"), "{said}");
    c.close();
}

/// Of several declarations of a name, a use is the one's that its path, its receiver's type or
/// the imports of its file say, and one that nothing says is counted apart; a test reached by the
/// name alone is not claimed.
#[test]
fn explore_tells_namesakes_apart() {
    let scratch = Scratch::new("namesakes");
    let write = |rel: &str, text: &str| {
        let path = scratch.dir.join("vault/src").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "leaf.rs",
        "pub struct Leaf;\n\nimpl Leaf {\n    pub fn turn(&self) {}\n}\n\npub fn install() {}\n",
    );
    write(
        "tree.rs",
        "pub struct Tree;\n\nimpl Tree {\n    pub fn turn(&self) {}\n}\n\npub fn install() {}\n",
    );
    write(
        "use.rs",
        "use crate::{leaf::Leaf, tree::Tree};\n\nfn typed(leaf: &Leaf, tree: &Tree) {\n    \
         leaf.turn();\n    tree.turn();\n}\n\nfn made() {\n    let l = Leaf::new();\n    \
         l.turn();\n}\n\nfn unsure() {\n    pick().turn();\n}\n",
    );
    write(
        "setup.rs",
        "use crate::leaf::install;\n\nfn setup() {\n    install();\n}\n",
    );
    write(
        "tests.rs",
        "use crate::tree::install;\n\n#[test]\nfn grows() {\n    install();\n}\n",
    );
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let (said, _) = c.call("explore", json!({"query": "Leaf::turn"}));
    let row = "- `Leaf::turn` method (src/leaf.rs:4) — 2 calls; 1 more by the name alone; 2 \
               declarations share it\n  src/use.rs:4 (typed) leaf.turn();\n  src/use.rs:10 (made) \
               l.turn();\n  maybe src/use.rs:14 (unsure) pick().turn();\n";
    assert!(said[0].contains(row), "{}", said[0]);
    let (said, _) = c.call("explore", json!({"query": "install"}));
    for row in [
        "- `install` fn (src/leaf.rs:7) — 1 call; no tests found within 3 caller hops\n  \
         src/setup.rs:4 (setup) install();\n",
        "- `install` fn (src/tree.rs:7) — 1 call; tested by `grows` (src/tests.rs)\n",
    ] {
        assert!(said[0].contains(row), "{row:?} not in {}", said[0]);
    }
    c.close();
}

/// Of a name's declarations those nearest the question's other names are followed and the rest
/// named, a keyword before a name says its kind, and a capitalised word of a longer question that
/// is a declaration's name too does not outrank the file holding the other words.
#[test]
fn explore_takes_the_declaration_the_question_is_about() {
    let scratch = Scratch::new("about");
    let write = |rel: &str, text: &str| {
        let path = scratch.dir.join("vault").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    for rel in ["a.rs", "b.rs", "c.rs"] {
        write(
            rel,
            "pub struct Placed;\npub struct Open;\npub struct Form;\n",
        );
    }
    write(
        "draw/src/fit.rs",
        "pub struct Placed;\n\npub fn port_place() {}\n\npub fn form() {}\n",
    );
    write(
        "term/links.rs",
        "// The context menu on an address: open the link, or copy it.\nfn menu() {}\n",
    );
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);

    let answer = said("Placed port_place");
    let first = answer.lines().find(|l| l.starts_with("- `"));
    let of = "- `Placed` struct (draw/src/fit.rs:1)";
    assert!(first.is_some_and(|l| l.starts_with(of)), "{answer}");
    assert!(
        answer.contains("`Placed` is also declared at a.rs:1, b.rs:1, c.rs:1.\n"),
        "{answer}"
    );
    let answer = said("fn form inside a content stream");
    assert!(
        answer.contains("- `form` fn (draw/src/fit.rs:5)"),
        "{answer}"
    );
    assert!(!answer.contains("`Form` struct"), "{answer}");
    let answer = said("context menu Open link copy address");
    let first = answer.lines().find(|l| l.starts_with("### "));
    assert_eq!(first, Some("### `term/links.rs` (2 lines)"), "{answer}");
    c.close();
}

/// A question about the uses of a name, or of a name alone, lists every one the answer has room
/// for, and any other the first few.
#[test]
fn explore_lists_the_callers_asked_for() {
    let scratch = Scratch::new("callers");
    let calls: String = (0..9)
        .map(|i| format!("fn user_{i}() {{\n    settle();\n}}\n"))
        .collect();
    let text = format!("{calls}fn settle() {{}}\nfn other_name() {{}}\n");
    std::fs::write(scratch.dir.join("vault/lib.rs"), text).unwrap();
    std::fs::create_dir(scratch.dir.join("vault/shelf")).unwrap();
    let last = "fn last() {\n    settle();\n}\n";
    std::fs::write(scratch.dir.join("vault/shelf/index.rs"), last).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    for query in ["who calls settle", "Callers of settle", "settle"] {
        let said = c.call("explore", json!({ "query": query })).0.remove(0);
        for i in 0..9 {
            let row = format!("  lib.rs:{} (user_{i}) settle();\n", 3 * i + 2);
            assert!(said.contains(&row), "{row:?} not in {said}");
        }
    }
    // The first few are those nearest the question's other words.
    let said = c.call("explore", json!({"query": "does `settle` keep the index"}));
    let rows = "hops\n  shelf/index.rs:2 (last) settle();\n  lib.rs:2 (user_0) settle();\n  lib.rs:5 \
                (user_1) settle();\n  +7 more in `lib.rs`\n";
    assert!(said.0[0].contains(rows), "{said:?}");
    c.close();
}

/// A path beside words asks them of that file first: its declarations of those names stand whole,
/// however long. A long note shows its best passage before a weaker one above it.
#[test]
fn explore_asks_the_words_of_the_file_named_first() {
    let scratch = Scratch::new("path-words");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    let body = |n: usize| "    step();\n".repeat(n);
    let filler: String = (0..40)
        .map(|i| format!("fn filler_{i}() {{\n{}}}\n\n", body(20)))
        .collect();
    let long = |name: &str| format!("fn {name}() {{\n{}}} // end of {name}\n\n", body(90));
    let model = format!("{filler}{}{}", long("refresh"), long("open"));
    write("model.rs", &model).unwrap();
    write("other.rs", "fn open_refresh() {}\n\nfn indexing() {}\n").unwrap();
    let words = "sample ".repeat(80);
    let section = |of: &str| format!("{words}\n").repeat(45) + of + "\n";
    let note = format!(
        "# Weak\n{}# Best\n{}",
        section("the kiln and the glaze").repeat(6),
        section("a glaze runs in the kiln at cone nine")
    );
    write("note.md", &note).unwrap();
    let rules: String = (0..60)
        .map(|i| format!("a rule {i} of gestures\n"))
        .collect();
    let screen = "The start screen has a kiln in its table.\n\n".repeat(40);
    let rules = format!("# Rules\n\n## Gestures\n{rules}\n## Kiln and screen\n{screen}");
    write("rules.md", &rules).unwrap();
    let long = format!("# Long\n\n## Preview\n{}", "It scrolls.\n\n".repeat(900));
    let long = format!("{long}\n## Other\nWhy the preview fires the kiln at cone nine.\n");
    write("long.md", &long).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);
    let answer = said("model.rs open the refresh while indexing");
    let first = answer.lines().find(|l| l.starts_with("### "));
    assert!(
        first.is_some_and(|l| l.starts_with("### `model.rs`")),
        "{answer}"
    );
    let whole = answer.lines().filter(|l| l.ends_with("    step();"));
    assert!(whole.count() >= 180, "{answer}");
    assert!(!answer.contains("Blast radius"), "{answer}");
    let answer = said("where does glaze run in a kiln at cone nine");
    assert!(
        answer.contains("\ta glaze runs in the kiln at cone nine\n"),
        "{answer}"
    );
    // The sections it names come whole, however little of the question each holds.
    let answer = said("rules.md start screen kiln gestures table");
    let rows: Vec<&str> = answer.lines().filter(|l| l.contains("a rule")).collect();
    assert_eq!(rows.len(), 60, "{answer}");
    assert!(answer.contains("\n4\ta rule 0 of gestures\n"), "{answer}");
    // A sentence has such words by the way, and its best passage comes before their sections.
    let answer = said("long.md why does the preview fire the kiln at cone nine");
    assert!(answer.contains("\tWhy the preview fires"), "{answer}");
    c.close();
}

/// Use `build-aux/fake-lsp.py` to test precise language-server callers and a trait's
/// implementations, and fallback when a server is unavailable, still loading or answers nothing.
#[test]
fn explore_asks_the_language_server_when_precise() {
    let scratch = Scratch::new("precise");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join(rel), text).unwrap();
    write(
        "vault/lib.rs",
        "pub struct Index;\n\nimpl Index {\n    pub fn backlinks(&self) -> usize {\n        \
         helper()\n    }\n}\n\nfn helper() -> usize {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    \
         #[test]\n    fn counts() {\n        assert_eq!(super::Index.backlinks(), 1);\n    }\n}\n",
    );
    write(
        "vault/other.rs",
        "pub struct Other;\n\nimpl Other {\n    pub fn backlinks(&self) -> usize {\n        0\n    \
         }\n}\n\nfn caller(o: &Other) -> usize {\n    o.backlinks()\n}\n",
    );
    write(
        "vault/tool.py",
        "def tally():\n    return 0\n\ndef use():\n    return tally()\n",
    );
    write(
        "vault/shape.rs",
        "pub trait Shape {}\n\npub struct Circle;\n\nimpl Shape for Circle {}\n\n\
         pub trait Round: Shape {}\n\npub trait Area {}\n\nimpl Area for Circle {}\n",
    );
    // 0-based lines: `backlinks` is called by `counts` and calls `helper`; `Shape` is implemented
    // for `Circle`, and the server says nothing implements `Area`.
    write(
        "calls.json",
        r#"{"lib.rs:3": {"incoming": [["lib.rs", 15, "counts", [16]]],
                         "outgoing": [["lib.rs", 8, "helper", [4]]]},
            "lib.rs:8": {"incoming": [["lib.rs", 3, "backlinks", [4]]]},
            "lib.rs:15": {"outgoing": [["lib.rs", 3, "backlinks", [16]]]},
            "shape.rs:0": {"implementations": [["shape.rs", 4, "Circle"]]},
            "shape.rs:8": {"implementations": []}}"#,
    );
    let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/../../build-aux/fake-lsp.py");
    let calls = scratch.dir.join("calls.json");
    std::fs::create_dir_all(scratch.dir.join("config/accent")).unwrap();
    // Keyed by the canonical root, as `config::vault_key` keys it: macOS's temp dir is under the
    // `/var -> /private/var` link.
    write(
        "config/accent/config.toml",
        &format!(
            "[vaults.{:?}.lsp.servers]\nrust = [\"python3\", {fake:?}, \"--calls\", {:?}, \
             \"--loading\", \"2\"]\npython3 = [\"accent-no-such-server\"]\n",
            scratch.dir.join("vault").canonicalize().unwrap(),
            calls,
        ),
    );
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let query = "Index::backlinks helper";
    let (said, _) = c.call("explore", json!({"query": query}));
    let by_name = "- `Index::backlinks` method (lib.rs:4) — 1 call; tested by `counts` (lib.rs)\n";
    assert!(said[0].contains(by_name), "{}", said[0]);

    let (said, error) = c.call("explore", json!({"query": query, "precise": true}));
    assert!(!error, "{said:?}");
    for row in [
        "**Blast radius** (precise: by the language servers' call hierarchy)\n",
        "- `Index::backlinks` method (lib.rs:4) — 1 call; tested by `counts` (lib.rs)\n  \
         lib.rs:17 (counts) assert_eq!(super::Index.backlinks(), 1);\n  calls `helper`\n",
        "- `helper` fn (lib.rs:9) — 1 call; tested via `backlinks` (lib.rs)\n  lib.rs:5 \
         (Index::backlinks) helper()\n",
        "**Call paths**\n- `Index::backlinks` → `helper`",
    ] {
        assert!(said[0].contains(row), "{row:?} not in {}", said[0]);
    }

    // By name a trait's subtypes are its subtraits too; the server's are its `impl` blocks, and
    // where it answers nothing the scanner's rows stand, said to be by name.
    let (said, _) = c.call("explore", json!({"query": "Shape"}));
    let row = "  subtypes `Circle` (shape.rs:5), `Round` (shape.rs:7)\n";
    assert!(said[0].contains(row), "{row:?} not in {}", said[0]);
    let (said, _) = c.call("explore", json!({"query": "Shape Area", "precise": true}));
    for row in [
        "  subtypes `Circle` (shape.rs:5)\n",
        "  subtypes `Circle` (shape.rs:11); by name\n",
    ] {
        assert!(said[0].contains(row), "{row:?} not in {}", said[0]);
    }

    let (said, _) = c.call("explore", json!({"query": "tally", "precise": true}));
    for row in [
        "precise: accent-no-such-server is not installed, name-based callers shown\n",
        "- `tally` fn (tool.py:1) — 1 call; no tests found within 3 caller hops; by name",
    ] {
        assert!(said[0].contains(row), "{row:?} not in {}", said[0]);
    }
    c.close();
}

/// What a declaration's body says counts for it: the function that answers stands on the card of a
/// long file, not its first types, and the outline names it.
#[test]
fn explore_shows_the_declaration_whose_body_answers() {
    let scratch = Scratch::new("bodies");
    let mut code = "/// A swarm.\nstruct Swarm;\n\nenum Queen {\n    Old,\n}\n\n".to_string();
    for n in 0..12 {
        code += &format!("fn step_{n}() -> u8 {{\n    {n}\n}}\n\n");
    }
    code += "fn settle(hive: &Hive) {\n    let empty = hive.frames();\n    // The old queen \
             leaves.\n    empty.close();\n    // Before the winter.\n    empty.seal();\n}\n";
    std::fs::write(scratch.dir.join("vault/hive.rs"), code).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let query = "what happens to an empty swarm when the queen leaves before winter";
    let answer = c.call("explore", json!({ "query": query })).0.remove(0);
    assert!(answer.contains("56\tfn settle(hive: &Hive) {"), "{answer}");
    assert!(answer.contains("  56  fn settle\n  +"), "{answer}");
    c.close();
}

/// A folder in a question narrows it: its files lead, of namesakes its own is followed, and what
/// is outside is pointed at. The name of a folder at the top says which program is meant.
#[test]
fn explore_keeps_to_the_folder_named() {
    let scratch = Scratch::new("folder");
    let vault = scratch.dir.join("vault");
    for dir in ["desk/src/view", "phone/view"] {
        std::fs::create_dir_all(vault.join(dir)).unwrap();
    }
    let desk = "/// Open the picture in a window, the picture zoomed to the window.\npub fn \
                open_picture() {\n    zoom();\n}\n";
    std::fs::write(vault.join("desk/src/view/picture.rs"), desk).unwrap();
    let phone = "/// Open the picture.\npub fn open_picture() {\n    tap();\n}\n";
    std::fs::write(vault.join("phone/view/shown.rs"), phone).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);
    for query in [
        "phone/view open_picture zoomed to the window",
        "how is a picture zoomed when it opens in a window, phone/view/",
    ] {
        let answer = said(query);
        assert!(answer.contains("### `phone/view/shown.rs`"), "{answer}");
        assert!(!answer.contains("### `desk/"), "{answer}");
        assert!(answer.contains("- `desk/src/view/picture.rs`"), "{answer}");
    }
    let first = |answer: &str| answer.split("### `").nth(1).unwrap().to_string();
    let answer = said("how does the phone open a picture");
    assert!(first(&answer).starts_with("phone/"), "{answer}");
    c.close();
}

/// A word in capitals beside others is what they are about, not a constant some file calls so, and
/// the start of longer names says which they are.
#[test]
fn explore_reads_a_word_in_capitals_as_a_word() {
    let scratch = Scratch::new("capitals");
    let vault = scratch.dir.join("vault");
    let drill = "const PDF: &str = \"a.pdf\";\n\nfn run() {\n    env(\"HIVE_DRILL_SWARM\");\n    \
                 env(\"HIVE_DRILL_QUEEN\");\n}\n";
    std::fs::write(vault.join("drill.rs"), drill).unwrap();
    let text = "/// The text of a page of a PDF or drawn in an SVG.\nfn page_text() {}\n";
    std::fs::write(vault.join("text.rs"), text).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);
    let answer = said("page_text PDF");
    assert!(answer.contains("- `page_text` fn (text.rs:2)"), "{answer}");
    assert!(!answer.contains("- `PDF` const"), "{answer}");
    assert!(said("PDF").contains("- `PDF` const (drill.rs:1)"));
    let answer = said("HIVE_DRILL");
    let begins = "`HIVE_DRILL` begins `HIVE_DRILL_QUEEN`, `HIVE_DRILL_SWARM`.\n";
    assert!(answer.contains(begins), "{answer}");
    // Nor is an extension the name of a file.
    let answer = said("what is drawn of an .svg file");
    assert!(!answer.contains("`.svg`."), "{answer}");
    assert!(answer.contains("### `text.rs`"), "{answer}");
    c.close();
}

/// A word is the name of a declaration spelt as it is alone: `Kotlin` beside names leaves the
/// constant `KOTLIN` out, and a type's name in a sentence with a name written as code is one too.
#[test]
fn explore_takes_a_name_as_it_is_spelt() {
    let scratch = Scratch::new("spelt");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    write("code.rs", "const KOTLIN: &str = \"kt\";\n").unwrap();
    write("Tabs.kt", "fun TabsPage() {\n    SwipeBox()\n}\n").unwrap();
    write("Recents.kt", "object Recents {\n    val all = 0\n}\n").unwrap();
    let lists = "/// The list of known vaults, to forget or remove a vault from.\nfn row() {}\n";
    write("start.rs", lists).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut first = |query: &str| {
        let answer = c.call("explore", json!({ "query": query })).0.remove(0);
        let cards = answer.lines().filter(|l| l.starts_with("### "));
        let names = cards.map(|l| l.split('`').nth(1).unwrap().to_string());
        names.collect::<Vec<_>>()
    };
    assert_eq!(first("SwipeBox TabsPage Kotlin"), ["Tabs.kt"]);
    let cards = first("a list of known vaults, forget or remove a vault, Recents, TabsPage");
    assert_eq!(cards, ["Recents.kt", "Tabs.kt", "start.rs"]);
    c.close();
}

/// Who calls a name, a plain word among them, is answered by the callers' code after the
/// declaration's, a test's last, and a file that only writes the word gets no card.
#[test]
fn explore_shows_the_code_of_the_callers_asked_for() {
    let scratch = Scratch::new("callers-code");
    let vault = scratch.dir.join("vault");
    let lib = "pub fn close() {}\n\npub fn seal() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    \
               fn it_closes() {\n        super::close();\n    }\n}\n";
    std::fs::write(vault.join("lib.rs"), lib).unwrap();
    let shut = "use crate::{close, seal};\n\nfn shut(all: bool) {\n    let left = 1;\n    close();\n    \
                keep(left);\n}\n\nfn wax() {\n    seal();\n}\n";
    std::fs::write(vault.join("shut.rs"), shut).unwrap();
    std::fs::write(vault.join("close.md"), "# Close\nClose and seal, close.\n").unwrap();
    let guide = "# Vaults\nA local vault and a remote one, local and remote.\n";
    std::fs::write(vault.join("remote.md"), guide).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let query = "who calls close or seal";
    let answer = c.call("explore", json!({ "query": query })).0.remove(0);
    let cards: Vec<&str> = answer.split("### `").skip(1).collect();
    assert_eq!(cards.len(), 2, "{answer}");
    assert!(cards[0].starts_with("lib.rs`"), "{answer}");
    assert!(cards[1].starts_with("shut.rs`"), "{answer}");
    let code =
        "3\tfn shut(all: bool) {\n4\t    let left = 1;\n5\t    close();\n6\t    keep(left);\n7\t}";
    assert!(cards[1].contains(code), "{answer}");
    assert!(cards[1].contains("9\tfn wax() {"), "{answer}");
    // Nor does a note that holds the words beside the name.
    let query = "who calls close on local and remote";
    let answer = c.call("explore", json!({ "query": query })).0.remove(0);
    assert!(!answer.contains("### `remote.md`"), "{answer}");
    assert!(answer.contains("- `remote.md`"), "{answer}");
    c.close();
}

/// A function the question names stands whole, however little a card has room for, and a longer one
/// is cut between its head and the lines asked about.
#[test]
fn explore_shows_a_named_function_whole() {
    let scratch = Scratch::new("whole");
    let body = |lines: usize| -> String {
        (0..lines)
            .map(|n| format!("    step(\"the {n}th of many steps\");\n"))
            .collect()
    };
    let code = format!(
        "fn long_walk() {{\n{}}}\n\nfn far_walk() {{\n{}}}\n",
        body(100),
        body(150)
    );
    std::fs::write(scratch.dir.join("vault/walk.rs"), code).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| {
        let args = json!({ "query": query, "max_chars": 6000 });
        c.call("explore", args).0.remove(0)
    };
    let answer = said("what does long_walk take steps for");
    assert!(answer.contains("1\tfn long_walk() {"), "{answer}");
    assert!(answer.contains("\n102\t}\n"), "{answer}");
    let answer = said("what does far_walk take steps for");
    assert!(answer.contains("104\tfn far_walk() {"), "{answer}");
    assert!(!answer.contains("\n255\t}\n"), "{answer}");
    c.close();
}

/// Beside the code that answers, a note says its one matching entry, whole and without the entries
/// around it. A heading asked of the note is answered from the section's start.
#[test]
fn explore_shows_one_entry_of_a_note_beside_code() {
    let scratch = Scratch::new("entry");
    let vault = scratch.dir.join("vault");
    let mut note = "# Log\n\nSee [[hive]].\n\n## Open\n\n".to_string();
    for n in 0..50 {
        let of = if n == 30 {
            "The queen leaves the swarm before winter."
        } else {
            "A frame is due."
        };
        note += &format!(
            "- Entry {n}. {of} {}End {n}.\n",
            "It took a while to see. ".repeat(20)
        );
    }
    note += "\n## Later\n\nPaint the lid.\n";
    std::fs::write(vault.join("log.md"), note).unwrap();
    let code =
        "/// The queen leaves the swarm before the winter.\nfn leave_swarm() {\n    close();\n}\n";
    std::fs::write(vault.join("hive.rs"), code).unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut said = |query: &str| c.call("explore", json!({ "query": query })).0.remove(0);
    let answer = said("when does the queen leave the swarm before winter");
    assert!(answer.contains("### `hive.rs`"), "{answer}");
    assert!(
        answer.contains("5\t## Open\n... (gap) ...\n37\t- Entry 30."),
        "{answer}"
    );
    assert!(answer.contains("End 30.\n```"), "{answer}");
    assert!(!answer.contains("Links out:"), "{answer}");
    let answer = said("log.md Later");
    assert!(
        answer.contains("58\t## Later\n59\t\n60\tPaint the lid."),
        "{answer}"
    );
    c.close();
}
