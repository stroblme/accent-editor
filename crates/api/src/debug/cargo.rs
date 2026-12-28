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
    /// Cargo's flag for a target that runs, `None` for a library, a bench and a build script.
    fn flag(&self) -> Option<String> {
        let kind = self.kind.first()?;
        matches!(kind.as_str(), "bin" | "example" | "test").then(|| format!("--{kind}"))
    }
}

/// A program of a package: the command cargo runs it by, `run` or `test`, the arguments that name
/// it there, and the folder it runs in, the workspace's as the reader's own `cargo run` there or
/// the package's, where cargo runs tests.
struct Program {
    command: &'static str,
    select: Vec<String>,
    cwd: PathBuf,
    target_directory: PathBuf,
}

/// The program of `package` that `file` belongs to: its own where cargo names it, else that of
/// the folder it is in (`examples/show/main.rs`), else the only one, or the one `cargo run`
/// takes.
fn target<'a>(package: &'a Package, file: &Path) -> Result<&'a Target> {
    let own = package.targets.iter().filter(|t| t.flag().is_some());
    if let Some(target) = own.clone().find(|t| t.src_path == file) {
        return Ok(target);
    }
    let source = package.manifest_path.with_file_name("src");
    let folder = own.clone().find(|t| {
        let folder = t
            .src_path
            .parent()
            .filter(|_| t.src_path.ends_with("main.rs"));
        folder.is_some_and(|folder| folder != source && file.starts_with(folder))
    });
    if let Some(target) = folder {
        return Ok(target);
    }
    let programs: Vec<&Target> = own.filter(|t| t.kind[0] == "bin").collect();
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

/// The program `file` belongs to, as cargo reads the package it is in.
async fn program(file: &Path) -> Result<Program> {
    let folder = file.parent().unwrap_or(file);
    let mut metadata = tool("cargo", folder)?;
    metadata.args(["metadata", "--no-deps", "--format-version", "1"]);
    let metadata: Metadata = serde_json::from_str(&answer(metadata).await?)
        .map_err(|e| Error::Language(format!("cannot read what cargo says: {e}")))?;
    let inside = |p: &&Package| {
        p.manifest_path
            .parent()
            .is_some_and(|dir| file.starts_with(dir))
    };
    let package = metadata
        .packages
        .iter()
        .filter(inside)
        .max_by_key(|p| p.manifest_path.components().count())
        .ok_or_else(|| Error::Language("no package of the workspace holds this file".into()))?;
    let target = target(package, file)?;
    let (command, cwd) = match (target.kind[0].as_str(), package.manifest_path.parent()) {
        ("test", Some(folder)) => ("test", folder.to_path_buf()),
        _ => ("run", metadata.workspace_root),
    };
    Ok(Program {
        command,
        select: vec![
            "--package".to_string(),
            package.name.clone(),
            target.flag().unwrap_or_default(),
            target.name.clone(),
        ],
        cwd,
        target_directory: metadata.target_directory,
    })
}

/// How `file`'s program runs without its debugger, and from where: cargo builds it first.
pub(super) async fn command(file: &Path) -> Result<super::Command> {
    let program = program(file).await?;
    let cargo = tool("cargo", &program.cwd)?;
    let mut args = vec![cargo.as_std().get_program().to_string_lossy().into_owned()];
    args.push(program.command.to_string());
    args.extend(program.select);
    Ok(super::Command {
        args,
        cwd: program.cwd.to_string_lossy().into_owned(),
    })
}

/// Build the program `file` belongs to, each line cargo says of it to `said`: the arguments
/// lldb-dap is to launch it with.
pub(super) async fn build(file: PathBuf, said: impl FnMut(String)) -> Result<Value> {
    let program = program(&file).await?;
    let mut build = tool("cargo", &program.cwd)?;
    match program.command {
        "test" => build.args(["test", "--no-run"]),
        _ => build.arg("build"),
    };
    build
        .arg("--message-format=json-render-diagnostics")
        .args(&program.select);
    let (succeeded, printed) = run(build, said).await?;
    // Building a test names the package's programs as well, which it may run.
    let executable = printed
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| message["profile"]["test"] == (program.command == "test"))
        .find_map(|message| message["executable"].as_str().map(PathBuf::from));
    let Some(executable) = executable.filter(|_| succeeded) else {
        return Err(Error::Language("the build failed".to_string()));
    };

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
    let mut commands = vec![format!("command script import \"{}\"", script.display())];
    // The types they read, a file of its own before Rust 1.98.
    let types = library.join("etc/lldb_commands");
    if types.is_file() {
        commands.push(format!("command source -s 1 \"{}\"", types.display()));
    }
    // The standard library's calls name its sources as they were built; `rust-src` has them here.
    let commit = line("commit-hash: ").unwrap_or_default();
    let sources = json!([format!("/rustc/{commit}"), library.join("src/rust")]);

    let host = line("host: ").unwrap_or_default();
    let environment = environment(&program, &executable, host).await;
    Ok(json!({
        "name": "accent",
        "program": executable,
        "args": [],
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

/// What `cargo run` adds to the environment of `program`, built as `executable`, as `KEY=value`:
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
    let mut cargo = tool("cargo", &program.cwd)?;
    cargo
        .args([program.command, "--quiet", "--config", &runner])
        .args(&program.select);
    let printed = answer(cargo).await?;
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
    use crate::debug::{Breakpoint, Launch, News};
    use crate::tests::{poll_until, wait_for};
    use crate::{Event, Vault, VaultConfig};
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

    /// The next of session `id`'s news that `want` takes.
    fn next(events: &Receiver<Event>, id: u64, want: fn(&News) -> bool) -> News {
        let ours =
            |e: &Event| matches!(e, Event::Debug { session, news } if *session == id && want(news));
        match wait_for(events, ours, Duration::from_secs(60)) {
            Some(Event::Debug { news, .. }) => news,
            e => panic!("{e:?}"),
        }
    }

    /// A program built and debugged from start to end, under the scripted adapter and under
    /// lldb-dap where it is installed, then one that does not build, and one stopped as it is
    /// built.
    #[test]
    fn a_rust_program_is_built_and_pauses_at_a_breakpoint() {
        let fake = concat!(env!("CARGO_MANIFEST_DIR"), "/../../build-aux/fake-dap.py");
        let mut adapters = vec![vec!["python3".to_string(), fake.to_string()]];
        match crate::debug::adapter(&Default::default(), "rust") {
            Ok((_, installed)) => adapters.push(installed),
            Err(e) => eprintln!("{e}: only the scripted adapter is tested"),
        }
        let source = "fn double(value: i32) -> i32 {\n    let twice = value * 2;\n    twice\n}\n\nfn main() {\n    println!(\"total {}\", double(21));\n}\n";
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
            let News::Terminal {
                seq,
                args,
                cwd,
                env,
            } = next(&events, 1, |n| matches!(n, News::Terminal { .. }))
            else {
                unreachable!()
            };
            let version = ("CARGO_PKG_VERSION".to_string(), "1.2.3".to_string());
            assert!(env.contains(&version), "{env:?}");
            assert_eq!(
                Path::new(&cwd),
                root.path().join("demo").canonicalize().unwrap()
            );
            let mut program = std::process::Command::new(&args[0])
                .args(&args[1..])
                .current_dir(cwd)
                .envs(env)
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            wait(vault.debug_answer(1, seq, Some(program.id()))).unwrap();
            let News::Stopped { thread, reason, .. } =
                next(&events, 1, |n| matches!(n, News::Stopped { .. }))
            else {
                unreachable!()
            };
            assert_eq!(reason, "breakpoint");
            wait(started).unwrap();
            accent_lsp::runtime().block_on(async {
                let calls = vault.debug_stack(1, thread.unwrap()).await.unwrap();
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
            wait(vault.debug_continue(1, thread.unwrap())).unwrap();
            let ended = next(&events, 1, |n| matches!(n, News::Ended { .. }));
            assert_eq!(
                ended,
                News::Ended {
                    code: Some(0),
                    error: None
                }
            );
            assert!(program.wait().unwrap().success());

            write("demo/src/main.rs", "fn main() { nothing() }\n");
            let refused = wait(vault.debug_start(2, &launch)).unwrap_err();
            assert_eq!(refused.to_string(), "the build failed");
            next(
                &events,
                2,
                |n| matches!(n, News::Output { text, .. } if text.contains("cannot find function `nothing`")),
            );

            // A build script that never ends, which a Stop takes with cargo.
            write("demo/src/main.rs", source);
            write(
                "demo/build.rs",
                "fn main() {\n    std::fs::write(\"pid\", std::process::id().to_string()).unwrap();\n    std::thread::sleep(std::time::Duration::from_secs(600));\n}\n",
            );
            let started = vault.debug_start(3, &launch);
            let pid = root.path().join("demo/pid");
            let read = || std::fs::read_to_string(&pid).unwrap_or_default();
            assert!(poll_until(|| !read().is_empty(), Duration::from_secs(60)));
            wait(vault.debug_stop(3)).unwrap();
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
