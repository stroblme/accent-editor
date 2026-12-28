//! What a Rust file is debugged as, which cargo knows: the program it belongs to, built, and the
//! folder and the environment cargo would run that in.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use accent_lsp::codec;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::language::in_path;
use crate::{Error, Result};

/// `cargo metadata`'s answer, of which accent reads what a file's program is chosen by.
#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
    workspace_root: PathBuf,
    target_directory: PathBuf,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    manifest_path: PathBuf,
    default_run: Option<String>,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    name: String,
    kind: Vec<String>,
    src_path: PathBuf,
}

impl Target {
    /// The arguments that name it to cargo, none for a bench and a build script.
    fn select(&self) -> Vec<String> {
        match self.kind[0].as_str() {
            kind @ ("bin" | "example" | "test") => vec![format!("--{kind}"), self.name.clone()],
            "bench" | "custom-build" => Vec::new(),
            _ => vec!["--lib".to_string()],
        }
    }

    fn is(&self, kind: &str) -> bool {
        self.kind[0] == kind
    }

    /// The path `file`'s module has in the crate this is the root of, as its tests are named by:
    /// `code::reach::` for `src/code/reach.rs`, `None` for one outside its folder.
    fn module(&self, file: &Path) -> Option<String> {
        if self.src_path == file {
            return Some(String::new());
        }
        let path = file.strip_prefix(self.src_path.parent()?).ok()?;
        let path = path.with_extension("");
        let names = path.iter().filter(|name| *name != "mod");
        Some(names.map(|name| format!("{}::", name.display())).collect())
    }
}

/// A program of a package: the command cargo runs it by, `run` or `test`, the arguments that name
/// it there, the test to run of it, and the folder it runs in, the workspace's as the reader's own
/// `cargo run` there or the package's, where cargo runs tests.
struct Program {
    command: &'static str,
    package: String,
    select: Vec<String>,
    test: Option<String>,
    cwd: PathBuf,
    target_directory: PathBuf,
}

/// The target of `package` that `file` is part of and of no other: its own where cargo names it,
/// else that of the folder it is in (`examples/show/main.rs`).
fn own<'a>(package: &'a Package, file: &Path) -> Option<&'a Target> {
    let targets = || package.targets.iter().filter(|t| !t.select().is_empty());
    let source = package.manifest_path.with_file_name("src");
    let folder = |t: &&Target| {
        let folder = t
            .src_path
            .parent()
            .filter(|_| t.src_path.ends_with("main.rs"));
        folder.is_some_and(|folder| folder != source && file.starts_with(folder))
    };
    targets()
        .find(|t| t.src_path == file)
        .or_else(|| targets().find(folder))
}

/// The program of `package` that `file` belongs to: its [own](own), else the only one, or the one
/// `cargo run` takes.
fn target<'a>(package: &'a Package, file: &Path) -> Result<&'a Target> {
    let runs = |t: &&Target| t.is("bin") || t.is("example") || t.is("test");
    if let Some(target) = own(package, file).filter(runs) {
        return Ok(target);
    }
    let programs: Vec<&Target> = package.targets.iter().filter(|t| t.is("bin")).collect();
    let default = |t: &&&Target| package.default_run.as_ref() == Some(&t.name);
    let name = &package.name;
    match (&programs[..], programs.iter().find(default)) {
        (_, Some(target)) | ([target], None) => Ok(target),
        ([], None) => Err(Error::Language(format!(
            "{name} has no program. Open one of its examples and debug it there"
        ))),
        (_, None) => Err(Error::Language(format!(
            "{name} has several programs. Open the one to debug and start it there"
        ))),
    }
}

/// The targets of `package` that may hold a test of `file`, each with the module it would be in:
/// its [own](own), else the library and then the programs it can be a module of.
fn tested<'a>(package: &'a Package, file: &Path) -> Vec<(&'a Target, String)> {
    let targets: Vec<&Target> = match own(package, file) {
        Some(own) => vec![own],
        None => {
            let modules = package.targets.iter();
            let mut modules: Vec<_> = modules
                .filter(|t| t.is("bin") || t.select() == ["--lib"])
                .collect();
            modules.sort_by_key(|t| t.is("bin"));
            modules
        }
    };
    let targets = targets.into_iter();
    targets.filter_map(|t| Some((t, t.module(file)?))).collect()
}

/// A command of the toolchain cargo comes with, in `dir`, whose own it may be. Looked for in the
/// home folder as well, which a desktop session's or a connection's `PATH` often lacks.
fn tool(name: &str, dir: &Path) -> Result<Command> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let installed = home.map(|home| home.join(".cargo/bin").join(name));
    let program = match in_path(name) {
        true => PathBuf::from(name),
        false => installed
            .filter(|path| path.is_file())
            .ok_or_else(|| Error::Language(format!("{name} is not installed")))?,
    };
    let mut command = Command::new(program);
    command.current_dir(dir);
    Ok(command)
}

/// The process group of a running command, ended with what waits for it: cargo's compilers go
/// with cargo.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        if let Some(group) = self.0 {
            // SAFETY: killpg takes plain integers; the group is the command's own, made at its
            // spawn, and its number is not another's before the command is waited for.
            unsafe { libc::killpg(group as i32, libc::SIGTERM) };
        }
    }
}

/// Whether `command` succeeded and what it printed, each line of its stderr to `said` as it comes.
async fn run(mut command: Command, said: impl FnMut(String)) -> Result<(bool, String)> {
    let failed = |e| accent_core::Error::io("cargo", e);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
        .map_err(failed)?;
    let mut group = Group(child.id());
    let out = child.stdout.take();
    let printed = accent_lsp::runtime().spawn(async move {
        let mut printed = String::new();
        if let Some(mut out) = out {
            let _ = out.read_to_string(&mut printed).await;
        }
        printed
    });
    if let Some(err) = child.stderr.take() {
        codec::lines(err, said).await;
    }
    let printed = printed.await?;
    let status = child.wait().await.map_err(failed)?;
    group.0 = None;
    Ok((status.success(), printed))
}

/// What `command` prints, or cargo's own words for why it cannot.
async fn answer(command: Command) -> Result<String> {
    let mut said = Vec::new();
    let (succeeded, printed) = run(command, |line| said.push(line)).await?;
    if succeeded {
        return Ok(printed);
    }
    let why = said.iter().find_map(|line| line.strip_prefix("error: "));
    let why = why.or(said.last().map(String::as_str));
    Err(Error::Language(why.unwrap_or("it failed").to_string()))
}

/// The program `file` belongs to, as cargo reads the package it is in, or with `test` each that
/// may hold that test of the file.
async fn programs(file: &Path, test: Option<&str>) -> Result<Vec<Program>> {
    let folder = file.parent().unwrap_or(file);
    let mut metadata = tool("cargo", folder)?;
    metadata.args(["metadata", "--no-deps", "--format-version", "1"]);
    let metadata: Metadata = serde_json::from_str(&answer(metadata).await?)
        .map_err(|e| Error::Language(format!("cannot read what cargo says: {e}")))?;
    let packages = metadata.packages.iter().filter_map(|p| {
        let folder = p.manifest_path.parent()?;
        file.starts_with(folder).then_some((p, folder))
    });
    let (package, folder) = packages
        .max_by_key(|(_, folder)| folder.components().count())
        .ok_or_else(|| Error::Language("no package of the workspace holds this file".into()))?;
    let program = |target: &Target, test: Option<String>| {
        let (command, cwd) = match target.is("test") || test.is_some() {
            true => ("test", folder),
            false => ("run", metadata.workspace_root.as_path()),
        };
        Program {
            command,
            package: package.name.clone(),
            select: target.select(),
            test,
            cwd: cwd.to_path_buf(),
            target_directory: metadata.target_directory.clone(),
        }
    };
    let Some(test) = test else {
        return Ok(vec![program(target(package, file)?, None)]);
    };
    let tested = tested(package, file).into_iter();
    let named = tested.map(|(target, module)| program(target, Some(module + test)));
    Ok(named.collect())
}

/// How `file`'s program given `rest`, or its `test`, runs without its debugger, and from where:
/// cargo builds it first.
pub(super) async fn command(
    file: &Path,
    test: Option<&str>,
    rest: Vec<String>,
) -> Result<super::Command> {
    let programs = programs(file, test).await?;
    let Some(program) = programs.first() else {
        return Err(no_test(test));
    };
    let cargo = tool("cargo", &program.cwd)?;
    let mut args = vec![cargo.as_std().get_program().to_string_lossy().into_owned()];
    args.extend([program.command, "--package", &program.package].map(String::from));
    args.extend(programs.iter().flat_map(|p| p.select.clone()));
    if let Some(test) = test {
        // rstest names each case under the test's path, which `--exact` would find none by. Asked
        // of cargo as a session asks, that would be a build before the terminal shows one.
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let mut tests = accent_core::code::rust_tests(&text).into_iter();
        let cases = tests.any(|t| t.path == test && t.cases);
        args.push("--".to_string());
        for name in programs.iter().filter_map(|p| p.test.clone()) {
            args.push(if cases { name + "::" } else { name });
        }
        let how = ONE.into_iter().filter(|flag| !cases || *flag != "--exact");
        args.extend(how.map(String::from));
    } else if !rest.is_empty() {
        args.push("--".to_string());
        args.extend(rest);
    }
    Ok(super::Command {
        args,
        cwd: program.cwd.to_string_lossy().into_owned(),
    })
}

/// What a built test program is told beside the names of the tests to run: no others whose names
/// hold theirs, one marked `#[ignore]` too, as the reader asked for it, and what they print shown.
const ONE: [&str; 3] = ["--exact", "--include-ignored", "--nocapture"];

/// How rustc's reader finds the variant an enum holds, set right: lldb names each by the low 32
/// bits of its tag, which the reader compares with all 64, so `None` of an `Option<String>` showed
/// as `Some` (rustc 1.96 to 1.99, lldb 19 to 22). The `?` has lldb-dap print a command only where
/// it fails.
const VARIANT: &str = "?script import lldb_providers; \
    lldb_providers.ClangEncodedEnumProvider._getCurrentVariantIndex = \
    lambda _, variants: next((i for name in (lambda v: '$variant$%d' % \
    (v.GetChildMemberWithName('$discr$').GetValueAsUnsigned() & 0xffffffff), \
    lambda v: '$variant$') for i, v in enumerate(variants) if v.GetName() == name(v)), 0)";

/// A terminal sends this signal as its size changes, its tab's first showing included, and lldb
/// would pause the program at each, which still gets it.
pub(super) const RESIZED: &str = "?process handle SIGWINCH -s false -n false -p true";

fn no_test(test: Option<&str>) -> Error {
    let test = test.unwrap_or_default();
    Error::Language(format!("cargo knows no test {test} in this file"))
}

impl Program {
    /// Cargo running it with `arguments` of cargo's own.
    fn cargo(&self, arguments: &[&str]) -> Result<Command> {
        let mut cargo = tool("cargo", &self.cwd)?;
        cargo
            .args(arguments)
            .args(["--package", &self.package])
            .args(&self.select);
        Ok(cargo)
    }

    /// Build it, each line cargo says of it to `said`: the executable.
    async fn build(&self, said: impl FnMut(String)) -> Result<PathBuf> {
        let json = "--message-format=json-render-diagnostics";
        let (succeeded, printed) = match self.command {
            "test" => run(self.cargo(&["test", "--no-run", json])?, said).await?,
            _ => run(self.cargo(&["build", json])?, said).await?,
        };
        // Building a test names the package's programs as well, which it may run.
        let executable = printed
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|message| message["profile"]["test"] == (self.command == "test"))
            .find_map(|message| message["executable"].as_str().map(PathBuf::from));
        let built = executable.filter(|_| succeeded);
        built.ok_or_else(|| Error::Language("the build failed".to_string()))
    }

    /// The names its built tests list its test under: its own, or a case of it each.
    async fn named(&self) -> Result<Vec<String>> {
        let mut list = self.cargo(&["test", "--quiet"])?;
        list.args(["--", "--list", "--format", "terse"]);
        let test = self.test.as_deref().unwrap_or_default();
        let cases = format!("{test}::");
        let listed = answer(list).await?;
        let names = listed
            .lines()
            .filter_map(|line| line.strip_suffix(": test"));
        let ours = names.filter(|name| *name == test || name.starts_with(&cases));
        Ok(ours.map(String::from).collect())
    }
}

/// Build the program `file` belongs to, or the one with its `test`, each line cargo says of it to
/// `said`: the arguments lldb-dap is to launch it with, a program's own being `rest`.
pub(super) async fn build(
    file: PathBuf,
    test: Option<String>,
    rest: Vec<String>,
    mut said: impl FnMut(String),
) -> Result<Value> {
    let mut found = None;
    for program in programs(&file, test.as_deref()).await? {
        let executable = program.build(&mut said).await?;
        let mut args = match test {
            Some(_) => program.named().await?,
            None => rest.clone(),
        };
        if test.is_none() || !args.is_empty() {
            args.extend(test.iter().flat_map(|_| ONE).map(String::from));
            found = Some((program, executable, args));
            break;
        }
    }
    let (program, executable, args) = found.ok_or_else(|| no_test(test.as_deref()))?;

    let rustc = async |args: &[&str]| {
        let mut rustc = tool("rustc", &program.cwd)?;
        rustc.args(args);
        answer(rustc).await
    };
    let version = rustc(&["-vV"]).await?;
    let line = |key: &str| version.lines().find_map(|line| line.strip_prefix(key));
    let sysroot = rustc(&["--print", "sysroot"]).await?;
    let library = Path::new(sysroot.trim()).join("lib/rustlib");
    // rustc's own readers of text, collections and enums.
    let script = library.join("etc/lldb_lookup.py");
    let mut commands = vec![
        format!("?command script import \"{}\"", script.display()),
        VARIANT.to_string(),
        RESIZED.to_string(),
    ];
    // The types they read, a file of its own before Rust 1.98.
    let types = library.join("etc/lldb_commands");
    if types.is_file() {
        commands.push(format!("?command source -s 1 \"{}\"", types.display()));
    }
    // The standard library's calls name its sources as they were built; `rust-src` has them here.
    let commit = line("commit-hash: ").unwrap_or_default();
    let sources = json!([format!("/rustc/{commit}"), library.join("src/rust")]);

    let host = line("host: ").unwrap_or_default();
    let environment = environment(&program, &executable, host).await;
    Ok(json!({
        "name": "accent",
        "program": executable,
        "args": args,
        "cwd": program.cwd,
        "env": environment.unwrap_or_else(|e| {
            tracing::warn!("cargo does not say what it runs {executable:?} with: {e}");
            Vec::new()
        }),
        // 21 on reads the first, 18 to 20 the second.
        "console": "integratedTerminal",
        "runInTerminal": true,
        "initCommands": commands,
        "sourceMap": [sources],
    }))
}

/// What cargo adds to the environment of `program`, built as `executable`, as `KEY=value`:
/// the package's `CARGO_*`, its build script's variables, `[env]` and where its libraries are.
/// Cargo itself says it, running `env` in the program's place as the runner of its platform,
/// `host` where the build names none. The folders commands are looked for in stay the terminal's.
async fn environment(program: &Program, executable: &Path, host: &str) -> Result<Vec<String>> {
    let built = executable.strip_prefix(&program.target_directory);
    // `<triple>/debug/…` where `build.target` is set, `debug/…` else.
    let platform = built
        .ok()
        .and_then(|path| path.iter().next()?.to_str())
        .filter(|first| first.contains('-'))
        .unwrap_or(host);
    let runner = format!("target.{platform}.runner=[\"sh\", \"-c\", \"env -0\"]");
    let printed =
        answer(program.cargo(&[program.command, "--quiet", "--config", &runner])?).await?;
    let added = printed.split('\0').filter(|entry| {
        entry.split_once('=').is_some_and(|(key, value)| {
            !["PATH", "PWD", "OLDPWD", "SHLVL", "_"].contains(&key)
                && std::env::var(key).as_deref() != Ok(value)
        })
    });
    Ok(added.map(String::from).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debug::{Breakpoint, Frame, Launch, News};
    use crate::tests::{poll_until, wait_for};
    use crate::{Event, Vault, VaultConfig};
    use std::process::Child;
    use std::sync::mpsc::Receiver;
    use std::time::Duration;

    #[test]
    fn a_file_is_debugged_as_the_program_it_belongs_to() {
        let mut package = json!({
            "name": "demo",
            "manifest_path": "/w/demo/Cargo.toml",
            "default_run": null,
            "targets": [
                {"name": "demo", "kind": ["lib"], "src_path": "/w/demo/src/lib.rs"},
                {"name": "one", "kind": ["bin"], "src_path": "/w/demo/src/main.rs"},
                {"name": "show", "kind": ["example"], "src_path": "/w/demo/examples/show/main.rs"},
                {"name": "wire", "kind": ["test"], "src_path": "/w/demo/tests/wire.rs"},
                {"name": "build-script-build", "kind": ["custom-build"], "src_path": "/w/demo/build.rs"},
            ],
        });
        let of = |package: &Value, file: &str| {
            let package: Package = serde_json::from_value(package.clone()).unwrap();
            let target = target(&package, &Path::new("/w/demo").join(file));
            target.map(|t| t.name.clone()).map_err(|e| e.to_string())
        };
        assert_eq!(of(&package, "tests/wire.rs").unwrap(), "wire");
        assert_eq!(of(&package, "examples/show/part.rs").unwrap(), "show");
        assert_eq!(of(&package, "src/lib.rs").unwrap(), "one", "the only one");
        let tested = |file: &str| -> Vec<String> {
            let package: Package = serde_json::from_value(package.clone()).unwrap();
            let tested = tested(&package, &Path::new("/w/demo").join(file)).into_iter();
            tested
                .map(|(t, module)| t.select().join(" ") + " " + &module)
                .collect()
        };
        assert_eq!(tested("tests/wire.rs"), ["--test wire "]);
        assert_eq!(tested("examples/show/part.rs"), ["--example show part::"]);
        assert_eq!(tested("src/lib.rs"), ["--lib "]);
        assert_eq!(
            tested("src/deep/mod.rs"),
            ["--lib deep::", "--bin one deep::"],
            "a module of either"
        );
        let two = json!({"name": "two", "kind": ["bin"], "src_path": "/w/demo/src/bin/two.rs"});
        package["targets"].as_array_mut().unwrap().push(two);
        assert_eq!(of(&package, "src/main.rs").unwrap(), "one", "its own");
        let several = of(&package, "src/lib.rs").unwrap_err();
        assert!(several.contains("has several programs"), "{several}");
        package["default_run"] = json!("two");
        assert_eq!(of(&package, "src/lib.rs").unwrap(), "two");
        package["targets"] = json!([package["targets"][0]]);
        let none = of(&package, "src/lib.rs").unwrap_err();
        assert!(none.contains("has no program"), "{none}");
    }

    /// Without rstest, whose `#[case]` is all that is read of it here. The program is given its
    /// arguments, and so is a test file run whole, whose harness they are for, but never one test,
    /// whose harness would refuse them.
    #[test]
    fn what_runs_without_its_debugger_is_told_its_cases_and_its_arguments() {
        let root = tempfile::tempdir().unwrap();
        let write = |rel: &str, text: &str| {
            let path = root.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nedition = \"2024\"\n[workspace]\n",
        );
        write(
            "src/main.rs",
            "fn main() {}\nmod tests {\n    #[rstest]\n    #[case(1)]\n    fn cased(#[case] n: i32) {}\n\n    #[rstest]\n    fn alone() {}\n}\n",
        );
        write("tests/wire.rs", "");
        let told = |file: &str, test: Option<&str>, rest: &[&str]| {
            let rest = rest.iter().map(|arg| arg.to_string()).collect();
            let file = root.path().join(file);
            let command = accent_lsp::runtime().block_on(command(&file, test, rest));
            let args = command.unwrap().args;
            args[1..].join(" ")
        };
        let main = "src/main.rs";
        assert_eq!(
            told(main, Some("tests::cased"), &["--size"]),
            "test --package demo --bin demo -- tests::cased:: --include-ignored --nocapture"
        );
        assert_eq!(
            told(main, Some("tests::alone"), &[]),
            "test --package demo --bin demo -- tests::alone --exact --include-ignored --nocapture"
        );
        assert_eq!(told(main, None, &[]), "run --package demo --bin demo");
        assert_eq!(
            told(main, None, &["--size", "3"]),
            "run --package demo --bin demo -- --size 3"
        );
        assert_eq!(
            told("tests/wire.rs", None, &["one"]),
            "test --package demo --test wire -- one"
        );
    }

    /// The next of session `id`'s news that `want` takes.
    fn next(events: &Receiver<Event>, id: u64, want: fn(&News) -> bool) -> News {
        let ours =
            |e: &Event| matches!(e, Event::Debug { session, news } if *session == id && want(news));
        match wait_for(events, ours, Duration::from_secs(60)) {
            Some(Event::Debug { news, .. }) => news,
            e => panic!("{e:?}"),
        }
    }

    /// The terminal session `id` asks for: the program started in it, and why and in which thread
    /// it stopped.
    fn stopped(vault: &Vault, events: &Receiver<Event>, id: u64) -> (Child, String, i64) {
        let News::Terminal {
            seq,
            args,
            cwd,
            env,
        } = next(events, id, |n| matches!(n, News::Terminal { .. }))
        else {
            unreachable!()
        };
        let version = ("CARGO_PKG_VERSION".to_string(), "1.2.3".to_string());
        assert!(env.contains(&version), "{env:?}");
        assert!(cwd.ends_with("/demo"), "{cwd}");
        let last = args.last().map(String::as_str);
        assert_eq!(last, Some(if id == 1 { "a b" } else { "--nocapture" }));
        let program = std::process::Command::new(&args[0])
            .args(&args[1..])
            .current_dir(cwd)
            .envs(env)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let answered = vault.debug_answer(id, seq, Some(program.id()));
        accent_lsp::runtime().block_on(answered).unwrap();
        match next(events, id, |n| matches!(n, News::Stopped { .. })) {
            News::Stopped { thread, reason, .. } => (program, reason, thread.unwrap()),
            _ => unreachable!(),
        }
    }

    /// A program built and debugged from start to end, under the scripted adapter and under
    /// lldb-dap where it is installed, then a test of it that panics, one that does not build, and
    /// one stopped as it is built.
    #[test]
    fn a_rust_program_is_built_and_pauses_at_a_breakpoint() {
        let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/../../build-aux/fake-dap.py");
        let mut adapters = vec![vec!["python3".to_string(), fake.to_string()]];
        match crate::debug::adapter(&Default::default(), "rust") {
            Ok((_, installed)) => adapters.push(installed),
            Err(e) => eprintln!("{e}: only the scripted adapter is tested"),
        }
        let source = "fn double(value: i32) -> i32 {\n    let twice = value * 2;\n    twice\n}\n\nfn main() {\n    println!(\"total {}\", double(21));\n}\n
#[cfg(test)]
mod tests {
    #[test]
    fn doubles() {
        let nothing: Option<String> = None;
        let four = super::double(2);
        assert_eq!(four, 5, \"{nothing:?}\");
    }

    #[test]
    fn doubles_nothing() {}
}
";
        for adapter in adapters {
            let root = tempfile::tempdir().unwrap();
            let cache = tempfile::tempdir().unwrap();
            let link = cache.path().join("vault");
            std::os::unix::fs::symlink(root.path(), &link).unwrap();
            let write = |rel: &str, text: &str| {
                let path = root.path().join(rel);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            };
            write(
                "demo/Cargo.toml",
                "[package]\nname = \"accent-debugged\"\nversion = \"1.2.3\"\nedition = \"2024\"\n[workspace]\n",
            );
            write("demo/src/main.rs", source);
            let mut config = VaultConfig::default();
            config.debug.adapters = [("rust".to_string(), adapter)].into();
            let index = cache.path().join("index.db");
            let (vault, events) = Vault::open_at(&link, &index, config).unwrap();
            let launch = Launch {
                program: "demo/src/main.rs".to_string(),
                language: "rust".to_string(),
                test: None,
                args: vec!["a b".to_string()],
                breakpoints: vec![("demo/src/main.rs".to_string(), vec![Breakpoint::at(1)])],
                exceptions: Vec::new(),
            };
            let wait = |task| accent_lsp::runtime().block_on(task);

            let started = vault.debug_start(1, &launch);
            next(&events, 1, |n| *n == News::Building);
            next(
                &events,
                1,
                |n| matches!(n, News::Output { text, .. } if text.contains("Compiling")),
            );
            let News::Exceptions(offered) = next(&events, 1, |n| matches!(n, News::Exceptions(_)))
            else {
                unreachable!()
            };
            let offered: Vec<_> = offered.iter().map(|e| (e.label.as_str(), e.on)).collect();
            assert_eq!(offered, [("Rust Panics", true)]);
            let (mut program, reason, thread) = stopped(&vault, &events, 1);
            assert_eq!(reason, "breakpoint");
            wait(started).unwrap();
            accent_lsp::runtime().block_on(async {
                let calls = vault.debug_stack(1, thread).await.unwrap();
                let top = &calls[0];
                assert!(top.name.ends_with("::double"), "{top:?}");
                assert_eq!(
                    (top.path.as_deref(), top.pos.line),
                    (Some("demo/src/main.rs"), 1)
                );
                assert_eq!(
                    calls.last().unwrap().path,
                    None,
                    "glibc's source is not here"
                );
                let scopes = vault.debug_scopes(1, top.id).await.unwrap();
                let cheap: Vec<_> = scopes.iter().filter(|s| !s.expensive).collect();
                assert_eq!((cheap.len(), cheap[0].name.as_str()), (1, "Locals"));
                let locals = vault.debug_variables(1, cheap[0].reference).await.unwrap();
                assert!(
                    locals.iter().any(|v| v.name == "value" && v.value == "21"),
                    "{locals:?}"
                );
            });
            // Its terminal changes size, which is no reason to pause.
            let resized = ["-WINCH", &program.id().to_string()];
            let sent = std::process::Command::new("kill").args(resized).status();
            assert!(sent.unwrap().success());
            wait(vault.debug_continue(1, thread)).unwrap();
            let ended = next(&events, 1, |n| matches!(n, News::Ended { .. }));
            assert_eq!(
                ended,
                News::Ended {
                    code: Some(0),
                    error: None
                }
            );
            assert!(program.wait().unwrap().success());

            let mut tested = Launch {
                test: Some("tests::doubles".to_string()),
                breakpoints: Vec::new(),
                ..launch.clone()
            };
            let started = vault.debug_start(2, &tested);
            let (mut program, reason, thread) = stopped(&vault, &events, 2);
            assert_eq!(reason, "panic");
            wait(started).unwrap();
            let threads = accent_lsp::runtime().block_on(vault.debug_threads(2));
            let threads = threads.unwrap();
            assert!(threads.iter().any(|t| t.id == thread), "{threads:?}");
            let calls = accent_lsp::runtime().block_on(vault.debug_stack(2, thread));
            let calls = calls.unwrap();
            // The standard library's, where its source is installed, are not the vault's.
            let ours = |call: &&Frame| call.path.as_ref().is_some_and(|p| !p.starts_with('/'));
            let ours = calls.iter().find(ours).unwrap();
            assert!(ours.name.contains("tests::doubles"), "{ours:?}");
            assert_eq!(ours.pos.line, 15);
            let locals = accent_lsp::runtime().block_on(async {
                let scopes = vault.debug_scopes(2, ours.id).await.unwrap();
                let locals = vault.debug_variables(2, scopes[0].reference).await;
                locals.unwrap()
            });
            // The scripted adapter has none here, and lldb 18 no reader of enums.
            let nothing = locals.iter().find(|v| v.name == "nothing");
            assert!(
                nothing.is_none_or(|v| !v.value.starts_with("Some")),
                "{nothing:?}"
            );
            wait(vault.debug_continue(2, thread)).unwrap();
            let ended = next(&events, 2, |n| matches!(n, News::Ended { .. }));
            assert!(
                matches!(
                    ended,
                    News::Ended {
                        code: Some(101),
                        ..
                    }
                ),
                "{ended:?}"
            );
            assert_eq!(program.wait().unwrap().code(), Some(101));
            tested.test = Some("tests::triples".to_string());
            let refused = wait(vault.debug_start(3, &tested)).unwrap_err();
            assert!(refused.to_string().contains("no test"), "{refused}");

            write("demo/src/main.rs", "fn main() { nothing() }\n");
            let refused = wait(vault.debug_start(4, &launch)).unwrap_err();
            assert_eq!(refused.to_string(), "the build failed");
            next(
                &events,
                4,
                |n| matches!(n, News::Output { text, .. } if text.contains("cannot find function `nothing`")),
            );

            // A build script that never ends, which a Stop takes with cargo.
            write("demo/src/main.rs", source);
            write(
                "demo/build.rs",
                "fn main() {\n    std::fs::write(\"pid\", std::process::id().to_string()).unwrap();\n    std::thread::sleep(std::time::Duration::from_secs(600));\n}\n",
            );
            let started = vault.debug_start(5, &launch);
            let pid = root.path().join("demo/pid");
            let read = || std::fs::read_to_string(&pid).unwrap_or_default();
            assert!(poll_until(|| !read().is_empty(), Duration::from_secs(60)));
            wait(vault.debug_stop(5)).unwrap();
            assert!(matches!(
                wait(started),
                Err(Error::Core(accent_core::Error::Cancelled))
            ));
            let script = PathBuf::from("/proc").join(read());
            assert!(
                poll_until(|| !script.join("exe").exists(), Duration::from_secs(10)),
                "the build outlived its Stop"
            );
        }
    }
}
