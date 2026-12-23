//! `accent-cli mcp` as a client meets it: a real process, spoken to in JSON-RPC lines on its
//! stdin, in both of the protocol's lifecycles, and gone once its stdin is.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine;
use serde_json::{Value, json};

/// Create an isolated vault with an external symlink and private index, config, and cache directories.
struct Scratch {
    dir: PathBuf,
    /// The server's `TMPDIR`, which a job's stop socket goes in: short and under `/tmp` whatever
    /// the caller's `TMPDIR` is, as a unix socket's path is at most 108 bytes.
    tmp: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Scratch {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("accent-mcp-{}-{name}", std::process::id()));
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let tmp = PathBuf::from(format!("/tmp/accent-mcp-{}-{n}", std::process::id()));
        for left in [&dir, &tmp] {
            let _ = std::fs::remove_dir_all(left);
        }
        std::fs::create_dir_all(&tmp).unwrap();
        for sub in [
            "vault/Templates",
            "outside",
            "config",
            "cache",
            "state",
            "home",
        ] {
            std::fs::create_dir_all(dir.join(sub)).unwrap();
        }
        let write = |rel: &str, text: &str| std::fs::write(dir.join(rel), text).unwrap();
        write(
            "vault/a.md",
            "# Title\nintro\n## Part\nbody about kumquat [[b]]\n",
        );
        write("vault/b.md", "#tag\nsee [[a#Part]]\n");
        write(
            "vault/Templates/Day.md",
            "---\naccent-target: Days/{{title}}.md\n---\n# Made\n",
        );
        write("outside/secret.md", "secret kumquat\n");
        std::os::unix::fs::symlink(dir.join("outside"), dir.join("vault/link")).unwrap();
        Scratch { dir, tmp }
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.dir.join("vault").join(rel)).unwrap()
    }

    fn exists(&self, rel: &str) -> bool {
        self.dir.join(rel).exists()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
        let _ = std::fs::remove_dir_all(&self.tmp);
    }
}

/// The server process and its pipe ends.
struct Client {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Client {
    fn start(scratch: &Scratch, args: &[&str]) -> Client {
        Client::start_with(scratch, args, &[])
    }

    /// [`start`](Self::start) with these variables set as well.
    fn start_with(scratch: &Scratch, args: &[&str], env: &[(&str, &std::ffi::OsStr)]) -> Client {
        Client::start_as(
            env!("CARGO_BIN_EXE_accent-cli").as_ref(),
            scratch,
            args,
            env,
        )
    }

    /// [`start_with`](Self::start_with) of the `accent-cli` at `exe`.
    fn start_as(
        exe: &std::path::Path,
        scratch: &Scratch,
        args: &[&str],
        env: &[(&str, &std::ffi::OsStr)],
    ) -> Client {
        let mut child = Command::new(exe)
            .arg("mcp")
            .arg("--vault")
            .arg(scratch.dir.join("vault"))
            .arg("--db")
            .arg(scratch.dir.join("index.db"))
            .args(args)
            .env("XDG_CONFIG_HOME", scratch.dir.join("config"))
            .env("XDG_CACHE_HOME", scratch.dir.join("cache"))
            .env("XDG_STATE_HOME", scratch.dir.join("state"))
            .env("TMPDIR", &scratch.tmp)
            // A held terminal runs `$SHELL` under `$HOME` from this environment: a plain `sh` in
            // a scratch home, never the developer's shell and its startup files.
            .env("SHELL", "/bin/sh")
            .env("HOME", scratch.dir.join("home"))
            .env_remove("ENV")
            // A test never draws on the screen it runs on: `render_diagram` finds no display.
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("GDK_BACKEND", "x11")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("accent-cli must be built");
        Client {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
            id: 0,
        }
    }

    /// The 2025-11-25 lifecycle: `initialize`, then the notification that ends it.
    fn initialize(&mut self) -> Value {
        let init = self.ask(
            "initialize",
            json!({"protocolVersion": "2025-11-25", "capabilities": {},
                   "clientInfo": {"name": "test", "version": "0"}}),
        );
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        init
    }

    fn send(&mut self, msg: Value) {
        let input = self.input.as_mut().unwrap();
        writeln!(input, "{msg}").unwrap();
        input.flush().unwrap();
    }

    /// Send a request and read until its response arrives.
    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(
                self.output.read_line(&mut line).unwrap() > 0,
                "the server closed its stdout"
            );
            let msg: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("not JSON on stdout: {line:?} {e}"));
            if msg["id"] == id {
                return msg;
            }
        }
    }

    /// Extract a tool response's text blocks and error flag.
    fn call(&mut self, tool: &str, args: Value) -> (Vec<String>, bool) {
        let msg = self.ask("tools/call", json!({"name": tool, "arguments": args}));
        let result = &msg["result"];
        let texts = result["content"]
            .as_array()
            .unwrap_or_else(|| panic!("no content: {msg}"))
            .iter()
            .map(|c| c["text"].as_str().unwrap_or_default().to_string())
            .collect();
        (texts, result["isError"] == true)
    }

    /// Close stdin and wait for the server to exit.
    fn close(mut self) {
        drop(self.input.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait().unwrap() {
                assert!(status.success(), "mcp exited with {status}");
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        panic!("mcp outlived its stdin");
    }
}

#[test]
fn jobs_survive_mcp_disconnect_and_offer_paged_output() {
    let scratch = Scratch::new("jobs");
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (started, error) = client.call(
        "start_job",
        json!({"cwd": "", "argv": ["/bin/sh", "-c", "printf 'first\\n'; sleep 3; printf 'second\\n'"]}),
    );
    assert!(!error, "{started:?}");
    let id = serde_json::from_str::<Value>(&started[0]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    client.close();

    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (listed, error) = client.call("list_jobs", json!({}));
    assert!(!error, "{listed:?}");
    assert!(listed[0].contains(&id));
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (read, error) = client.call("read_job", json!({"id": id, "offset": 0, "limit": 6}));
        assert!(!error, "{read:?}");
        let read: Value = serde_json::from_str(&read[0]).unwrap();
        if read["state"] == "exited" {
            assert_eq!(read["output"], "first\n");
            assert_eq!(read["next_offset"], 6);
            let (rest, error) =
                client.call("read_job", json!({"id": id, "offset": 6, "limit": 100}));
            assert!(!error, "{rest:?}");
            let rest: Value = serde_json::from_str(&rest[0]).unwrap();
            assert_eq!(rest["output"], "second\n");
            assert_eq!(rest["eof"], true);
            break;
        }
        assert!(Instant::now() < deadline, "job did not exit: {read}");
        std::thread::sleep(Duration::from_millis(50));
    }
    client.close();
}

/// A `TMPDIR` that puts a job's stop socket past a unix socket's 107 bytes is named in the error
/// `start_job` answers, rather than a job that never runs.
#[test]
fn a_job_whose_stop_socket_cannot_be_bound_is_refused() {
    let scratch = Scratch::new("job-long-tmp");
    let long = scratch.tmp.join("t".repeat(80));
    std::fs::create_dir_all(&long).unwrap();
    let env = [("TMPDIR", long.as_os_str())];
    let mut client = Client::start_with(&scratch, &["--allow-jobs"], &env);
    client.initialize();
    let (said, error) = client.call("start_job", json!({"cwd": "", "argv": ["/bin/true"]}));
    assert!(error, "{said:?}");
    assert!(
        said[0].contains("too long") && said[0].contains("TMPDIR"),
        "{said:?}"
    );
    client.close();
}

#[test]
fn terminal_survives_mcp_disconnect_and_accepts_input_on_reconnect() {
    let scratch = Scratch::new("terminal");
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (started, error) = client.call("start_terminal", json!({"cwd": ""}));
    assert!(!error, "{started:?}");
    let started: Value = serde_json::from_str(&started[0]).unwrap();
    let id = started["id"].as_str().unwrap().to_string();
    assert!(
        started["attach_command"]
            .as_str()
            .unwrap()
            .contains(" attach --existing --vault ")
    );
    assert!(
        started["attach_command"]
            .as_str()
            .unwrap()
            .ends_with(&format!(" '{id}'"))
    );
    assert_eq!(started["run_on"], "host");
    client.close();

    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (listed, error) = client.call("list_terminals", json!({}));
    assert!(!error, "{listed:?}");
    assert!(listed[0].contains(&id));
    let (sent, error) = client.call(
        "send_terminal",
        json!({"id": id, "input": "printf 'mcp-pty-ok\\n' > terminal-result; printf done\\n\n"}),
    );
    assert!(!error, "{sent:?}");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (read, error) = client.call("read_terminal", json!({"id": id, "offset": 0}));
        assert!(!error, "{read:?}");
        let read: Value = serde_json::from_str(&read[0]).unwrap();
        if scratch.exists("vault/terminal-result")
            && read["output"].as_str().unwrap().contains("done")
        {
            assert!(read["next_offset"].as_u64().unwrap() > 0);
            break;
        }
        assert!(Instant::now() < deadline, "terminal gave no output: {read}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (stopped, error) = client.call("stop_terminal", json!({"id": id}));
    assert!(!error, "{stopped:?}");
    client.close();
}

#[test]
fn stop_job_ends_the_process_group() {
    let scratch = Scratch::new("job-stop");
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (started, error) = client.call(
        "start_job",
        json!({"cwd": "", "argv": ["/bin/sh", "-c", "(sleep 2; printf leaked > marker) & wait"]}),
    );
    assert!(!error, "{started:?}");
    let id = serde_json::from_str::<Value>(&started[0]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (stopped, error) = client.call("stop_job", json!({"id": id}));
    assert!(!error, "{stopped:?}");
    let stopped: Value = serde_json::from_str(&stopped[0]).unwrap();
    assert_eq!(stopped["state"], "stopped");
    std::thread::sleep(Duration::from_millis(2300));
    assert!(
        !scratch.exists("vault/marker"),
        "a child escaped the stopped group"
    );
    client.close();
}

#[test]
fn stop_job_kills_a_descendant_that_ignores_term() {
    let scratch = Scratch::new("job-stubborn-child");
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (started, error) = client.call(
        "start_job",
        json!({"cwd": "", "argv": ["/bin/sh", "-c", "(trap '' TERM; printf ready > ready; sleep 2; printf leaked > marker) & wait"]}),
    );
    assert!(!error, "{started:?}");
    let id = serde_json::from_str::<Value>(&started[0]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let ready_by = Instant::now() + Duration::from_secs(2);
    while !scratch.exists("vault/ready") {
        assert!(Instant::now() < ready_by, "the descendant did not start");
        std::thread::sleep(Duration::from_millis(20));
    }
    let (stopped, error) = client.call("stop_job", json!({"id": id}));
    assert!(!error, "{stopped:?}");
    let stopped: Value = serde_json::from_str(&stopped[0]).unwrap();
    assert_eq!(stopped["state"], "stopped");
    std::thread::sleep(Duration::from_millis(2300));
    assert!(
        !scratch.exists("vault/marker"),
        "a TERM-ignoring child survived"
    );
    client.close();
}

#[test]
fn stale_running_job_is_interrupted_and_old_results_are_pruned() {
    let scratch = Scratch::new("job-reboot");
    let root = scratch.dir.join("vault").canonicalize().unwrap();
    let name = accent_api::ssh::hash_of(root.to_string_lossy().as_bytes());
    let base = scratch.dir.join("state/accent/jobs").join(name);
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&base)
        .unwrap();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    for (id, state, finished) in [
        ("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "running", None),
        (
            "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
            "exited",
            Some(now - 8 * 24 * 60 * 60),
        ),
    ] {
        let dir = base.join(id);
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        std::fs::write(dir.join("output.log"), "partial\n").unwrap();
        std::fs::write(
            dir.join("meta.json"),
            json!({"id": id, "cwd": "", "state": state, "started": now - 8 * 24 * 60 * 60,
                "finished": finished, "exit_code": null, "error": null,
                "socket": scratch.dir.join("missing.sock")})
            .to_string(),
        )
        .unwrap();
    }
    let incomplete = base.join("cccccccccccccccccccccccccccccccc");
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&incomplete)
        .unwrap();
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (listed, error) = client.call("list_jobs", json!({}));
    assert!(!error, "{listed:?}");
    let listed: Value = serde_json::from_str(&listed[0]).unwrap();
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["state"], "interrupted");
    assert!(!base.join("bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb").exists());
    client.close();
}

#[test]
fn job_output_is_capped_and_reports_truncation() {
    let scratch = Scratch::new("job-cap");
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (started, error) = client.call(
        "start_job",
        json!({"cwd": "", "argv": ["/bin/sh", "-c", "dd if=/dev/zero bs=1048576 count=17 2>/dev/null"]}),
    );
    assert!(!error, "{started:?}");
    let id = serde_json::from_str::<Value>(&started[0]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let (read, error) = client.call("read_job", json!({"id": id, "offset": 0, "limit": 10}));
        assert!(!error, "{read:?}");
        let read: Value = serde_json::from_str(&read[0]).unwrap();
        if read["state"] == "exited" {
            assert_eq!(read["truncated"], true);
            assert_eq!(read["base_offset"], 8388608);
            assert_eq!(read["gap"], 8388608);
            assert_eq!(read["next_offset"], 8388618);
            assert_eq!(read["output"].as_str().unwrap().len(), 10);
            let (last, error) = client.call(
                "read_job",
                json!({"id": id, "offset": 17825782, "limit": 10}),
            );
            assert!(!error, "{last:?}");
            let last: Value = serde_json::from_str(&last[0]).unwrap();
            assert_eq!(last["next_offset"], 17825792);
            assert_eq!(last["gap"], 0);
            assert_eq!(last["eof"], true);
            break;
        }
        assert!(Instant::now() < deadline, "job did not exit: {read}");
        std::thread::sleep(Duration::from_millis(50));
    }
    client.close();
}

#[test]
fn job_read_keeps_multibyte_characters_whole_at_small_page_limits() {
    let scratch = Scratch::new("job-utf8");
    let mut client = Client::start(&scratch, &["--allow-jobs"]);
    client.initialize();
    let (started, error) = client.call(
        "start_job",
        json!({"cwd": "", "argv": ["/bin/sh", "-c", "printf '€Z'"]}),
    );
    assert!(!error, "{started:?}");
    let id = serde_json::from_str::<Value>(&started[0]).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let (first, error) = client.call("read_job", json!({"id": id, "offset": 0, "limit": 1}));
        assert!(!error, "{first:?}");
        let first: Value = serde_json::from_str(&first[0]).unwrap();
        if first["state"] == "exited" {
            assert_eq!(first["output"], "€");
            assert_eq!(first["next_offset"], 3);
            let (rest, error) = client.call("read_job", json!({"id": id, "offset": 3, "limit": 1}));
            assert!(!error, "{rest:?}");
            let rest: Value = serde_json::from_str(&rest[0]).unwrap();
            assert_eq!(rest["output"], "Z");
            assert_eq!(rest["next_offset"], 4);
            break;
        }
        assert!(Instant::now() < deadline, "job did not exit: {first}");
        std::thread::sleep(Duration::from_millis(20));
    }
    client.close();
}

#[test]
fn jobs_require_opt_in_and_refuse_outside_cwd() {
    let scratch = Scratch::new("job-gates");
    let mut plain = Client::start(&scratch, &[]);
    plain.initialize();
    assert!(!names(&plain.ask("tools/list", json!({}))).contains(&"start_job".into()));
    assert!(!names(&plain.ask("tools/list", json!({}))).contains(&"start_terminal".into()));
    plain.close();

    let mut limited = Client::start(&scratch, &["--allow-jobs", "--read-only"]);
    limited.initialize();
    let tools = names(&limited.ask("tools/list", json!({})));
    assert!(tools.contains(&"list_jobs".into()));
    assert!(tools.contains(&"read_job".into()));
    assert!(tools.contains(&"list_terminals".into()));
    assert!(tools.contains(&"read_terminal".into()));
    assert!(!tools.contains(&"start_job".into()));
    assert!(!tools.contains(&"stop_job".into()));
    assert!(!tools.contains(&"start_terminal".into()));
    assert!(!tools.contains(&"send_terminal".into()));
    assert!(!tools.contains(&"stop_terminal".into()));
    limited.close();

    let mut allowed = Client::start(&scratch, &["--allow-jobs"]);
    allowed.initialize();
    // `--read-only` keeps exactly the tools that say they only read.
    let all = allowed.ask("tools/list", json!({}));
    let mut reading: Vec<String> = all["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["annotations"]["readOnlyHint"] == true)
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    reading.sort();
    assert_eq!(reading, tools);
    let (_, error) = allowed.call("start_job", json!({"cwd": "link", "argv": ["/bin/true"]}));
    assert!(error);
    let (_, error) = allowed.call("start_job", json!({"cwd": "", "argv": []}));
    assert!(error);
    allowed.close();
}

fn names(list: &Value) -> Vec<String> {
    let mut names: Vec<String> = list["result"]["tools"]
        .as_array()
        .unwrap_or_else(|| panic!("no tools: {list}"))
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    names.sort();
    names
}

const READ_TOOLS: [&str; 11] = [
    "explore",
    "list_backlinks",
    "list_dir",
    "list_tags",
    "missing_notes",
    "pdf_annotations",
    "read_note",
    "recent_changes",
    "render_diagram",
    "resolve_link",
    "search_notes",
];

#[test]
fn mcp_answers_after_initialize_and_holds_to_the_vault() {
    let scratch = Scratch::new("init");
    let mut c = Client::start(&scratch, &[]);
    let init = c.initialize();
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25", "{init}");

    let tools = names(&c.ask("tools/list", json!({})));
    for tool in READ_TOOLS {
        assert!(
            tools.contains(&tool.to_string()),
            "{tool} missing: {tools:?}"
        );
    }

    // The symlinked note says kumquat too, and is no part of the vault an agent is shown.
    let (hits, error) = c.call("search_notes", json!({"query": "kumquat"}));
    assert!(!error, "{hits:?}");
    let hits: Value = serde_json::from_str(&hits[0]).unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 1, "{hits}");
    assert_eq!(hits[0]["path"], "a.md");
    assert_eq!(hits[0]["line"], 4);
    // The shorter symlinked note ranks first; the limit counts only what is shown.
    let (hits, _) = c.call("search_notes", json!({"query": "kumquat", "limit": 1}));
    assert!(hits[0].contains(r#""path":"a.md""#), "{hits:?}");
    // A qualifier alone lists its files with no place in them, and one it cannot read says why.
    let (hits, error) = c.call("search_notes", json!({"query": "#tag"}));
    assert!(!error, "{hits:?}");
    let hits: Value = serde_json::from_str(&hits[0]).unwrap();
    assert_eq!(hits.as_array().unwrap().len(), 1, "{hits}");
    assert_eq!(
        (&hits[0]["path"], &hits[0]["line"]),
        (&json!("b.md"), &Value::Null)
    );
    assert_eq!(hits[0]["snippet"], "");
    let (said, error) = c.call("search_notes", json!({"query": "kind:pfd"}));
    assert!(error && said[0].contains("is not a kind"), "{said:?}");

    let (read, error) = c.call("read_note", json!({"path": "a.md", "heading": "part"}));
    assert!(!error, "{read:?}");
    let head: Value = serde_json::from_str(&read[0]).unwrap();
    assert!(head["etag"].is_string(), "{head}");
    assert_eq!(read[1], "body about kumquat [[b]]\n");

    for path in ["../a.md", "link/secret.md", "/etc/passwd", ".git/config"] {
        let (said, error) = c.call("read_note", json!({"path": path}));
        assert!(error, "{path} was read: {said:?}");
    }

    let (link, _) = c.call("resolve_link", json!({"target": "[[a#Part|here]]"}));
    assert_eq!(link[0], r#"{"line":3,"path":"a.md"}"#);
    c.close();
}

/// The 2026-07-28 lifecycle has no `initialize`: every request says its version and the client's
/// capabilities in its `_meta`.
#[test]
fn mcp_answers_a_client_that_never_initializes() {
    let scratch = Scratch::new("stateless");
    let mut c = Client::start(&scratch, &[]);
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28",
                      "io.modelcontextprotocol/clientCapabilities": {}});
    let list = c.ask("tools/list", json!({"_meta": meta}));
    let tools = names(&list);
    for tool in READ_TOOLS {
        assert!(
            tools.contains(&tool.to_string()),
            "{tool} missing: {tools:?}"
        );
    }
    let read = c.ask(
        "tools/call",
        json!({"name": "read_note", "arguments": {"path": "b.md"}, "_meta": meta}),
    );
    assert_eq!(read["result"]["content"][1]["text"], scratch.read("b.md"));
    c.close();
}

/// Writes reject stale etags and external symlink targets; overwrites require an etag.
#[test]
fn mcp_writes_only_over_what_it_read() {
    let scratch = Scratch::new("write");
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    assert_eq!(names(&c.ask("tools/list", json!({}))).len(), 14);

    let (read, _) = c.call("read_note", json!({"path": "a.md"}));
    let etag = serde_json::from_str::<Value>(&read[0]).unwrap()["etag"].clone();
    let patch = json!({"path": "a.md", "heading": "Part", "mode": "replace",
                       "content": "new body", "etag": etag});
    // Once the index is up, a write is in it by the time the call answers.
    c.call("search_notes", json!({"query": "kumquat"}));
    let (said, error) = c.call("patch_note", patch.clone());
    assert!(!error, "{said:?}");
    let patched = "# Title\nintro\n## Part\nnew body\n";
    assert_eq!(scratch.read("a.md"), patched);
    let (hits, _) = c.call("search_notes", json!({"query": "new body"}));
    assert!(hits[0].contains(r#""path":"a.md""#), "{hits:?}");
    let (said, error) = c.call("patch_note", patch);
    assert!(error && said[0].contains("changed since"), "{said:?}");
    assert_eq!(scratch.read("a.md"), patched);

    let (said, error) = c.call(
        "write_note",
        json!({"path": "new/n.md", "content": "fresh\n"}),
    );
    assert!(!error && said[0].contains(r#""created":true"#), "{said:?}");
    assert_eq!(scratch.read("new/n.md"), "fresh\n");
    let (said, error) = c.call("write_note", json!({"path": "a.md", "content": "gone\n"}));
    assert!(
        error,
        "an existing note was overwritten without its etag: {said:?}"
    );
    let (_, error) = c.call("write_note", json!({"path": "link/x.md", "content": "x"}));
    assert!(error && !scratch.exists("outside/x.md"));

    let (said, error) = c.call(
        "create_note_from_template",
        json!({"template": "Templates/Day.md"}),
    );
    assert!(!error, "{said:?}");
    assert_eq!(said[0], r#"{"created":true,"path":"Days/Day.md"}"#);
    assert_eq!(scratch.read("Days/Day.md"), "# Made\n");
    c.close();
}

/// No alias reaches into `.git`: a symlink to the folder, to a file in it or to a file not there
/// yet is refused for reads, for writes over what is there and for new files, as the plain path
/// is, and nothing in it is listed.
#[test]
fn mcp_keeps_out_of_git_through_any_alias() {
    let scratch = Scratch::new("git");
    let vault = scratch.dir.join("vault");
    std::fs::create_dir_all(vault.join(".git/hooks")).unwrap();
    let config = "[core]\n\tbare = false\n# quince\n";
    std::fs::write(vault.join(".git/config"), config).unwrap();
    let link = |target: &str, name: &str| {
        std::os::unix::fs::symlink(vault.join(target), vault.join(name)).unwrap()
    };
    link(".git", "g");
    link(".git/config", "cfg");
    link(".git/hooks/post-commit", "hook");
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    for path in ["g/config", "cfg"] {
        let (said, error) = c.call("read_note", json!({"path": path}));
        assert!(error, "{path} was read: {said:?}");
        let patch = json!({"path": path, "mode": "append", "content": "x"});
        let (said, error) = c.call("patch_note", patch);
        assert!(error, "{path} was patched: {said:?}");
        // The etag the file has, so that only the path stands between the write and the file.
        let m = std::fs::metadata(vault.join(".git/config")).unwrap();
        let mtime_ns = m.mtime() * 1_000_000_000 + m.mtime_nsec();
        let etag = format!("{mtime_ns}-{}-{}", m.size(), m.ino());
        let write = json!({"path": path, "content": "x", "etag": etag});
        let (said, error) = c.call("write_note", write);
        assert!(error, "{path} was written: {said:?}");
    }
    assert_eq!(scratch.read(".git/config"), config);
    for (path, lands) in [
        ("g/new.md", ".git/new.md"),
        ("hook", ".git/hooks/post-commit"),
    ] {
        let (said, error) = c.call("write_note", json!({"path": path, "content": "x"}));
        assert!(error, "{path} was made: {said:?}");
        assert!(!vault.join(lands).exists(), "{lands} was made");
    }

    let (said, _) = c.call("search_notes", json!({"query": "quince"}));
    assert_eq!(said[0], "[]");
    let (said, _) = c.call("list_dir", json!({}));
    for path in ["g", "cfg"] {
        let row = format!(r#""path":"{path}""#);
        assert!(!said[0].contains(&row), "{path} was listed: {said:?}");
    }
    c.close();
}

/// A tag that only a file a symlink brings in from outside carries is not listed, and one it
/// shares with the vault counts the vault's uses alone, every use once.
#[test]
fn list_tags_counts_only_the_files_it_shows() {
    let scratch = Scratch::new("tags");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join(rel), text).unwrap();
    write("vault/c.md", "#shared and #shared again\n");
    write("outside/tagged.md", "#outsider #shared\n");
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let (said, error) = c.call("list_tags", json!({}));
    assert!(!error, "{said:?}");
    assert_eq!(
        said[0],
        r#"[{"count":2,"tag":"shared"},{"count":1,"tag":"tag"}]"#
    );
    let (said, _) = c.call("list_tags", json!({"tag": "outsider"}));
    assert_eq!(said[0], "[]");
    c.close();
}

/// What a file a symlink brings in from outside writes is in no list or count: its highlights,
/// the notes it alone links to, its links in, its declarations and its templates; and a link
/// to it leads nowhere.
#[test]
fn mcp_counts_and_quotes_only_the_files_it_shows() {
    let scratch = Scratch::new("counts");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join(rel), text).unwrap();
    write("vault/p.pdf", "%PDF-1.4\n%%EOF\n");
    write(
        "vault/z.md",
        "[[p.pdf#page=2&selection=0,0,0,4|mine]]\n[[Later]]\n",
    );
    write(
        "outside/hl.md",
        "[[p.pdf#page=1&selection=0,0,0,5|secret quote]]\n[[Hidden]]\n[[a]]\n",
    );
    write("vault/y.md", "[[secret]]\n");
    write("vault/lib.rs", "fn tally() -> u8 {\n    1\n}\n");
    write("outside/ext.rs", "fn tally() -> u8 {\n    2\n}\n");
    write("vault/Templates/Plain.md", "# Plain\n");
    write("outside/tpl.md", "# Ext\n");
    std::os::unix::fs::symlink(
        scratch.dir.join("outside/tpl.md"),
        scratch.dir.join("vault/Templates/Ext.md"),
    )
    .unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    // The external highlight sorts first, and its quote stays with it.
    let (said, _) = c.call("pdf_annotations", json!({"path": "p.pdf"}));
    assert_eq!(
        said[0],
        r#"[{"line":1,"note":"z.md","page":2,"quote":"mine"}]"#
    );
    // `Hidden` sorts first too, and the one listed is the only one there is.
    let (said, _) = c.call("missing_notes", json!({"limit": 1}));
    assert_eq!(
        said,
        [r#"[{"linked_from":[{"line":2,"path":"z.md"}],"path":"Later.md"}]"#]
    );
    let (said, _) = c.call("explore", json!({"query": "a.md"}));
    assert!(
        said[0].contains("Backlinks:\n  `b.md`:2  see [[a#Part]]\n```"),
        "{}",
        said[0]
    );
    let (said, _) = c.call("explore", json!({"query": "y.md"}));
    assert!(
        said[0].contains("Links out:\n  1 → secret (missing)\n"),
        "{}",
        said[0]
    );
    let (said, _) = c.call("explore", json!({"query": "tally"}));
    assert!(said[0].contains("- `tally` fn (lib.rs:1)"), "{}", said[0]);
    assert!(!said[0].contains("declarations share"), "{}", said[0]);
    let (said, error) = c.call(
        "create_note_from_template",
        json!({"template": "Templates/Plain.md"}),
    );
    assert!(error && said[0].contains("Templates/Plain.md"), "{said:?}");
    assert!(!said[0].contains("Ext.md"), "{said:?}");
    c.close();
}

/// A search's qualifiers count no link a file from outside writes: `linked-from:` it leads
/// nowhere, its highlights mark no PDF, and either left out with a `-` leaves nothing out.
#[test]
fn search_qualifiers_read_only_the_links_of_files_it_shows() {
    let scratch = Scratch::new("qualifiers");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join(rel), text).unwrap();
    write("vault/p.pdf", "%PDF-1.4\n%%EOF\n");
    write("vault/q.pdf", "%PDF-1.4\n%%EOF\n");
    write("vault/z.md", "[[q.pdf#page=1&selection=0,0,0,4|mine]]\n");
    write(
        "outside/hl.md",
        "[[a]]\n[[p.pdf#page=1&selection=0,0,0,6|theirs]]\n",
    );
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let mut paths = |query: &str| {
        let (said, error) = c.call("search_notes", json!({"query": query}));
        assert!(!error, "{query}: {said:?}");
        let rows: Value = serde_json::from_str(&said[0]).unwrap();
        let mut paths: Vec<String> = rows
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["path"].as_str().unwrap().to_string())
            .collect();
        paths.sort();
        paths
    };

    assert_eq!(paths("linked-from:a"), ["b.md"]);
    assert!(paths("linked-from:hl").is_empty());
    assert_eq!(
        paths("kind:note -linked-from:hl"),
        ["Templates/Day.md", "a.md", "b.md", "z.md"]
    );
    assert_eq!(paths("has:highlights"), ["q.pdf", "z.md"]);
    assert_eq!(paths("kind:pdf -has:highlights"), ["p.pdf"]);
    c.close();
}

/// A list of rows the limit cut says so, as one the per-file cap cut does on its last row, and a
/// section names the others of its heading's name.
#[test]
fn an_answer_that_leaves_something_out_says_so() {
    let scratch = Scratch::new("cut");
    let write = |rel: &str, text: &str| std::fs::write(scratch.dir.join("vault").join(rel), text);
    write("many.md", &"medlar\n".repeat(7)).unwrap();
    write("twice.md", "# Notes\nfirst\n# Else\n# Notes\nsecond\n").unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    let (said, _) = c.call("search_notes", json!({"query": "medlar"}));
    let rows: Value = serde_json::from_str(&said[0]).unwrap();
    assert_eq!(
        (said.len(), &rows[0]["more"]),
        (1, &Value::Null),
        "{said:?}"
    );
    assert_eq!(rows.as_array().unwrap().last().unwrap()["more"], 2);
    let (said, _) = c.call("search_notes", json!({"query": "medlar", "limit": 2}));
    assert!(said[1].contains("the limit of 2 rows"), "{said:?}");

    let (said, _) = c.call("read_note", json!({"path": "twice.md", "heading": "Notes"}));
    let head: Value = serde_json::from_str(&said[0]).unwrap();
    assert_eq!(said[1], "first\n");
    assert_eq!(
        head["same_heading"],
        json!([{"line": 4, "heading": "notes-1"}])
    );
    // A patch edits the first of them, and says where the others are now.
    let patch =
        json!({"path": "twice.md", "heading": "Notes", "mode": "append", "content": "more"});
    let (said, _) = c.call("patch_note", patch);
    let head: Value = serde_json::from_str(&said[0]).unwrap();
    assert_eq!(
        scratch.read("twice.md"),
        "# Notes\nfirst\nmore\n# Else\n# Notes\nsecond\n"
    );
    assert_eq!(
        head["same_heading"],
        json!([{"line": 5, "heading": "notes-1"}])
    );
    c.close();
}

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
    let big: String = (1..=500).map(|n| format!("quince line {n}\n")).collect();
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

    let (said, _) = c.call("explore", json!({"query": "big.md", "max_chars": 4000}));
    assert!(said[0].len() <= 4000, "{} chars", said[0].len());
    assert!(said[0].contains("(cut: read_note `big.md`"), "{}", said[0]);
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

/// An org file's outline, heading sections and anchors are read as org writes them.
#[test]
fn org_headings_are_outlined_read_and_resolved() {
    let scratch = Scratch::new("org");
    std::fs::write(
        scratch.dir.join("vault/plan.org"),
        "#+TITLE: Plan\n* TODO Goals :work:\ngoal\n** Sub\nsub\n* Later\nlater\n",
    )
    .unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let (read, error) = c.call("read_note", json!({"path": "plan.org", "heading": "goals"}));
    assert!(!error, "{read:?}");
    assert_eq!(read[1], "goal\n** Sub\nsub\n");
    let (link, _) = c.call("resolve_link", json!({"target": "plan.org#Later"}));
    assert_eq!(link[0], r#"{"line":6,"path":"plan.org"}"#);
    let (said, _) = c.call("list_dir", json!({}));
    let rows: Value = serde_json::from_str(&said[0]).unwrap();
    let plan = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == "plan.org");
    assert_eq!(plan.unwrap()["title"], "Plan", "{rows}");
    let (said, _) = c.call("explore", json!({"query": "plan.org"}));
    let card = &said[0];
    for row in [
        "### `plan.org` — Plan (7 lines)",
        "Tags: #work\n",
        "Outline:\n  2  * Goals\n  4  ** Sub\n  6  * Later\n",
        "```org\n",
    ] {
        assert!(card.contains(row), "{row:?} not in {card}");
    }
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
         Gone { rel: String },\n}\n",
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

/// Of a name's declarations those nearest the question's other names come first and the rest are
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
        answer.contains("`Placed` is also declared at c.rs:1.\n"),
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
    let mut c = Client::start(&scratch, &[]);
    c.initialize();
    for query in ["who calls settle", "Callers of settle", "settle"] {
        let said = c.call("explore", json!({ "query": query })).0.remove(0);
        for i in 0..9 {
            let row = format!("  lib.rs:{} (user_{i}) settle();\n", 3 * i + 2);
            assert!(said.contains(&row), "{row:?} not in {said}");
        }
    }
    let said = c.call("explore", json!({"query": "settle other_name index"}));
    assert!(said.0[0].contains("  +6 more in `lib.rs`\n"), "{said:?}");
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

/// List folders, recently changed files, and unresolved links.
#[test]
fn mcp_lists_folders_recent_files_and_missing_notes() {
    let scratch = Scratch::new("lists");
    std::fs::write(
        scratch.dir.join("vault/c.md"),
        "[[Later]]\nand [[Later#Part]]\n",
    )
    .unwrap();
    // The symlinked note is the newest, which `recent_changes` must skip and still fill its limit.
    std::fs::File::options()
        .write(true)
        .open(scratch.dir.join("outside/secret.md"))
        .unwrap()
        .set_modified(std::time::SystemTime::now() + Duration::from_secs(60))
        .unwrap();
    let mut c = Client::start(&scratch, &[]);
    c.initialize();

    let (said, error) = c.call("list_dir", json!({}));
    assert!(!error, "{said:?}");
    let rows: Value = serde_json::from_str(&said[0]).unwrap();
    let paths: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    // Folders first, and nothing a symlink brings in from outside.
    assert_eq!(paths, ["Templates", "a.md", "b.md", "c.md"], "{rows}");
    assert_eq!(rows[1]["kind"], "note");
    assert_eq!(rows[1]["title"], "Title");
    assert!(
        rows[1]["modified"].as_str().unwrap().ends_with('Z'),
        "{rows}"
    );
    let (said, error) = c.call("list_dir", json!({"path": "link"}));
    assert!(error, "a folder outside the vault was listed: {said:?}");

    let (said, _) = c.call("recent_changes", json!({"limit": 2}));
    let rows: Value = serde_json::from_str(&said[0]).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2, "{rows}");

    let (said, _) = c.call("missing_notes", json!({}));
    assert_eq!(
        said[0],
        r#"[{"linked_from":[{"line":1,"path":"c.md"},{"line":2,"path":"c.md"}],"path":"Later.md"}]"#
    );
    c.close();
}

/// A page is drawn by the app beside `accent-cli`; with no display, or no app, the tool says that
/// rather than hanging, and a page or file it cannot be is refused before anything is started.
#[test]
fn render_diagram_says_why_it_cannot_draw() {
    let scratch = Scratch::new("render");
    let diagram = r#"<mxfile><diagram name="One" id="1"><mxGraphModel><root><mxCell id="0"/>
        </root></mxGraphModel></diagram><diagram id="2"><mxGraphModel><root><mxCell id="0"/>
        </root></mxGraphModel></diagram></mxfile>"#;
    std::fs::write(scratch.dir.join("vault/flow.drawio"), diagram).unwrap();
    let mut c = Client::start(&scratch, &["--read-only"]);
    c.initialize();
    let (said, error) = c.call("render_diagram", json!({"path": "a.md"}));
    assert!(
        error && said[0].contains("not a draw.io diagram"),
        "{said:?}"
    );
    let (said, error) = c.call(
        "render_diagram",
        json!({"path": "flow.drawio", "page": "Two"}),
    );
    assert!(error && said[0].contains(r#""One", "Page 2""#), "{said:?}");
    // Pages count from 1, as the page list numbers them.
    for page in [0, 3] {
        let (said, error) = c.call(
            "render_diagram",
            json!({"path": "flow.drawio", "page": page}),
        );
        assert!(
            error && said[0].contains(&format!("no page {page}")),
            "{said:?}"
        );
    }
    let started = Instant::now();
    let (said, error) = c.call(
        "render_diagram",
        json!({"path": "flow.drawio", "page": "Page 2"}),
    );
    assert!(error && said[0].contains("accent app"), "{said:?}");
    assert!(
        started.elapsed() < Duration::from_secs(20),
        "{:?}",
        started.elapsed()
    );
    c.close();
}

/// The app draws a diagram of the vault by its path, so that its pictures and the vault's
/// `preamble.sty` are read, and under a scope from its text alone. A stand-in beside `accent-cli`
/// answers with what it was asked.
#[test]
fn render_diagram_names_the_vault_where_no_scope_is_set() {
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new("render-vault");
    let cli = scratch.dir.join("accent-cli");
    // By `cp`: a copy this process writes is busy while a child another test forks holds it.
    let copied = Command::new("cp")
        .arg(env!("CARGO_BIN_EXE_accent-cli"))
        .arg(&cli)
        .status();
    assert!(copied.unwrap().success());
    let app = scratch.dir.join("accent");
    std::fs::write(&app, "#!/bin/sh\necho \"$@\"\n").unwrap();
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::create_dir_all(scratch.dir.join("vault/open")).unwrap();
    let diagram = r#"<mxfile><diagram id="1"><mxGraphModel><root><mxCell id="0"/></root>
        </mxGraphModel></diagram></mxfile>"#;
    std::fs::write(scratch.dir.join("vault/open/flow.drawio"), diagram).unwrap();
    let drawn = || {
        let mut c = Client::start_as(&cli, &scratch, &["--read-only"], &[]);
        c.initialize();
        let args = json!({"name": "render_diagram", "arguments": {"path": "open/flow.drawio"}});
        let msg = c.ask("tools/call", args);
        c.close();
        let data = msg["result"]["content"][1]["data"].as_str().unwrap();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(data)
            .unwrap();
        String::from_utf8(bytes).unwrap()
    };
    let root = scratch.dir.join("vault").canonicalize().unwrap();
    let root = root.display();
    assert_eq!(
        drawn(),
        format!(
            "--export {root}/open/flow.drawio --vault {root} -o - --format png --page 1 --max-size 1568\n"
        )
    );
    scope(&scratch, r#"["open"]"#);
    assert_eq!(
        drawn(),
        "--export - -o - --format png --page 1 --max-size 1568\n"
    );
}

#[test]
fn read_only_leaves_the_writing_tools_out() {
    let scratch = Scratch::new("read-only");
    let mut c = Client::start(&scratch, &["--read-only"]);
    c.initialize();
    assert_eq!(names(&c.ask("tools/list", json!({}))), READ_TOOLS);
    c.close();
}

/// A one-line Helvetica page per entry, as `accent_core::pdf_text`'s tests write theirs.
fn text_pdf(pages: &[&str]) -> Vec<u8> {
    let n = pages.len();
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objs = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_string(),
        format!("<</Type/Pages/Kids[{}]/Count {n}>>", kids.join(" ")),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_string(),
    ];
    for (i, text) in pages.iter().enumerate() {
        let content = format!("BT /F1 12 Tf 20 60 Td ({text}) Tj ET");
        objs.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 100]\
             /Resources<</Font<</F1 3 0 R>>>>/Contents {} 0 R>>",
            5 + 2 * i
        ));
        objs.push(format!(
            "<</Length {}>>stream\n{content}\nendstream",
            content.len()
        ));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.push_str(&format!("{} 0 obj\n{o}\nendobj\n", i + 1));
    }
    let xref = out.len();
    out.push_str(&format!(
        "xref\n0 {}\n0000000000 65535 f \n",
        objs.len() + 1
    ));
    for off in &offsets {
        out.push_str(&format!("{off:010} 00000 n \n"));
    }
    out.push_str(&format!(
        "trailer\n<</Size {}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF\n",
        objs.len() + 1
    ));
    out.into_bytes()
}

/// A host's server reads PDFs with `pdftotext` when its `PATH` has one; without, it reads none and
/// leaves them unread, so the next server on a `PATH` that has one does. A read and `explore` give
/// that text by page.
#[test]
fn pdf_pages_are_search_rows_once_pdftotext_is_on_the_path() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let Some(accent_core::pdf_text::Extractor::Pdftotext(exe)) =
        accent_core::pdf_text::pdftotext_on(&path)
    else {
        return eprintln!("skipping: no pdftotext on PATH");
    };
    let scratch = Scratch::new("pdf-text");
    std::fs::write(
        scratch.dir.join("vault/paper.pdf"),
        text_pdf(&["intro", "the quokka count"]),
    )
    .unwrap();
    let rows = |c: &mut Client| -> Value {
        let (hits, error) = c.call("search_notes", json!({"query": "quokka"}));
        assert!(!error, "{hits:?}");
        serde_json::from_str(&hits[0]).unwrap()
    };

    // No libpdfium either, which a workspace build links into this `accent-cli` too.
    let empty = scratch.dir.join("bin");
    std::fs::create_dir_all(&empty).unwrap();
    let no_pdfium = ("ACCENT_PDFIUM_DIR", empty.as_os_str());
    let mut c = Client::start_with(&scratch, &[], &[("PATH", empty.as_os_str()), no_pdfium]);
    c.initialize();
    // The walk is over once a search answers; give the pass a moment it would have used.
    rows(&mut c);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(rows(&mut c), json!([]));
    let (read, error) = c.call("read_note", json!({"path": "paper.pdf"}));
    assert!(!error && read[1].contains("no text"), "{read:?}");
    c.close();

    let bin = exe.parent().unwrap().as_os_str();
    let mut c = Client::start_with(&scratch, &[], &[("PATH", bin), no_pdfium]);
    c.initialize();
    let deadline = Instant::now() + Duration::from_secs(20);
    let hits = loop {
        let hits = rows(&mut c);
        if hits.as_array().is_some_and(|a| !a.is_empty()) || Instant::now() > deadline {
            break hits;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    assert_eq!(hits[0]["path"], "paper.pdf", "{hits}");
    assert_eq!(hits[0]["page"], 2, "{hits}");
    assert_eq!(hits[0]["line"], Value::Null, "{hits}");
    assert_eq!(hits[0]["snippet"], "the «quokka» count", "{hits}");

    // Read and explored as its indexed text, each page under its marker.
    let (read, error) = c.call("read_note", json!({"path": "paper.pdf"}));
    assert!(!error, "{read:?}");
    assert_eq!(read[0], r#"{"kind":"pdf","pages":2,"path":"paper.pdf"}"#);
    assert_eq!(
        read[1],
        "--- page 1 ---\nintro\n--- page 2 ---\nthe quokka count\n"
    );
    let (said, error) = c.call("explore", json!({"query": "quokka"}));
    assert!(!error, "{said:?}");
    let card = &said[0];
    assert!(
        card.contains("3\t--- page 2 ---\n4\tthe quokka count\n") && !card.contains("2\tintro"),
        "{card}"
    );
    c.close();
}

/// Scope `scratch`'s vault to `dirs` in its config.toml.
fn scope(scratch: &Scratch, dirs: &str) {
    let root = scratch.dir.join("vault").canonicalize().unwrap();
    std::fs::create_dir_all(scratch.dir.join("config/accent")).unwrap();
    std::fs::write(
        scratch.dir.join("config/accent/config.toml"),
        format!(
            "[vaults.{:?}]\nagent_dirs = {dirs}\n",
            root.to_str().unwrap()
        ),
    )
    .unwrap();
}

/// A tool's answer about `hidden`, with `hidden` written as `as_if`: what a missing path gets.
fn answer_about(c: &mut Client, tool: &str, args: Value, hidden: &str, as_if: &str) -> String {
    let (said, error) = c.call(tool, args);
    format!("{error} {said:?}").replace(hidden, as_if)
}

#[test]
fn a_scope_shows_its_folders_alone_and_hides_the_rest_as_missing() {
    let scratch = Scratch::new("scope");
    let write = |rel: &str, text: &str| {
        let path = scratch.dir.join("vault").join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "Public/p.md",
        "#pub kumquat [[s]] [[Private/s]] [[Public/Gone]]\n",
    );
    write("Private/s.md", "#secret kumquat [[p]] [[Hidden gone]]\n");
    write("Work/shared/w.md", "kumquat\n");
    write("Work/hidden.md", "kumquat\n");
    write("Templates/Shown.md", "secret template\n");
    std::os::unix::fs::symlink("../Private", scratch.dir.join("vault/Public/alias")).unwrap();
    scope(&scratch, r#"["Public", "Work/shared"]"#);
    let mut c = Client::start(&scratch, &[]);
    let init = c.initialize();
    let said = init["result"]["instructions"].as_str().unwrap();
    assert!(
        said.ends_with(
            "folders of the vault, and anything else is not there for it: Public, Work/shared."
        ),
        "{said}"
    );

    let paths = |said: &[String]| -> Vec<String> {
        let rows: Value = serde_json::from_str(&said[0]).unwrap();
        rows.as_array()
            .unwrap()
            .iter()
            .map(|r| r["path"].as_str().unwrap().to_string())
            .collect()
    };
    let (said, _) = c.call("list_dir", json!({}));
    assert_eq!(paths(&said), ["Public", "Work"]);
    let (said, _) = c.call("list_dir", json!({"path": "Work"}));
    assert_eq!(paths(&said), ["Work/shared"]);
    let (said, _) = c.call(
        "search_notes",
        json!({"query": "kumquat", "include_ignored": true}),
    );
    let mut hits = paths(&said);
    hits.sort();
    assert_eq!(hits, ["Public/p.md", "Work/shared/w.md"]);
    let (said, _) = c.call("list_tags", json!({}));
    assert!(
        said[0].contains("pub") && !said[0].contains("secret"),
        "{said:?}"
    );
    let (said, _) = c.call("list_backlinks", json!({"path": "Public/p.md"}));
    assert!(!said[0].contains("Private"), "{said:?}");
    let (said, _) = c.call("missing_notes", json!({}));
    assert!(
        said[0].contains("Gone") && !said[0].contains("Hidden"),
        "{said:?}"
    );
    let (said, _) = c.call("resolve_link", json!({"target": "[[s]]"}));
    assert_eq!(said[0], r#"{"path":null}"#);
    let (said, _) = c.call("explore", json!({"query": "kumquat secret"}));
    // A link to a hidden note reads as one to a missing note.
    let said = said.concat();
    assert!(said.contains("Private/s (missing)"), "{said}");
    assert!(
        !said.contains("#secret") && !said.contains("Work/hidden"),
        "{said}"
    );

    // A hidden file is answered as one that is not there, through a symlink too.
    for (hidden, as_if) in [
        ("Private/s.md", "Private/none.md"),
        ("Work/hidden.md", "Work/none.md"),
        ("Public/alias/s.md", "Public/alias/none.md"),
        ("Templates/Shown.md", "Templates/None.md"),
    ] {
        for (tool, key) in [
            ("read_note", "path"),
            ("list_backlinks", "path"),
            ("pdf_annotations", "path"),
        ] {
            let real = answer_about(&mut c, tool, json!({key: hidden}), hidden, as_if);
            let none = answer_about(&mut c, tool, json!({key: as_if}), hidden, as_if);
            assert_eq!(real, none, "{tool} {hidden}");
            assert!(
                !real.contains("kumquat") && !real.contains("template"),
                "{real}"
            );
        }
        // Explore's words find what the visible notes say about the path, and no card of it.
        let (said, _) = c.call("explore", json!({"query": hidden}));
        let said = said.concat();
        let missing = format!("No file is called `{hidden}`.");
        assert!(said.contains(&missing), "{said}");
        let said = said.replace(&missing, "");
        assert!(!said.contains(&format!("`{hidden}`")), "{said}");
        let (said, error) = c.call("write_note", json!({"path": hidden, "content": "x"}));
        assert!(error, "{said:?}");
    }
    let real = answer_about(
        &mut c,
        "create_note_from_template",
        json!({"template": "Shown", "path": "Public/n.md"}),
        "Shown",
        "None",
    );
    let none = answer_about(
        &mut c,
        "create_note_from_template",
        json!({"template": "None", "path": "Public/n.md"}),
        "Shown",
        "None",
    );
    assert_eq!(real, none);
    assert_eq!(
        scratch.read("Private/s.md"),
        "#secret kumquat [[p]] [[Hidden gone]]\n"
    );
    assert_eq!(scratch.read("Work/hidden.md"), "kumquat\n");
    assert!(!scratch.exists("vault/Public/n.md") && !scratch.exists("vault/Work/new.md"));
    let (said, error) = c.call("write_note", json!({"path": "Work/new.md", "content": "x"}));
    assert!(error, "{said:?}");
    let (said, error) = c.call(
        "write_note",
        json!({"path": "Public/new.md", "content": "x"}),
    );
    assert!(!error, "{said:?}");
    c.close();
}

/// Start the server, ask `initialize` and close stdin: what it said on stderr and its answer, or
/// `None` where it ended well.
fn refusal(scratch: &Scratch, args: &[&str]) -> Option<(String, Value)> {
    let mut child = Command::new(env!("CARGO_BIN_EXE_accent-cli"))
        .arg("mcp")
        .arg("--vault")
        .arg(scratch.dir.join("vault"))
        .arg("--db")
        .arg(scratch.dir.join("index.db"))
        .args(args)
        .env("XDG_CONFIG_HOME", scratch.dir.join("config"))
        .env("XDG_CACHE_HOME", scratch.dir.join("cache"))
        .env("XDG_STATE_HOME", scratch.dir.join("state"))
        .env("TMPDIR", &scratch.tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                     "params": {"protocolVersion": "2025-11-25", "capabilities": {},
                                "clientInfo": {"name": "test", "version": "0"}}});
    writeln!(child.stdin.take().unwrap(), "{ask}").unwrap();
    let out = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let answer = (stdout.lines().next())
        .and_then(|line| serde_json::from_str(line).ok())
        .unwrap_or(Value::Null);
    (!out.status.success()).then(|| (String::from_utf8_lossy(&out.stderr).into_owned(), answer))
}

/// Whether `answer` is an error whose message holds `text`.
fn refused_for(answer: &Value, text: &str) -> bool {
    answer["error"]["message"]
        .as_str()
        .is_some_and(|m| m.contains(text))
}

#[test]
fn a_scoped_vault_refuses_jobs_and_a_config_it_cannot_read() {
    let scratch = Scratch::new("scope-refusals");
    scope(&scratch, r#"["Templates"]"#);
    let (why, answer) =
        refusal(&scratch, &["--allow-jobs"]).expect("jobs were served in a scoped vault");
    assert!(why.contains("--allow-jobs is refused"), "{why}");
    assert!(refused_for(&answer, "--allow-jobs is refused"), "{answer}");
    std::fs::write(
        scratch.dir.join("config/accent/config.toml"),
        "agent_dirs = [",
    )
    .unwrap();
    let (why, answer) =
        refusal(&scratch, &[]).expect("a config that does not parse served the whole vault");
    assert!(why.contains("config.toml"), "{why}");
    assert!(refused_for(&answer, "config.toml"), "{answer}");
    assert!(
        scratch.exists("config/accent/config.toml"),
        "the config was moved aside"
    );
}

/// A `config.toml` accent moved aside that names `agent_dirs` refuses a vault without a limit of
/// its own, as Run Sandboxed does, saying why on stderr and in the answer to `initialize`; a vault
/// with its own limit is served by it, and a file moved aside that names none refuses nothing.
#[test]
fn a_limit_moved_aside_refuses_an_unscoped_vault() {
    let scratch = Scratch::new("scope-aside");
    let aside = scratch.dir.join("config/accent/config.toml.broken");
    std::fs::create_dir_all(aside.parent().unwrap()).unwrap();
    std::fs::write(&aside, "agent_dirs = [\"Public\"\n").unwrap();
    let (why, answer) = refusal(&scratch, &[]).expect("an unscoped vault was served");
    assert!(why.contains("config.toml.broken"), "{why}");
    assert!(refused_for(&answer, "config.toml.broken"), "{answer}");

    scope(&scratch, r#"["Templates"]"#);
    let mut c = Client::start(&scratch, &[]);
    let init = c.initialize();
    let said = init["result"]["instructions"].as_str().unwrap_or_default();
    assert!(said.ends_with("not there for it: Templates."), "{init}");
    c.close();

    std::fs::remove_file(scratch.dir.join("config/accent/config.toml")).unwrap();
    std::fs::write(&aside, "recent_vaults = [").unwrap();
    let mut c = Client::start(&scratch, &[]);
    let init = c.initialize();
    assert!(init["result"]["instructions"].is_string(), "{init}");
    c.close();
}

#[test]
fn an_empty_scope_shows_nothing() {
    let scratch = Scratch::new("scope-empty");
    scope(&scratch, "[]");
    let mut c = Client::start(&scratch, &[]);
    let init = c.initialize();
    let said = init["result"]["instructions"].as_str().unwrap();
    assert!(
        said.ends_with("This agent is shown nothing of the vault: no folder is listed for it.")
    );
    let (said, _) = c.call("list_dir", json!({}));
    assert_eq!(said[0], "[]");
    let (said, error) = c.call("read_note", json!({"path": "a.md"}));
    assert!(error, "{said:?}");
    let (said, _) = c.call(
        "search_notes",
        json!({"query": "kumquat", "include_ignored": true}),
    );
    assert_eq!(said[0], "[]");
    c.close();
}
