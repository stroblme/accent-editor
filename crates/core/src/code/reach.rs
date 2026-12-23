//! How a name is reached where it is written, as far as the text around it says: what tells the
//! uses of one declaration from those of another of its name without a language server.

use serde::{Deserialize, Serialize};
use std::ops::Range;

/// What stands before a name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reach {
    /// Nothing: `name(…)`.
    Bare,
    /// Nothing, and the declaration around it binds the name before: `let name = || …`.
    Local,
    /// A path, by its last name: `Type` or `module` for `a::Type::name`, `Self`.
    Path(String),
    /// What it is a method or a field of, `Self` for `self.name`, and otherwise the type as
    /// written where it is plain: of a parameter or a variable of the declaration around it,
    /// `&Rc<Index>` for `ix.name` under `ix: &Rc<Index>`. `None` where it is not.
    Dot(Option<String>),
}

/// What is made only to hold something else: `Rc::clone(&x)` is of `x`'s type.
const HOLDERS: [&str; 9] = [
    "Arc", "Box", "Cell", "Mutex", "Ok", "Rc", "RefCell", "Some", "Weak",
];

/// How the name at `at` in `masked` is reached, within the declaration `around` it.
pub fn reach(masked: &str, at: Range<usize>, around: Range<usize>) -> Reach {
    let before = masked[..at.start].trim_end();
    if let Some(path) = before.strip_suffix("::").map(str::trim_end) {
        // `Vec::<u8>::new`.
        let path = match path.ends_with('>') {
            true => path.rfind("::<").map_or("", |i| &path[..i]),
            false => path,
        };
        return Reach::Path(last_name(path).to_string());
    }
    let scope = &masked[around.start.min(at.start)..at.start];
    let Some(on) = before.strip_suffix('.').or(before.strip_suffix("->")) else {
        return match bound(scope, &masked[at]) {
            true => Reach::Local,
            false => Reach::Bare,
        };
    };
    // Kotlin's and Swift's `x?.name` and `x!!.name`.
    let on = on.trim_end_matches(['?', '!']).trim_end();
    let name = last_name(on);
    let holder = on[..on.len() - name.len()].trim_end();
    let field = [".", "::", "->"].iter().any(|s| holder.ends_with(s));
    Reach::Dot(match name {
        "" => None,
        "self" | "this" => Some("Self".to_string()),
        _ if name.starts_with(char::is_uppercase) => Some(name.to_string()),
        _ if field => None,
        _ => type_of(scope, name),
    })
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The name `text` ends in.
fn last_name(text: &str) -> &str {
    let start = text.trim_end_matches(is_word).len();
    &text[start..]
}

/// Whether `scope` binds `name` to a variable of its own in a statement that ended: `let name =
/// name(…)` still calls the declaration.
fn bound(scope: &str, name: &str) -> bool {
    scope.match_indices(name).any(|(i, _)| {
        let before = scope[..i].trim_end();
        let after = &scope[i + name.len()..];
        let word = before.len() < i && !after.starts_with(is_word) && after.contains(';');
        word && matches!(last_name(before), "let" | "mut" | "val" | "var" | "const")
    })
}

/// The type `scope`, a declaration up to where `name` is used, gives `name` last: as a parameter
/// or a variable declared with one, or by what it is made with, `let x = Type::new()`.
fn type_of(scope: &str, name: &str) -> Option<String> {
    let typed = |t: &str| {
        t.split(|c| !is_word(c))
            .any(|w| w.starts_with(char::is_uppercase))
    };
    for (i, _) in scope.rmatch_indices(name) {
        let after = &scope[i + name.len()..];
        if scope[..i].ends_with(is_word) || after.starts_with(is_word) {
            continue;
        }
        let after = after.trim_start();
        if let Some(ty) = after.strip_prefix(':').filter(|t| !t.starts_with(':')) {
            let ty = ty.split([',', ';', '=', '{', '}', ')', '\n']).next();
            // A struct literal's `name: value` is none.
            if let Some(ty) = ty.filter(|t| typed(t)) {
                return Some(ty.trim().to_string());
            }
        } else if let Some(made) = after
            .strip_prefix('=')
            .filter(|m| !m.starts_with(['=', '>']))
        {
            let made = made.trim_start().trim_start_matches(['&', '*']);
            let made = made.strip_prefix("mut ").unwrap_or(made);
            let path = made.split(|c| !is_word(c) && !":.".contains(c)).next()?;
            let by = path
                .split([':', '.'])
                .find(|w| w.starts_with(char::is_uppercase));
            return by.filter(|w| !HOLDERS.contains(w)).map(str::to_string);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How the last `name` of `text` is reached.
    fn of(text: &str) -> Reach {
        let at = text.rfind("name").unwrap();
        reach(text, at..at + 4, 0..text.len())
    }

    #[test]
    fn what_stands_before_a_name_says_whose_it_is() {
        let path = |p: &str| Reach::Path(p.to_string());
        let on = |t: &str| Reach::Dot(Some(t.to_string()));
        for (text, is) in [
            ("fn f() { name(1) }", Reach::Bare),
            ("fn f() { let name = || 1; name() }", Reach::Local),
            ("fn f() { let names = 1; name() }", Reach::Bare),
            ("fn f() { let name = name() }", Reach::Bare),
            ("fn f() { a::Type::name(1) }", path("Type")),
            ("fn f() { Vec::<u8>::name() }", path("Vec")),
            ("fn f() { markdown :: name() }", path("markdown")),
            ("fn f(&self) { self.name() }", on("Self")),
            ("fn f(&self) { self.x.name() }", Reach::Dot(None)),
            ("fn f() { x().name() }", Reach::Dot(None)),
            ("fn f() { super::Unit.name() }", on("Unit")),
            (
                "fn f(ix: &Rc<Index>, y: u8) { ix\n.name() }",
                on("&Rc<Index>"),
            ),
            (
                "fn f() { let ix = core::Index::open()?; ix.name() }",
                on("Index"),
            ),
            (
                "fn f(ix: &Index) { let ix = of(ix); ix.name() }",
                Reach::Dot(None),
            ),
            ("fn f(ix: &Index) { X { ix: ix.name() } }", on("&Index")),
            (
                "fn f() { let ix = Rc::clone(&x); ix.name() }",
                Reach::Dot(None),
            ),
            ("fun f(m: Model?) = m?.name()", on("Model?")),
            ("fun f() { val m = Model(app); m.name() }", on("Model")),
        ] {
            assert_eq!(of(text), is, "{text}");
        }
    }
}
