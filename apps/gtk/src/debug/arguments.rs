//! The arguments a program is given, one line for Start Debugging and Run Without Debugging: kept
//! as typed, by program, in the vault's session, and split as a shell would once it starts.

use super::*;

/// Why a program does not start with what was typed.
const OPEN: &str = "the arguments leave a quote open or end in a backslash";

impl App {
    /// The arguments of the Code pane's program as typed, empty for none.
    pub(crate) fn code_arguments(&self) -> String {
        let program = self.code_program();
        let kept = self.debugger.arguments.borrow();
        let typed = program.and_then(|(program, _)| kept.get(&main_file(&program)));
        typed.cloned().unwrap_or_default()
    }

    /// Give the Code pane's program the arguments `typed` from its next start on.
    pub(crate) fn set_arguments(self: &Rc<Self>, typed: &str) {
        let Some((program, _)) = self.code_program() else {
            return;
        };
        let key = main_file(&program);
        let mut kept = self.debugger.arguments.borrow_mut();
        match typed.is_empty() {
            true => kept.remove(&key),
            false => kept.insert(key, typed.to_string()),
        };
        drop(kept);
        self.save_session_soon();
    }

    /// What the program would be given if it started now, as a line that splits into the same,
    /// `None` for nothing.
    pub(crate) fn passed_arguments(&self) -> Option<String> {
        let args = split(&self.code_arguments()).ok()?;
        let given = !args.is_empty() && self.code_test().is_none();
        given.then(|| joined(&args))
    }

    /// The arguments to start `program` with, none for its `test`, whose harness would refuse
    /// them, or why it cannot start.
    pub(super) fn arguments_of(
        &self,
        program: &str,
        test: Option<&str>,
    ) -> Result<Vec<String>, &'static str> {
        match self.debugger.arguments.borrow().get(&main_file(program)) {
            Some(typed) if test.is_none() => split(typed),
            _ => Ok(Vec::new()),
        }
    }

    /// Program Arguments: the Code pane's field for them, with the keyboard.
    pub(crate) fn edit_arguments(&self) {
        self.show_pane("code");
        if let Some(sidebar) = self.sidebar.get() {
            sidebar.open_arguments();
        }
    }
}

/// The file whose arguments `program` is given: its own, and for a Rust file the one with the
/// `main` of the program it belongs to, so that a stop in another of its files leaves them as they
/// were. That is read off cargo's own layout of a package, as only the vault's machine could ask
/// cargo, and a file of a package laid out otherwise may have a line of its own.
fn main_file(program: &str) -> String {
    let parts: Vec<&str> = program.split('/').collect();
    let holds = |part: &&str| ["src", "examples", "tests"].contains(part);
    let at = parts[..parts.len() - 1].iter().rposition(holds);
    let folder = match at.map(|at| (at, &parts[at..])) {
        _ if !program.ends_with(".rs") => None,
        None | Some((_, ["src", "bin", _] | ["examples" | "tests", _])) => None,
        Some((at, ["src", "bin", ..])) => Some(at + 3),
        Some((at, ["src", ..])) => Some(at + 1),
        Some((at, _)) => Some(at + 2),
    };
    match folder {
        Some(end) => format!("{}/main.rs", parts[..end].join("/")),
        None => program.to_string(),
    }
}

/// `line` as a shell splits it, quotes, `\` and a comment included, with nothing run and nothing
/// expanded.
fn split(line: &str) -> Result<Vec<String>, &'static str> {
    // GLib calls these an error.
    let line = line.trim_start();
    if line.is_empty() || line.starts_with('#') {
        return Ok(Vec::new());
    }
    let args = glib::shell_parse_argv(line).map_err(|_| OPEN)?;
    let args = args.into_iter().map(|arg| arg.to_string_lossy().into());
    Ok(args.collect())
}

/// `args` as a line that [`split`] takes apart into them, each quoted only where it has to be.
fn joined(args: &[String]) -> String {
    let quoted = args.iter().map(|arg| match split(arg) {
        Ok(same) if same == [arg.as_str()] => arg.clone(),
        _ => glib::shell_quote(arg).to_string_lossy().into_owned(),
    });
    quoted.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_splits_as_a_shell_splits_it_and_expands_nothing() {
        let line = r##"--size 3 "a b" c\ d '' ~/x *.csv $HOME "#1""##;
        let args = split(line).unwrap();
        let expected = [
            "--size", "3", "a b", "c d", "", "~/x", "*.csv", "$HOME", "#1",
        ];
        assert_eq!(args, expected);
        assert_eq!(
            joined(&args),
            "--size 3 'a b' 'c d' '' ~/x *.csv $HOME '#1'"
        );
        assert_eq!(split(&joined(&args)).unwrap(), expected);
        assert_eq!(split("a #b c").unwrap(), ["a"], "a comment, as in a shell");
        for none in ["", "  ", " # a"] {
            assert_eq!(split(none).unwrap(), [""; 0], "{none:?}");
        }
        for open in ["\"a b", "it's", "a\\"] {
            assert_eq!(split(open), Err(OPEN), "{open:?}");
        }
    }

    #[test]
    fn the_files_of_a_rust_program_share_its_arguments() {
        for (file, of) in [
            ("demo.py", "demo.py"),
            ("demo/src/part.py", "demo/src/part.py"),
            ("src/main.rs", "src/main.rs"),
            ("src/lib.rs", "src/main.rs"),
            ("w/demo/src/deep/part.rs", "w/demo/src/main.rs"),
            ("demo/src/bin/two.rs", "demo/src/bin/two.rs"),
            ("demo/src/bin/two/part.rs", "demo/src/bin/two/main.rs"),
            ("demo/examples/show.rs", "demo/examples/show.rs"),
            ("demo/examples/show/part.rs", "demo/examples/show/main.rs"),
            ("demo/tests/wire.rs", "demo/tests/wire.rs"),
            ("src/demo/examples/show.rs", "src/demo/examples/show.rs"),
            ("alone.rs", "alone.rs"),
        ] {
            assert_eq!(main_file(file), of, "{file}");
        }
    }
}
