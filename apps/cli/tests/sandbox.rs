//! `accent-cli sandbox` as an agent meets it: a real bubblewrap around a real shell, which sees
//! the folders `agent_dirs` lists and nothing else accent keeps, skipped where bubblewrap does
//! not run, as on a host whose user namespaces are off. What it refuses, and what `attach` runs
//! sandboxed, plainly or not at all, is held everywhere.

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// A vault with a shown and a hidden folder and a repository, beside scratch XDG folders, a
/// held terminal's socket and a runtime folder, all under one short folder in `/tmp`, and a home
/// folder outside it ([`home`]).
struct Scratch(PathBuf);

/// The scratch's home folder, with accent's cache and sessions, merl's and the Flatpak's: outside
/// `/tmp`, whose mask would hide them whether the sandbox masks them or not.
fn home(dir: &Path) -> PathBuf {
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(dir.file_name().unwrap())
}

/// Where that home folder is once it is a link ([`Scratch::behind_links`]).
fn real_home(dir: &Path) -> PathBuf {
    home(dir).with_extension("real")
}

/// Delete the scratch at `dir` and its home folder, a link or not.
fn gone(dir: &Path) {
    let _ = std::fs::remove_file(home(dir));
    for d in [dir, &home(dir), &real_home(dir)] {
        let _ = std::fs::remove_dir_all(d);
    }
}

fn write_in(base: &Path, rel: &str, text: &str) {
    let path = base.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

impl Scratch {
    fn new(name: &str, dirs: Option<&str>) -> Scratch {
        let dir = PathBuf::from(format!("/tmp/accent-sbx-{}-{name}", std::process::id()));
        gone(&dir);
        let write = |rel: &str, text: &str| write_in(&dir, rel, text);
        write("vault/Public/p.md", "shown\n");
        write("vault/Private/s.md", "hidden\n");
        write("vault/root.md", "hidden\n");
        write("vault/.git/HEAD", "ref: refs/heads/main\n");
        write("tmp/accent-1000/hold-3.sock", "");
        write("runtime/bus", "");
        std::fs::create_dir(dir.join("hold")).unwrap();
        let h = home(&dir);
        let flatpak = h.join(".var/app/io.github.stroblme.Accent");
        write_in(&h, "state/accent/0123.json", "a session\n");
        write_in(&flatpak, ".local/state/accent/0123.json", "a session\n");
        for base in [&h, &flatpak] {
            write_in(base, "cache/accent/0123.db", "the whole vault's index\n");
            write_in(base, "cache/merl/0123/index", "every note\n");
        }
        let root = dir.join("vault").canonicalize().unwrap();
        let config = match dirs {
            Some(dirs) => format!(
                "[vaults.{:?}]\nagent_dirs = {dirs}\n",
                root.to_str().unwrap()
            ),
            None => String::new(),
        };
        write("config/accent/config.toml", &config);
        Scratch(dir)
    }

    /// The same scratch as a dotfile manager and a full disk make it: the home folder and the
    /// vault's repository, moved above it, behind links, and `config.toml` one into the home folder.
    fn behind_links(self) -> Scratch {
        let h = home(&self.0);
        std::fs::rename(&h, real_home(&self.0)).unwrap();
        symlink(real_home(&self.0), &h).unwrap();
        self.keep_config_at(&h.join("config.toml"));
        write_in(&h, "repo/HEAD", "ref: refs/heads/main\n");
        symlink(h.join("repo"), self.0.join(".git")).unwrap();
        self
    }

    /// `config.toml` at `kept`, and a link to it in accent's config folder.
    fn keep_config_at(&self, kept: &Path) {
        std::fs::copy(self.config(), kept).unwrap();
        std::fs::remove_file(self.config()).unwrap();
        symlink(kept, self.config()).unwrap();
    }

    /// `accent-cli sandbox` running `argv` on the vault.
    fn run(&self, argv: &[&str]) -> Output {
        self.cli(&["sandbox", "--vault"])
            .arg(self.0.join("vault"))
            .arg("--")
            .args(argv)
            .output()
            .unwrap()
    }

    /// `accent-cli` with `args`, on the scratch folders.
    fn cli(&self, args: &[&str]) -> Command {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_accent-cli"));
        cli.args(args)
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_CACHE_HOME", home(&self.0).join("cache"))
            .env("XDG_STATE_HOME", home(&self.0).join("state"))
            .env("XDG_RUNTIME_DIR", self.0.join("runtime"))
            .env("TMPDIR", self.0.join("tmp"))
            .env("HOME", home(&self.0))
            .stdin(Stdio::null());
        cli
    }

    fn config(&self) -> PathBuf {
        self.0.join("config/accent/config.toml")
    }

    /// The exit code of `attach` given `flags` and a line writing `ran` into the vault, whether it
    /// did, and what `attach` said, waiting for the command to end.
    fn attach(&self, id: &str, flags: &[&str]) -> (Option<i32>, bool, String) {
        let ran = self.0.join("vault/ran");
        let _ = std::fs::remove_file(&ran);
        let mut attach = self
            .cli(&["attach", "--cwd"])
            .arg(self.0.join("vault"))
            .args(flags)
            .args(["--run", ": > ran", id])
            // Beside the scratch's made-up holder.
            .env("TMPDIR", self.0.join("hold"))
            .env("SHELL", "/bin/sh")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Held open, as a tab's pty is: the end of input is a detach.
        let _input = attach.stdin.take();
        let out = attach.wait_with_output().unwrap();
        let said = [out.stdout, out.stderr].concat();
        let said = String::from_utf8_lossy(&said).into_owned();
        (out.status.code(), ran.exists(), said)
    }

    /// The scope is not the agent's to widen: `config.toml` reads as it is, and is not written.
    fn cannot_widen(&self) {
        let config = self.config();
        let widen = format!("echo 'agent_dirs = []' > {}", config.display());
        assert!(!self.run(&["/bin/sh", "-c", &widen]).status.success());
        let read = self.sh(&format!("cat {}", config.display()));
        assert!(read.contains("Public"), "{read}");
        assert_eq!(std::fs::read_to_string(&config).unwrap(), read);
    }

    /// What `sh -c line` prints in the sandbox, failing the test if it fails.
    fn sh(&self, line: &str) -> String {
        let out = self.run(&["/bin/sh", "-c", line]);
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        let why = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{line}: {said} {why}");
        said
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        gone(&self.0);
    }
}

fn bwrap_runs() -> bool {
    let runs = Command::new("bwrap")
        .args([
            "--dev-bind",
            "/",
            "/",
            "--unshare-pid",
            "--proc",
            "/proc",
            "true",
        ])
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !runs {
        eprintln!("skipped: bubblewrap does not run here");
    }
    runs
}

#[test]
fn a_sandbox_shows_the_scope_alone() {
    if !bwrap_runs() {
        return;
    }
    shows_the_scope_alone(&Scratch::new("scope", Some(r#"["Public"]"#)));
}

/// bubblewrap follows an absolute link outside its new root, so each mask goes over what a link
/// leads to, and `config.toml` is read-only wherever it is.
#[test]
fn a_sandbox_masks_what_is_behind_links() {
    if !bwrap_runs() {
        return;
    }
    let s = Scratch::new("links", Some(r#"["Public"]"#)).behind_links();
    shows_the_scope_alone(&s);
    let repo = home(&s.0).join("repo/HEAD");
    assert!(
        !s.run(&["/bin/cat", repo.to_str().unwrap()])
            .status
            .success()
    );
}

/// A `config.toml` that is a link into a folder the agent is shown and may write.
#[test]
fn a_scope_kept_in_a_shown_folder_is_not_the_agents_to_widen() {
    if !bwrap_runs() {
        return;
    }
    let s = Scratch::new("shown", Some(r#"["Public"]"#));
    s.keep_config_at(&s.0.join("vault/Public/config.toml"));
    s.cannot_widen();
    s.sh("echo made > Public/new.md");
}

fn shows_the_scope_alone(s: &Scratch) {
    let x = &s.0;
    assert_eq!(
        s.sh("pwd; ls -A"),
        format!("{}\nPublic\n", x.join("vault").display())
    );
    assert_eq!(s.sh("cat Public/p.md"), "shown\n");
    for gone in ["Private/s.md", "root.md", ".git/HEAD"] {
        assert!(
            !s.run(&["/bin/cat", gone]).status.success(),
            "{gone} was read"
        );
    }
    // A held terminal's socket, the session's runtime folder, sessions, the index and the ghost
    // text's, the Flatpak's too, are gone; the index the agent's MCP server makes is its own.
    let h = home(x);
    let listed = s.sh(&format!(
        "ls -A {0}/tmp {0}/runtime {1}/state/accent {1}/cache/accent {1}/cache/merl \
         {2}/cache/accent {2}/.local/state/accent {2}/cache/merl 2>&1; true",
        x.display(),
        h.display(),
        h.join(".var/app/io.github.stroblme.Accent").display()
    ));
    assert!(
        !listed.contains("hold-3") && !listed.contains("bus") && !listed.contains("0123"),
        "{listed}"
    );
    s.sh("echo made > Public/new.md");
    assert_eq!(
        std::fs::read_to_string(x.join("vault/Public/new.md")).unwrap(),
        "made\n"
    );
    s.sh("echo made > \"$XDG_CACHE_HOME/accent/agent.db\"");
    let agent: Vec<_> = std::fs::read_dir(h.join("cache/accent/agent"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(agent.len(), 1);
    assert!(agent[0].path().join("agent.db").exists());
    s.cannot_widen();

    // Inside, MCP serves jobs, the files showing nothing more than the scope.
    let mcp = s.run(&[
        env!("CARGO_BIN_EXE_accent-cli"),
        "mcp",
        "--vault",
        x.join("vault").to_str().unwrap(),
        "--allow-jobs",
    ]);
    let said = String::from_utf8_lossy(&mcp.stderr);
    assert!(!said.contains("--allow-jobs is refused"), "{said}");
}

/// Without a limit, without a config.toml that parses, and without bubblewrap.
#[test]
fn a_sandbox_that_cannot_be_kept_runs_nothing() {
    let refused = |out: Output, why: &str| {
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success() && said.contains(why), "{said}");
    };
    let touch = ["/bin/sh", "-c", "touch ran"];
    let s = Scratch::new("none", None);
    refused(s.run(&touch), "agent_dirs");
    std::fs::write(s.config(), "agent_dirs = [").unwrap();
    refused(s.run(&touch), "parse error");
    assert!(!s.0.join("vault/ran").exists());

    let s = Scratch::new("nobwrap", Some("[]"));
    let mut cli = s.cli(&["sandbox", "--vault"]);
    cli.arg(s.0.join("vault")).arg("--").args(touch);
    refused(cli.env("PATH", "/nonexistent").output().unwrap(), "bwrap");
    assert!(!s.0.join("vault/ran").exists());
}

/// `attach --sandbox-if-limited`, a remote window's, runs plainly only where this machine's config
/// says there is no limit, and `--sandbox`, a window's here, never does.
#[test]
fn an_attach_runs_plainly_only_without_a_limit() {
    if !Path::new("/dev/ptmx").exists() {
        return eprintln!("skipped: no /dev/ptmx here");
    }
    let s = Scratch::new("attach", None);
    assert_eq!(s.attach("a1", &["--sandbox-if-limited"]).0, Some(0));
    assert!(s.attach("a2", &["--sandbox-if-limited"]).1);

    // The window's config limits it, and this file, another one as in the Flatpak, does not.
    let (code, ran, said) = s.attach("a3", &["--sandbox"]);
    assert!(code != Some(0) && !ran, "{said}");
    assert!(said.contains("sets no agent_dirs"), "{said}");

    for broken in ["agent_dirs = [", "[vaults.x]\nagent_dirs = 1\n"] {
        std::fs::write(s.config(), broken).unwrap();
        let (code, ran, said) = s.attach("a4", &["--sandbox-if-limited"]);
        assert!(code == Some(254) && !ran, "{said}");
        assert!(
            said.contains("parse error") || said.contains("invalid type"),
            "{said}"
        );
    }
    // Moved aside, as accent does with one that does not parse as it starts.
    std::fs::rename(s.config(), s.config().with_extension("toml.broken")).unwrap();
    let (code, ran, said) = s.attach("a5", &["--sandbox-if-limited"]);
    assert!(code == Some(254) && !ran, "{said}");

    // Limited, to nothing or to a folder: the vault's own root is out of reach, whether bubblewrap
    // runs here, and with it the command, or not.
    let runs = bwrap_runs();
    for dirs in ["[]", r#"["Public"]"#] {
        let s = Scratch::new("limited", Some(dirs));
        let (code, ran, said) = s.attach("a6", &["--sandbox-if-limited"]);
        assert!(!ran && (code == Some(0)) == runs, "{dirs}: {said}");
    }
}

#[test]
fn an_empty_scope_shows_an_empty_vault() {
    if !bwrap_runs() {
        return;
    }
    let s = Scratch::new("empty", Some("[]"));
    assert_eq!(s.sh("ls -A"), "");
}
