#!/bin/sh
# The drills `make drills` runs, each in a headless launch of its own (build-aux/headless.sh) and
# held against what it has to print. `install_bench_hooks` (apps/gtk/src/bench/mod.rs) says what
# each `ACCENT_BENCH_*` value exercises.
#
# Usage: build-aux/drills.sh <accent binary> <libpdfium> [drill…]
# Without drill names it runs every `drill_*` function below, in order, and then build-aux/drills/'s.
# One that fails ends no other: they are named at the end, and the exit status is 1.
set -eu
accent=$1 pdfium=$2
shift 2
repo=$(cd "$(dirname "$0")/.." && pwd)
fake_lsp=$repo/build-aux/fake-lsp.py

# launch <seconds> [VAR=value…]: one run on the scratch vault.
launch() {
	secs=$1
	shift
	env "$@" timeout "$secs" "$accent" "$vault"
}

# expect <name> [<kind>]: the `bench <kind>` lines in the output file <name> are the ones in
# apps/gtk/src/bench/<name>.expected. Written to a file first, so a run that crashes or times out
# fails on its exit status as well. What a failed one waited for in vain is shown whatever its kind.
expect() {
	grep "^bench ${2:+$2 }" "$dir/$1" | diff -u "$repo/apps/gtk/src/bench/$1.expected" - ||
		{ grep '^bench .* timeout ' "$dir/$1"; return 1; }
}

# has <file> <line>…: each line is in the file as printed, or the file is shown.
has() {
	file=$1
	shift
	for line; do grep -qxF -- "$line" "$file" || { cat "$file"; return 1; }; done
}

# servers: the scratch vault's language servers, one `<language> = [<command>]` per line on stdin.
servers() {
	mkdir -p "$XDG_CONFIG_HOME/accent"
	{ echo "[vaults.\"$vault\".lsp.servers]"; cat; } >"$XDG_CONFIG_HOME/accent/config.toml"
}

drill_bibliography() {
	launch 90 ACCENT_BENCH_BIBLIOGRAPHY=1
}

drill_clip() {
	launch 60 ACCENT_BENCH_CLIP=1 >"$dir/clip"
	expect clip
}

drill_keys() {
	launch 60 ACCENT_BENCH_KEYS=1 >"$dir/keys"
	expect keys
}

# A note's picture written from outside after the note opened takes the place of its missing sign.
drill_picture_arrives() {
	printf '![a](a.png)\n' >"$vault/note.md"
	cp "$repo/docs/guide/social-preview.png" "$vault/b.png"
	launch 60 ACCENT_BENCH_PREVIEW_LOOK=change:note.md,a.png,b.png >"$dir/arrives"
	if ! grep -q '^bench preview_look before .*/a.png loaded=false ' "$dir/arrives" ||
		! grep -q '^bench preview_look changed .*/a.png loaded=true ' "$dir/arrives"; then
		cat "$dir/arrives"
		return 1
	fi
}

# An ebook read in its own tab from the cache outside the vault, its place put back by the next
# launch, and converted to a note beside it twice (DESIGN.md, Ebook).
drill_ebook() {
	launch 60 ACCENT_BENCH_EBOOK=open >"$dir/ebook"
	launch 60 ACCENT_BENCH_EBOOK=back >>"$dir/ebook"
	launch 60 ACCENT_BENCH_EBOOK=look >>"$dir/ebook"
	launch 60 ACCENT_BENCH_EBOOK=convert >>"$dir/ebook"
	launch 90 ACCENT_BENCH_EBOOK=outside >>"$dir/ebook"
	expect ebook
}

drill_close() {
	echo "# Note" >"$vault/note.md"
	launch 60 ACCENT_BENCH_CLOSE=1
}

# A note written from outside while its tab holds no edits is read into it once, and not at all for
# a save of its own, for the same bytes, or half written (DESIGN.md, States).
drill_reload() {
	printf '# Note\n\nalpha\n' >"$vault/note.md"
	launch 180 ACCENT_BENCH_ANSWER=reload:note.md >"$dir/reload"
	expect reload reload
}

# The same under a tab with unsaved edits, which the write is merged into where no change of one
# meets a change of the other, and which asks where one does, or where Undo takes the merge back
# (DESIGN.md, States).
drill_merge() {
	printf '# Note\n\nalpha\n' >"$vault/note.md"
	launch 180 ACCENT_BENCH_ANSWER=merge:note.md >"$dir/merge"
	expect merge merge
}

drill_goto() {
	echo "# Alpha" >"$vault/alpha.md"
	echo "# Beta" >"$vault/beta.md"
	launch 60 ACCENT_BENCH_SWITCHER=goto:alpha.md,beta.md
}

# Delete on Open Recent's highlighted row forgets that vault while the entry has nothing to delete,
# and leaves the list alone while it takes the character after the caret or the selection. Home
# and End move the highlight while the entry is empty and the caret while it holds text (DESIGN.md,
# Palette).
drill_forget() {
	launch 60 ACCENT_BENCH_SWITCHER=forget >"$dir/forget"
	has "$dir/forget" \
		'bench forget open text="" caret=0 row=0 recent=4' \
		'bench forget empty text="" caret=0 row=0 recent=3' \
		'bench forget typed text="b" caret=1 row=0 recent=3' \
		'bench forget selected text="" caret=0 row=0 recent=3' \
		'bench forget end text="" caret=0 row=3 recent=3' \
		'bench forget home text="" caret=0 row=0 recent=3' \
		'bench forget end_text text="a" caret=1 row=0 recent=3' \
		'bench forget home_text text="a" caret=0 row=0 recent=3'
}

drill_toggle() {
	echo "# Alpha" >"$vault/alpha.md"
	echo "# Beta" >"$vault/beta.md"
	launch 90 ACCENT_BENCH_TABS=toggle:alpha.md,beta.md
}

drill_opens() {
	launch 60 ACCENT_BENCH_TABS=opens >"$dir/opens"
	expect opens opens
}

# A note long enough to be put in ahead of its tab comes out as one built in one go, and a line typed
# into it is styled at each key as the whole note would style it (DESIGN.md, Typography).
drill_long_note() {
	{
		seq 1200 | sed 's/.*/## Part &\n\nSome **bold** `code`, [a link][to].\n\n- one\n  - [ ] two\n\n> three\n\n```rust\nfn main() {}\n```\n/'
		echo '[to]: https://example.org'
	} >"$vault/note.md"
	launch 60 ACCENT_BENCH_STYLE=lines:note.md >"$dir/long"
	has "$dir/long" \
		'bench style_lines unlike=[]' \
		'bench style_lines keys=740 text_wrong=0 wrong=0 []'
}

# A toast fades where it stands, and the ones above one that went come down only after it, held
# while another fades (DESIGN.md, States).
drill_toasts() {
	launch 60 ACCENT_BENCH_CHROME=toasts >"$dir/toasts"
	went='fades=true still=true waits=true slides=true steps=true'
	has "$dir/toasts" \
		'bench toasts comes fades=true still=true' \
		'bench toasts above fades=true still=true below_kept=true' \
		'bench toasts pressed toast=true gap=false going=false' \
		"bench toasts goes $went" \
		"bench toasts fourth $went" \
		"bench toasts keyed_goes $went" \
		'bench toasts overlap fades=true still=true left=["again"] foot_kept=true' \
		'bench toasts at_once fades=false still=true waits=true slides=true steps=false left=["six"] foot_kept=true' \
		'bench toasts four shown=["four", "three", "two"]' \
		'bench toasts keyed shown=["keyed two", "four", "three"]'
}

# Every kind's tab up before its file arrives from a slow host, each read and fetch held 800 ms.
drill_loading() {
	test -e "$pdfium" || { echo "SKIPPED the loading drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_TABS=loading >"$dir/loading"
	expect loading loading
}

drill_run_command() {
	test -e "$pdfium" || { echo "SKIPPED the Run Command drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_TABS=commands
}

drill_complete() {
	echo "# Note" >"$vault/note.md"
	servers <<EOF
c = ["python3", "$fake_lsp"]
EOF
	launch 60 ACCENT_BENCH_COMPLETE=note:note.md >"$dir/complete"
	launch 60 ACCENT_BENCH_COMPLETE=code:complete.c >>"$dir/complete"
	expect complete
}

# The C server publishes 50 ms late, so the fixes the hover asks for right after a line typed in
# above the error come before the server has said where the error went.
drill_quickfix() {
	servers <<EOF
c = ["python3", "$fake_lsp", "--actions", "--publish-delay", "0.05"]
python3 = ["python3", "$fake_lsp", "--notebook", "--actions"]
EOF
	launch 60 ACCENT_BENCH_QUICKFIX=fix.c,fix.ipynb >"$dir/quickfix"
	expect quickfix
}

# The debugger's program runs in a terminal tab, so under a scratch HOME.
drill_debug() {
	export HOME="$dir/home"
	mkdir "$HOME"
	python3 -c "import debugpy" 2>/dev/null || { echo "SKIPPED the debugger drill: no debugpy"; return 0; }
	cat >"$vault/demo.py" <<'EOF'
def double(x):
    y = x * 2
    return y

total = double(21)
print("total", total)
import sys
print("args", sys.argv[1:])
EOF
	echo 'print(1)' >"$vault/other.py"
	launch 60 ACCENT_BENCH_DEBUG=demo.py:2 >"$dir/debug"
	expect debug debug
}

# A cargo project built and debugged under the scripted lldb-dap, its toolchain the user's though
# the HOME is not. Its budget is four small builds on a loaded host.
drill_debug_rust() {
	export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" HOME="$dir/home"
	unset CARGO_TARGET_DIR
	mkdir -p "$HOME" "$vault/demo/src" "$XDG_CONFIG_HOME/accent"
	cargo --version >/dev/null 2>&1 || { echo "SKIPPED the Rust debugger drill: no cargo"; return 0; }
	cat >"$XDG_CONFIG_HOME/accent/config.toml" <<EOF
[debug.adapters]
rust = ["python3", "$repo/build-aux/fake-dap.py"]
EOF
	cat >"$vault/demo/Cargo.toml" <<'EOF'
[package]
name = "demo"
version = "0.1.0"
edition = "2024"
EOF
	cat >"$vault/demo/src/main.rs" <<'EOF'
fn double(value: i32) -> i32 {
    let twice = value * 2;
    twice
}

fn main() {
    let total = double(21);
    println!("total {total} {:?}", std::env::args().nth(2));
}

#[cfg(test)]
mod tests {
    #[test]
    fn doubles() {
        let four = super::double(2);
        assert_eq!(four, 5);
    }

    #[test]
    fn doubles_nothing() {}
}
EOF
	launch 180 ACCENT_BENCH_DEBUG_RUST=demo >"$dir/debug-rust" || { cat "$dir/debug-rust"; return 1; }
	expect debug-rust debug_rust
}

# Under a scratch HOME too, since IPython keeps its history in `~/.ipython`. Its budget is a run on
# a loaded host (79 s on AMCOMP, where the main thread laid the long print out for 38 s of it) and
# then a step's own 90 s wait, so a step that never comes says so before the launch is ended, and
# a launch ended anyway shows what it printed until then.
drill_kernel() {
	export HOME="$dir/home"
	mkdir "$HOME"
	python3 -c "import ipykernel" 2>/dev/null || { echo "SKIPPED the kernel drill: no ipykernel"; return 0; }
	launch 180 ACCENT_BENCH_KERNEL=run.ipynb >"$dir/kernel" || { cat "$dir/kernel"; return 1; }
	expect kernel kernel
}

# A kernel left sending no output by an interrupt, which the cells say, and Restart Kernel there.
# Its cell keeps ipykernel's output lock as such an interrupt can, so the drill needs no luck.
drill_kernel_stuck() {
	export HOME="$dir/home"
	mkdir "$HOME"
	python3 -c "import ipykernel" 2>/dev/null || { echo "SKIPPED the stuck kernel drill: no ipykernel"; return 0; }
	launch 150 ACCENT_BENCH_KERNEL=stuck:stuck.ipynb >"$dir/kernel-stuck" || { cat "$dir/kernel-stuck"; return 1; }
	expect kernel-stuck kernel
}

# A notebook's cells debugged in its kernel, under a scratch HOME as the kernel's drill is. Its
# budget is a run on a loaded host (38 s on AMCOMP beside 20 spinning loops in a 10-CPU scope) and
# then a step's own 90 s wait, as the kernel drill's is.
drill_notebook_debug() {
	export HOME="$dir/home"
	mkdir "$HOME"
	python3 -c "import ipykernel, debugpy" 2>/dev/null ||
		{ echo "SKIPPED the notebook debugger drill: no ipykernel or debugpy"; return 0; }
	launch 150 ACCENT_BENCH_NOTEBOOK_DEBUG=nbdebug.ipynb >"$dir/notebook-debug" || { cat "$dir/notebook-debug"; return 1; }
	expect notebook-debug nbdebug
}

# A link to a heading in a notebook's cells, a Jupyter's and a marimo's, from the preview and by Go
# to Definition in the editor, and one into a `.py` that is no notebook.
drill_notebook_links() {
	printf '%s\n' '{"cells": [{"cell_type": "code", "execution_count": null, "id": "a", "metadata": {}, "outputs": [], "source": ["1"]}, {"cell_type": "markdown", "id": "b", "metadata": {}, "source": ["text\n", "\n", "## Part"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 5}' >"$vault/book.ipynb"
	printf 'import marimo\n\napp = marimo.App()\n\n\n@app.cell\ndef _():\n    1\n    return\n\n\n@app.cell\ndef _(mo):\n    mo.md(r"""\n    text\n\n    ## Part\n    """)\n    return\n' >"$vault/app.py"
	for rel in book.ipynb app.py; do echo "[[$rel#Part]] [[$rel#Nope]]"; done >"$vault/notebook-links.md"
	printf 'one = 1\ntwo = 2\n' >"$vault/plain.py"
	launch 60 ACCENT_BENCH_NOTEBOOK=links:book.ipynb,app.py >"$dir/notebook-links"
	has "$dir/notebook-links" 'bench notebook link plain.py line=Some(1) toasts=[]'
	for rel in book.ipynb app.py; do
		has "$dir/notebook-links" \
			"bench notebook link $rel preview shut caret=Some((1, 2)) toasts=[]" \
			"bench notebook link $rel preview open caret=Some((1, 2)) toasts=[]" \
			"bench notebook link $rel editor shut caret=Some((1, 2)) toasts=[]" \
			"bench notebook link $rel editor open caret=Some((1, 2)) toasts=[]" \
			"bench notebook link $rel editor missing caret=Some((0, 0)) toasts=[\"No heading Nope in $rel\"]"
	done
}

drill_kernelspec() {
	export HOME="$dir/home" JUPYTER_PATH="$dir/jupyter"
	mkdir "$HOME"
	python3 -c "import ipykernel" 2>/dev/null || { echo "SKIPPED the kernelspec drill: no ipykernel"; return 0; }
	launch 120 ACCENT_BENCH_KERNEL=spec:spec.ipynb >"$dir/kernelspec" || { cat "$dir/kernelspec"; return 1; }
	expect kernelspec kernel
}

drill_notebook_lsp() {
	servers <<EOF
python3 = ["python3", "$fake_lsp", "--notebook", "--saves", "$dir/saves"]
EOF
	launch 90 ACCENT_BENCH_NOTEBOOK_LSP=lsp.ipynb,lsp_marimo.py,"$dir/saves" >"$dir/notebook-lsp"
	expect notebook-lsp
}

# Its shells are real, so under a scratch HOME, running `true`, `false`, `pwd` and `sleep`.
drill_commands() {
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir "$HOME"
	launch 60 ACCENT_BENCH_COMMANDS=run >"$dir/commands"
	launch 60 ACCENT_BENCH_COMMANDS=open >>"$dir/commands"
	sleep 3
	launch 60 ACCENT_BENCH_COMMANDS=back >>"$dir/commands"
	launch 60 ACCENT_BENCH_COMMANDS=prefs >>"$dir/commands"
	expect commands commands
}

# A config.toml that stops parsing is told once, and again after it went back to what accent wrote
# and broke once more, and so is one a start could not read and leaves in its place (DESIGN.md,
# Preferences).
drill_config() {
	launch 60 ACCENT_BENCH_CONFIG=reread >"$dir/reread"
	has "$dir/reread" \
		'bench config broken broken=true toasts=1' \
		'bench config restored broken=false toasts=1' \
		'bench config broken_again broken=true toasts=2'
	echo 'recent_vaults = [ oops' >"$XDG_CONFIG_HOME/accent/config.toml"
	echo 'agent_dirs = [' >"$XDG_CONFIG_HOME/accent/config.toml.broken"
	launch 60 ACCENT_BENCH_CONFIG=start >"$dir/start"
	has "$dir/start" 'bench config start told=1'
}

# A config.toml.broken naming agent_dirs raises a banner on a vault with no limit of its own, which
# opens it beside config.toml and goes once it is deleted, and comes with config.toml, which holds
# the vault's limit, deleted (DESIGN.md, MCP).
drill_config_aside() {
	mkdir -p "$XDG_CONFIG_HOME/accent"
	echo 'spellcheck = true' >"$XDG_CONFIG_HOME/accent/config.toml"
	printf '[vaults."%s"]\nagent_dirs = ["Public"\n' "$vault" >"$XDG_CONFIG_HOME/accent/config.toml.broken"
	launch 60 ACCENT_BENCH_CONFIG=aside >"$dir/aside"
	has "$dir/aside" \
		'bench config aside start shown=true' \
		'bench config aside opened ["config.toml", "config.toml.broken"]' \
		'bench config aside limited shown=false' \
		'bench config aside unlimited shown=true' \
		'bench config aside deleted shown=false' \
		'bench config aside plain shown=false' \
		'bench config aside named shown=true' \
		'bench config aside limited_again shown=false' \
		'bench config aside config_deleted shown=true'
}

# A remote vault keys its settings by its address (DESIGN.md, Preferences), which the recent vaults
# may hold in a spelling of the user's, against a host that never answers: the `ssh` first on PATH
# fails at once and reaches nothing.
drill_config_remote() {
	mkdir -p "$dir/bin" "$XDG_CONFIG_HOME/accent"
	printf '#!/bin/sh\nexit 255\n' >"$dir/bin/ssh"
	chmod +x "$dir/bin/ssh"
	printf 'recent_vaults = ["SSH://box%s/"]\n[vaults."ssh://box%s"]\ntemplates_dir = "Remote"\n[vaults."%s"]\ntemplates_dir = "Local"\n' \
		"$vault" "$vault" "$vault" >"$XDG_CONFIG_HOME/accent/config.toml"
	env PATH="$dir/bin:$PATH" ACCENT_BENCH_CONFIG=remote timeout 60 "$accent" >"$dir/remote"
	has "$dir/remote" \
		"bench config remote opened templates=\"Remote\" recent=[\"ssh://box$vault\"]" \
		'bench config remote applied templates="Remote"' \
		'bench config remote preferences templates=Some("Remote")' \
		'bench config remote python address=true path=false'
}

# Its shells are real, so under a scratch HOME, and its editor is build-aux/fake-editor.sh alone,
# linked in as `nano` and `kak` ahead of the system's on the login shell's PATH.
drill_editor() {
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir -p "$HOME/bin"
	ln -s "$repo/build-aux/fake-editor.sh" "$HOME/bin/nano"
	ln -s "$repo/build-aux/fake-editor.sh" "$HOME/bin/kak"
	# shellcheck disable=SC2016 # expanded by the login shell
	echo 'PATH="$HOME/bin:$PATH"' >"$HOME/.profile"
	launch 60 ACCENT_BENCH_EDITOR=prefs >"$dir/editor"
	launch 90 ACCENT_BENCH_EDITOR=open >>"$dir/editor"
	launch 90 ACCENT_BENCH_EDITOR=keys ACCENT_FAKE_EDITOR=keys >>"$dir/editor"
	for step in accent line panes tasks hold back; do
		launch 60 ACCENT_BENCH_EDITOR=$step >>"$dir/editor"
	done
	# The holder has to end here, or the second `back` finds its editor still held (starts=1).
	fuser -sk "$TMPDIR/accent-$(id -u)/hold-3.lock" ||
		{ echo "the editor drill could not end the shell holder: is fuser (psmisc) installed?"; return 1; }
	sleep 1
	launch 60 ACCENT_BENCH_EDITOR=back >>"$dir/editor"
	fuser -k "$TMPDIR/accent-$(id -u)/hold-3.lock" >/dev/null 2>&1 || true
	expect editor editor
}

# A terminal editor on a remote vault waits for the host's shell to say which program it has
# (DESIGN.md, Terminal), as it is first picked and as the session's tab is started again. The host is
# this machine: build-aux/fake-ssh.sh is its `ssh`, the accent-cli beside the app its server, and its
# login shell takes a second and finds `helix`, no `hx`.
drill_editor_remote() {
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir -p "$HOME/bin" "$dir/bin" "$dir/app/lib/accent"
	cp "$accent" "$dir/app/accent"
	cp "$(dirname "$accent")/accent-cli" "$dir/app/lib/accent/accent-cli-$(uname -m)"
	ln -s "$repo/build-aux/fake-ssh.sh" "$dir/bin/ssh"
	ln -s "$repo/build-aux/fake-editor.sh" "$HOME/bin/helix"
	ln -s "$(command -v basename)" "$HOME/bin/basename"
	# shellcheck disable=SC2016 # expanded by the login shell
	echo 'sleep 1; PATH="$HOME/bin"' >"$HOME/.profile"
	for step in remote back; do
		env PATH="$dir/bin:$PATH" ACCENT_BENCH_EDITOR=$step timeout 90 "$dir/app/accent" "ssh://box$vault" \
			>>"$dir/editor-remote"
		# Ends the editor with its holder, so the next step starts it again.
		fuser -sk "$TMPDIR/accent-$(id -u)/hold-3.lock" || true
		sleep 1
	done
	has "$dir/editor-remote" \
		'bench editor remote started=true toasted=0 starts=1' \
		'bench editor back title=Some("held.md") starts=2 preview=false'
}

# A host's shell shows a spinner once its tab has waited 160 ms, until its screen is there or it
# says why it did not come, and none where the screen comes at once; a lost link's reconnect keeps
# the old screen instead (DESIGN.md, Loading). The host is this machine, as in the drill above, and
# slow by the second in `ssh-wait`, as its shells are to prompt (sh reads `ENV`). They are real, so
# under a scratch HOME.
drill_terminal_loading() {
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir -p "$HOME" "$dir/bin" "$dir/app/lib/accent"
	cp "$accent" "$dir/app/accent"
	cp "$(dirname "$accent")/accent-cli" "$dir/app/lib/accent/accent-cli-$(uname -m)"
	ln -s "$repo/build-aux/fake-ssh.sh" "$dir/bin/ssh"
	# shellcheck disable=SC2016 # expanded by the shells
	echo 'sleep "$(cat "$HOME/ssh-wait")"' >"$HOME/.shrc"
	for step in remote waited; do
		env PATH="$dir/bin:$PATH" ENV="$HOME/.shrc" ACCENT_BENCH_HOLD=$step timeout 120 "$dir/app/accent" "ssh://box$vault" \
			>>"$dir/terminal-loading"
		rm "$HOME/ssh-wait"
	done
	fuser -k "$TMPDIR/accent-$(id -u)/hold-3.lock" >/dev/null 2>&1 || true
	has "$dir/terminal-loading" \
		'bench hold new ["blank", "spinner", "text"]' \
		'bench hold silent ["blank", "spinner", "blank"]' \
		'bench hold quick right=true' \
		'bench hold down ["blank", "spinner", "text"]' \
		'bench hold down "[Cannot connect to down: ssh: connect to host down port 22: No route to host. Press a key to try again.]"' \
		'bench hold down_again ["blank", "spinner", "text"]' \
		'bench hold lost old_screen=true spinner=false' \
		'bench hold back spinner=false' \
		'bench hold behind spinner=false' \
		'bench hold switched ["blank", "spinner", "text"]'
}

# A shell's paths lit under the pointer and opened by Ctrl+click through XTEST. The shell is real,
# so under a scratch HOME, and `sh` reports no folder (no OSC 7), so the holder is asked for it.
drill_terminal_links() {
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir "$HOME"
	launch 60 ACCENT_BENCH_LINKS=1 >"$dir/links"
	fuser -k "$TMPDIR/accent-$(id -u)/hold-3.lock" >/dev/null 2>&1 || true
	expect links links
}

# A shell's output back after its holder ended as a logout ends it, by SIGTERM (plain `fuser -k`
# is SIGKILL, which no holder hears), and none kept once Restore Terminal Output is off. The
# shell is real, so under a scratch HOME.
drill_terminal_restore() {
	# The holder ended as a logout ends it, and gone, what it keeps written.
	logout() {
		fuser -sk -TERM "$lock"
		for _ in $(seq 100); do fuser -s "$lock" || return 0; sleep 0.1; done
		echo "the holder is still up 10 s after SIGTERM"
		return 1
	}
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir "$HOME" "$XDG_CONFIG_HOME/accent"
	lock="$TMPDIR/accent-$(id -u)/hold-3.lock" kept="$XDG_STATE_HOME/accent/terminals"
	echo 'restore_terminal_output = true' >"$XDG_CONFIG_HOME/accent/config.toml"
	launch 60 ACCENT_BENCH_HOLD=open >"$dir/restore"
	logout
	[ "$(stat -c %a "$kept" "$kept"/*)" = "$(printf '700\n600')" ] || { ls -la "$kept"; return 1; }
	launch 60 ACCENT_BENCH_HOLD=back >>"$dir/restore"
	grep -q '^bench hold back .* replayed=true restored=true ' "$dir/restore" || { cat "$dir/restore"; return 1; }
	has "$dir/restore" 'bench hold held=0 kept=0'
	echo 'restore_terminal_output = false' >"$XDG_CONFIG_HOME/accent/config.toml"
	launch 60 ACCENT_BENCH_HOLD=open >>"$dir/restore"
	logout
	[ ! -e "$kept" ] || { ls -la "$kept"; return 1; }
	launch 60 ACCENT_BENCH_HOLD=back >>"$dir/restore"
	grep -q '^bench hold back .* replayed=false restored=false ' "$dir/restore" || { cat "$dir/restore"; return 1; }
	fuser -k "$lock" >/dev/null 2>&1 || true
}

# Every match on screen painted, and over the word emphasis, in the column the keyboard is in and
# nowhere else, wherever a comparison or a staged change is scrolled to.
drill_find_compare() {
	launch 60 ACCENT_BENCH_FIND=compare >"$dir/find-compare"
	awk '/^bench find compare case=/ { n++; split($5, s, "="); split($6, p, "="); split($7, t, "=")
		if (s[2] == 0 || p[2] != s[2] || t[2] != s[2] || $8 != "elsewhere=0" || $9 != "readout=true") bad = 1 }
		END { exit !(n == 9 && !bad) }' "$dir/find-compare" || { cat "$dir/find-compare"; return 1; }
}

# A key the find bar's box binds, typed in the same burst as the Ctrl+F that slides the bar in, so
# it lands before the box is on screen, does what it does in a box on screen.
drill_find_keys() {
	launch 60 ACCENT_BENCH_FIND=keys >"$dir/find-keys"
	has "$dir/find-keys" \
		'bench find keys BackSpace query= kept=true' \
		'bench find keys Delete query= kept=true' \
		'bench find keys Left query=xalpha kept=true' \
		'bench find keys ctrl+v query=pasted kept=true'
}

drill_preview() {
	launch 60 ACCENT_BENCH_PREVIEW=render >"$dir/preview"
	expect preview preview
}

# The preview of a note read after the vault's preamble.sty, there as the vault opens, and
# rendered again as the file is saved from a tab, written over from outside, goes and comes.
drill_preamble() {
	printf '\\newcommand{\\R}{\\mathbb{R}}\n' >"$vault/preamble.sty"
	launch 60 ACCENT_BENCH_PREVIEW=preamble >"$dir/preamble"
	has "$dir/preamble" \
		"bench preview preamble step=opened drawn=2 warned=0" \
		"bench preview preamble step=saved drawn=1 warned=1" \
		"bench preview preamble step=written drawn=2 warned=0" \
		"bench preview preamble step=deleted drawn=1 warned=1" \
		"bench preview preamble step=created drawn=2 warned=0" \
		'bench preview preamble strong=["Of", "Below"]'
}

# Every text of a window with a note and its preview, a code file, a notebook and a comparison
# keeps its font as another window opens, whether on one of the vault's notes or on another vault.
drill_fonts() {
	launch 90 ACCENT_BENCH_PREVIEW=fonts >"$dir/fonts"
	for pass in default chosen; do
		has "$dir/fonts" "bench fonts $pass two=true" \
			"bench fonts $pass apart read=true changed={}" \
			"bench fonts $pass vault read=true changed={}" \
			"bench fonts $pass system read=true changed={}"
	done
}

drill_saved() {
	launch 60 ACCENT_BENCH_PREVIEW=saved >"$dir/saved"
	expect saved "preview saved"
}

# Each kind of task box clicked in a preview through XTEST: beside its note, alone, presented.
drill_tasks() {
	launch 90 ACCENT_BENCH_PREVIEW=tasks >"$dir/tasks"
	expect tasks tasks
}

# The watch on a gitignored folder ends with the last of the tabs and tree rows that need it, and
# outlasts the folder itself while a tab does (DESIGN.md, Files).
drill_unwatched() {
	mkdir -p "$vault/build/deep"
	echo 'build/' >"$vault/.gitignore"
	echo a >"$vault/build/deep/a.txt"
	echo b >"$vault/build/deep/b.txt"
	launch 60 ACCENT_BENCH_UNFOLD=closed:build/deep >"$dir/unwatched"
	has "$dir/unwatched" \
		"bench unfold_closed before watched=false" \
		"bench unfold_closed two_tabs watched=true" \
		"bench unfold_closed one_tab watched=true" \
		"bench unfold_closed again watched=true" \
		"bench unfold_closed no_tab watched=false" \
		"bench unfold_closed tree watched=true" \
		"bench unfold_closed made_again watched=true"
}

# A notebook's and a diagram's saves and reloads, a fresh tab a case. An answer to the conflict
# dialog holds the main loop for no write, so its `held_ms` stays under a second and is left out
# of what is compared.
drill_answer_doc() {
	# A notebook's cell gone right after a caret move left libspelling checking its buffer, which
	# warned, in about two runs of three.
	launch 180 ACCENT_BENCH_ANSWER=doc:answer.ipynb,answer.drawio >"$dir/answer-doc.out" 2>"$dir/answer-doc.err" ||
		{ cat "$dir/answer-doc.err" >&2; return 1; }
	cat "$dir/answer-doc.err" >&2
	! grep -q 'spelling_text_buffer_adapter_copy_text' "$dir/answer-doc.err" || return 1
	sed -n 's/.* held_ms=\([0-9]*\).*/\1/p' "$dir/answer-doc.out" | awk '$1 >= 1000 { bad = 1 } END { exit bad }' ||
		{ cat "$dir/answer-doc.out"; return 1; }
	sed 's/ held_ms=[0-9]*//' "$dir/answer-doc.out" >"$dir/answer-doc"
	expect answer-doc "answer doc"
}

# A note from a template with two stops, as a window's first tab, whose caret has to be on screen:
# a snippet pushed into a view before its first size left it past the end of a short note in about
# half the runs.
drill_template() {
	mkdir "$vault/Templates"
	cat >"$vault/Templates/Meta.md" <<'EOF'
---
accent-target: Meta.md
tags: {{cursor}}
aliases: {{cursor}}
---
EOF
	launch 60 ACCENT_BENCH_TEMPLATE=open >"$dir/template"
	has "$dir/template" "bench template_caret Meta.md on_screen=true"
}

# A command for each template that names a target, picked, given a chord and pressed, then gone
# with its template while its chord stays stored. Loose names none, so it has no command.
drill_template_commands() {
	mkdir "$vault/Templates"
	cat >"$vault/Templates/Meta.md" <<'EOF'
---
accent-target: Meta.md
---
# Meta
EOF
	cat >"$vault/Templates/Inbox Note.md" <<'EOF'
---
accent-target: Inbox/{{title}}.md
---
# {{title}}
EOF
	echo "# Loose" >"$vault/Templates/Loose.md"
	launch 60 ACCENT_BENCH_TEMPLATE=commands >"$dir/template-commands"
	has "$dir/template-commands" \
		'bench template_commands rows=[("New Inbox Note", "win.new-template-Templates-2fInbox-20Note.md"), ("New Meta", "win.new-template-Templates-2fMeta.md")]' \
		'bench template_commands run made=true used=None' \
		'bench template_commands chord opened=true made=true' \
		'bench template_commands deleted gone=true rows=[("New Meta", "win.new-template-Templates-2fMeta.md")] stored=true front=Some("Meta.md")' \
		'bench template_commands restored accels=Some([])'
}

# An open note renamed to other extensions: the same tab, its typing still undone, while it stays
# a note or code, each styled as it would open and the columns of a comparison or a merge beside it
# with it, their titles its new name, and its place in the bar otherwise.
drill_retype() {
	printf '# Retype\n\nSome *text*.\n' >"$vault/retype.md"
	echo "# Other" >"$vault/other.md"
	launch 60 ACCENT_BENCH_RETYPE=1 >"$dir/retype"
	has "$dir/retype" \
		'bench retype retype.txt doc=text flavour=Some(Code) language=Some("text") same=true undo=true undone=true mono=true styled=false at=Some(0) beside=Some((true, true))' \
		'bench retype_titles retype.txt ["retype.txt (unsaved)", "retype.txt (on disk)"]' \
		'bench retype retype.py doc=text flavour=Some(Code) language=Some("python3") same=true undo=true undone=true mono=true styled=false at=Some(0) beside=Some((true, true))' \
		'bench retype_titles retype.py ["retype.py (unsaved)", "retype.py (on disk)"]' \
		'bench retype retype.org doc=text flavour=Some(Note(Org)) language=Some("org") same=true undo=true undone=true mono=false styled=true at=Some(0) beside=Some((true, true))' \
		'bench retype_titles retype.org ["Current", "retype.org", "(Result)", "Incoming"]' \
		'bench retype retype.md doc=text flavour=Some(Note(Markdown)) language=Some("markdown") same=true undo=true undone=true mono=false styled=true at=Some(0) beside=Some((true, true))' \
		'bench retype_titles retype.md ["Current", "retype.md", "(Result)", "Incoming"]' \
		'bench retype retype.png doc=image flavour=None language=None same=false undo=false undone=false mono=false styled=false at=Some(0) beside=None'
}

# `accent --export` of a diagram of two pages: a PDF of both beside it, an SVG of its first page
# named after the page, its second as a PNG at most 64 px wide, the same from stdin to stdout, and
# a page it does not have refused. Then a note as HTML with its picture, found beside it and from
# the root of the vault `--vault` names, and as a PDF, and a notebook as a PDF, its PNG refused.
drill_export() {
	cat >"$vault/two.drawio" <<'EOF'
<mxfile><diagram name="First" id="1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="a" value="One" vertex="1" parent="1"><mxGeometry x="10" y="10" width="80" height="40" as="geometry"/></mxCell>
</root></mxGraphModel></diagram><diagram name="Second" id="2"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/>
<mxCell id="b" vertex="1" parent="1"><mxGeometry width="300" height="100" as="geometry"/></mxCell>
</root></mxGraphModel></diagram></mxfile>
EOF
	timeout 60 "$accent" --export "$vault/two.drawio"
	timeout 60 "$accent" --export "$vault/two.drawio" --format svg
	timeout 60 "$accent" --export "$vault/two.drawio" --page 2 --max-size 64 -o "$dir/second.png"
	timeout 60 "$accent" --export - --format png --page 2 --max-size 64 <"$vault/two.drawio" >"$dir/piped.png"
	if timeout 60 "$accent" --export "$vault/two.drawio" --page 3 -o "$dir/third.png" 2>"$dir/third"; then
		echo "page 3 of 2 exported"
		return 1
	fi
	has "$dir/third" "accent: cannot export $vault/two.drawio: there is no page 3, of 2"
	grep -q '<svg' "$vault/two-First.svg"
	cmp "$dir/second.png" "$dir/piped.png"
	# A PNG's width, the first four bytes after its signature and its header's length and name.
	test "$(od -An -tu1 -j16 -N4 "$dir/second.png" | tr -s ' ')" = " 0 0 0 64"
	if command -v pdfinfo >/dev/null; then
		pdfinfo "$vault/two.pdf" | grep -qx 'Pages: *2'
	else
		echo "SKIPPED the PDF's page count: no pdfinfo"
	fi
	cp "$repo/docs/guide/social-preview.png" "$vault/a.png"
	printf '# Note\n\n![a](a.png)\n' >"$vault/note.md"
	mkdir "$vault/sub"
	printf '# Deep\n\n![[a.png]]\n' >"$vault/sub/deep.md"
	timeout 60 "$accent" --export "$vault/note.md"
	timeout 60 "$accent" --export "$vault/sub/deep.md" --vault "$vault"
	grep -q ' src="data:image/png;base64,' "$vault/note.html"
	grep -q ' src="data:image/png;base64,' "$vault/sub/deep.html"
	timeout 60 "$accent" --export "$vault/note.md" --format pdf
	timeout 60 "$accent" --export "$vault/sub/deep.md" --vault "$vault" -o "$dir/deep.pdf"
	if command -v pdfinfo >/dev/null; then
		pdfinfo "$vault/note.pdf" | grep -qx 'Pages: *1'
		pdfinfo "$dir/deep.pdf" | grep -qx 'Title: *Deep'
	else
		head -c 5 "$vault/note.pdf" | grep -qx '%PDF-'
	fi
	printf '%s\n' '{"cells": [{"cell_type": "markdown", "metadata": {}, "source": ["# Book"]},
		{"cell_type": "code", "execution_count": 1, "metadata": {}, "source": ["print(42)"],
		"outputs": [{"name": "stdout", "output_type": "stream", "text": ["42\n"]}]}],
		"metadata": {}, "nbformat": 4, "nbformat_minor": 5}' >"$vault/book.ipynb"
	timeout 60 "$accent" --export "$vault/book.ipynb" --format pdf
	if command -v pdfinfo >/dev/null; then
		pdfinfo "$vault/book.pdf" | grep -qx 'Title: *book'
	else
		head -c 5 "$vault/book.pdf" | grep -qx '%PDF-'
	fi
	if timeout 60 "$accent" --export "$vault/book.ipynb" --format png 2>"$dir/png"; then
		echo "a notebook exported as a PNG"
		return 1
	fi
	has "$dir/png" "accent: cannot export $vault/book.ipynb: a notebook exports as HTML or PDF"
}

# A note's sheet, the page its PDF is typeset from, written as its preview is: block by block the
# same text, objects and tags but where paper differs by design, and its code in paper's colours
# under a dark theme too, the screen's left as they were.
drill_paper_sheet() {
	launch 90 ACCENT_BENCH_PAPER=sheet:paper-drill.md >"$dir/sheet"
	grep -q '^bench paper sheet blocks=[0-9]*/[0-9]* same=[0-9]* by_design=1 differ=\[\]$' "$dir/sheet" || { cat "$dir/sheet"; return 1; }
	grep -q '^bench paper sheet looks=[1-9][0-9]* paper_same=true screen_kept=true screen_differs=true$' "$dir/sheet" || { cat "$dir/sheet"; return 1; }
}

# Each fixture's PDF as Export as PDF… writes it, read back with pdfium: as many pages as were
# placed, every glyph inside the text's box, every character typeset in order, its links, outline
# and title, no rule of the paginator's broken and no tag the typesetter does not read; a link into
# the vault and a tag in the accent as an external link is, but with no PDF link over them; a
# heading and a diagram's label as bold as the prose's bold, by the ink of a word they share, and
# the label's text as it was typed; a formula's characters in the note and in the label; then
# Export as PDF… through the window, its line counting the pages, and its toast. On A4, as the
# locale's paper differs from host to host.
drill_paper() {
	test -e "$pdfium" || { echo "SKIPPED the paper drill: no libpdfium"; return 0; }
	mkdir -p "$XDG_CONFIG_HOME/accent"
	echo 'paper_size = "a4"' >"$XDG_CONFIG_HOME/accent/config.toml"
	launch 180 ACCENT_BENCH_PAPER=fixtures: >"$dir/paper"
	grep '^bench paper \(counts\|inks\)' "$dir/paper"
	has "$dir/paper" \
		'bench paper check rel="paper-drill.md" pages=true contained=true conserved=true links=true outline=true breaks=[] tags=[] title=true' \
		'bench paper check rel="paper-drill.org" pages=true contained=true conserved=true links=true outline=true breaks=[] tags=[] title=true' \
		'bench paper colours "external link"=accent+link "Other note"=accent "#papertag"=accent "Cell note"=accent "#celltag"=accent "footnote"=ink "Cell root"=ink "sqrt"=missing' \
		'bench paper weights heading=bold label=bold text=true formulas=true' \
		'bench paper export pages=true seen=["Exporting paper-drill.pdf…", "Exporting paper-drill.pdf… n/m pages", ""] said=Some("Exported paper-drill.pdf")'
}

# A notebook's PDF through its tab's Export as PDF…, read back with pdfium: core's analysis fixture's
# markdown, code and every kind of output it holds on paper, its pictures as pictures, its inline
# formula in its place on the line, and its execution counts and raw cell left out (DESIGN.md,
# Notebook).
drill_notebook_paper() {
	test -e "$pdfium" || { echo "SKIPPED the notebook paper drill: no libpdfium"; return 0; }
	mkdir -p "$vault/Notebooks" "$XDG_CONFIG_HOME/accent"
	cp "$repo/crates/core/tests/fixtures/notebook/analysis.ipynb" "$vault/Notebooks/"
	echo 'paper_size = "a4"' >"$XDG_CONFIG_HOME/accent/config.toml"
	launch 120 ACCENT_BENCH_NOTEBOOK_PAPER=Notebooks/analysis.ipynb >"$dir/notebook-paper"
	grep '^bench notebook_paper time' "$dir/notebook-paper"
	has "$dir/notebook-paper" \
		'bench notebook_paper rel="Notebooks/analysis.ipynb" pages=true title=true outline=["Readout analysis"] rasters=2 missing=[] stray=[] formula=true said=Some("Exported Notebooks_analysis.ipynb.pdf")'
}

# Ctrl+V with a browser's HTML on the clipboard, and Paste as Plain Text, in a note (beside its code
# block, table and front matter too), an org note, a code tab, a note renamed between markdown and
# org, a notebook's cells and a diagram; the same HTML dropped on a note, an org note and a code
# tab.
drill_paste() {
	printf -- '---\ntitle: Note\n---\n\n# Note\n\nbefore\n\n```text\ncode\n```\n\n| a | b |\n| --- | --- |\n| 1 | 2 |\n\nend\n' >"$vault/paste.md"
	echo "* Org" >"$vault/paste.org"
	echo "x = 1" >"$vault/paste.py"
	printf -- '# Drop\n\n```text\ncode\n```\n\ntext\n' >"$vault/drop.md"
	printf '* Drop\n\ntext\n' >"$vault/drop.org"
	cat >"$vault/paste.ipynb" <<'EOF'
{"cells": [{"cell_type": "markdown", "metadata": {}, "source": ["Notes\n"]},
 {"cell_type": "code", "execution_count": null, "metadata": {}, "outputs": [], "source": ["x = 1\n"]}],
 "metadata": {}, "nbformat": 4, "nbformat_minor": 5}
EOF
	cat >"$vault/paste.drawio" <<'EOF'
<mxfile><diagram id="p" name="Page-1"><mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/></root></mxGraphModel></diagram></mxfile>
EOF
	launch 90 ACCENT_BENCH_PASTE=1 >"$dir/paste"
	expect paste paste
}

# The page and line numbers the Outline's rows and thumbnails show under the real pointer, on a PDF,
# a diagram and a note the drill writes, a row's laid over its title on the row's own colour
# (DESIGN.md, Outline).
drill_outline_hover() {
	test -e "$pdfium" || { echo "SKIPPED the Outline hover drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_OUTLINE=hover >"$dir/outline-hover"
	long='"A title that runs on well past the width of the sidebar"'
	has "$dir/outline-hover" \
		'bench outline hover hover.pdf thumb page=2 number=Some("2") corner=true prepared=true' \
		'bench outline hover hover.pdf row="Introduction" hovered=true number=Some("2") drawn=true matched=true kept=true' \
		"bench outline hover hover.pdf row=$long hovered=true number=Some(\"3\") drawn=true matched=true kept=true" \
		'bench outline hover hover.pdf away thumb=Some(None) row="Introduction" drawn=Some(false) left_matched=Some(true)' \
		'bench outline hover hover.drawio thumb page=2 number=Some("2") corner=true prepared=true' \
		'bench outline hover hover.drawio row="First" hovered=true number=Some("1") drawn=true matched=true kept=true' \
		"bench outline hover hover.drawio row=$long hovered=true number=Some(\"2\") drawn=true matched=true kept=true" \
		'bench outline hover hover.drawio away thumb=Some(None) row="First" drawn=Some(false) left_matched=Some(true)' \
		'bench outline hover hover.md row="Short" hovered=true number=Some("5") drawn=true matched=true kept=true' \
		"bench outline hover hover.md row=$long hovered=true number=Some(\"9\") drawn=true matched=true kept=true" \
		'bench outline hover parked row="Short" hovered=true number=Some("6") drawn=true matched=true' \
		"bench outline hover spliced numbers=[(\"Added\", Some(\"1\")), (\"Hover\", Some(\"3\")), (\"Short\", Some(\"7\")), ($long, Some(\"11\"))]" \
		'bench outline hover hover.md away thumb=None row="Short" drawn=Some(false) left_matched=Some(true)'
}

# A page dragged along a PDF's and a diagram's thumbnail strip by the real pointer lands, one still
# moving as it is let go too, and a drag whose end the strip never hears leaves it its buttons and
# its page number (DESIGN.md, PDF).
drill_outline_drag() {
	test -e "$pdfium" || { echo "SKIPPED the Outline drag drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_OUTLINE=drag >"$dir/outline-drag"
	for rel in drag.pdf drag.drawio; do
		has "$dir/outline-drag" \
			"bench outline drag $rel hovered number=Some(\"2\") buttons=true" \
			"bench outline drag $rel refused number=None buttons=false" \
			"bench outline drag $rel refused moved number=Some(\"2\") buttons=true" \
			"bench outline drag $rel dragged page=Some(\"1\")" \
			"bench outline drag $rel moving page=Some(\"2\")" \
			"bench outline drag $rel moving moved number=Some(\"1\") buttons=true" || return 1
	done
}

# A row's and a tab's drag whose end nothing hears leaves the panes' drop sheets up only until the
# pointer moves over the window again, and the note under them takes the click; a row dragged next
# opens as before, and the lost tab's file is open again.
drill_drop_refused() {
	launch 90 ACCENT_BENCH_DROP=refused >"$dir/drop-refused"
	for row in files outline; do
		has "$dir/drop-refused" \
			"bench refused $row begun sheet=true row=true" \
			"bench refused $row moved sheet=false row=false drag=false clicked=true" || return 1
	done
	has "$dir/drop-refused" \
		'bench refused again shade=true front=Some("refer/target.md")' \
		'bench refused tab begun sheet=true moving=true' \
		'bench refused tab moved sheet=false clicked=true' \
		'bench refused tab back behind=Some("refer/note.md") front=Some("refer/target.md") kept=true'
}

# A note's caret line kept out from under its sticky heading after a key typed with the caret above
# the view, with the heading up then or only once the caret's line is at the top, Up onto the line
# under the heading and a held Up past the top of the view, with GTK's scroll animations off and
# on, the held Up clear on every frame while they are off. Page Up keeps the caret where it was on
# screen, and an edit not typed leaves the view where it was. The minimap beside the heading is
# drawn whole, the heading's bar ending where it starts (DESIGN.md, Editor).
drill_sticky() {
	# GTK applied a key's scroll in the paint, warning of the scrollbar and the title drawn without
	# an allocation, in about half the runs.
	launch 90 ACCENT_BENCH_STICKY=1 >"$dir/sticky" 2>"$dir/sticky.err" || { cat "$dir/sticky.err" >&2; return 1; }
	cat "$dir/sticky.err" >&2
	! grep -q 'without a current allocation' "$dir/sticky.err" || return 1
	for animate in false true; do
		for case in typed unpinned up held; do
			grep -q "^bench sticky $case animate=$animate .*clear=true " "$dir/sticky" ||
				{ cat "$dir/sticky"; return 1; }
		done
	done
	grep -q '^bench sticky held animate=false hidden=0 ' "$dir/sticky" &&
		grep -q '^bench sticky unpinned animate=false before=false ' "$dir/sticky" &&
		grep -q '^bench sticky page moved=true kept=true ' "$dir/sticky" &&
		grep -qx 'bench sticky edit scrolled=false' "$dir/sticky" &&
		grep -q '^bench sticky map whole=true under_title=true ' "$dir/sticky" ||
		{ cat "$dir/sticky"; return 1; }
}

# A zoom while the view still coasts from a fling, whose offset GTK writes every frame in the pixels
# of the zoom it began at: each kept what it keeps, by a pinch, Ctrl+wheel and the chord alike
# (DESIGN.md, Zoom).
drill_coast() {
	launch 120 ACCENT_BENCH_COAST=1 >"$dir/coast"
	for case in 'diagram pinch' 'diagram wheel' 'diagram chord' 'image pinch' 'image wheel' \
		'image chord' 'notebook wheel' 'notebook chord' 'note wheel' 'note chord' 'preview wheel' \
		'preview chord'; do
		grep -q "^bench coast $case coasting=true zoomed=true kept=true " "$dir/coast" ||
			{ cat "$dir/coast"; return 1; }
	done
}

# One Alt notch of the real wheel scrolls a screenful, as far as Page Down does, in each scroller
# the reader meets, within the pixel a list rounds: a note, its preview, a code file, a notebook,
# the Files tree with Daily open, the switcher's list and Preferences (DESIGN.md, Motion). Each
# file is long enough that the notch has a screenful to go.
drill_wheel() {
	awk 'BEGIN { for (i = 1; i <= 300; i++) print "Line " i " of a note that runs on for screens.\n" }' >"$vault/note.md"
	awk 'BEGIN { for (i = 1; i <= 300; i++) print "x" i " = " i }' >"$vault/code.py"
	awk 'BEGIN { printf "{\"cells\": ["
		for (i = 1; i <= 60; i++) printf "%s{\"cell_type\": \"markdown\", \"metadata\": {}, \"source\": [\"Cell %d\\n\"]}", (i > 1 ? ", " : ""), i
		print "], \"metadata\": {}, \"nbformat\": 4, \"nbformat_minor\": 5}" }' >"$vault/cells.ipynb"
	mkdir "$vault/Daily"
	for i in $(seq 10 70); do echo "# Day $i" >"$vault/Daily/day-$i.md"; done
	launch 240 ACCENT_BENCH_WHEEL=note.md,code.py,cells.ipynb >"$dir/wheel"
	for name in editor preview code.py cells.ipynb files palette preferences; do
		awk -v name="$name" '/^bench wheel / && $3 == name && $4 == "alt" {
				split($5, moved, "="); split($6, expected, "="); d = moved[2] - expected[2]
				lines++; held += expected[2] > 0 && d <= 1 && d >= -1 }
			END { exit !(lines == 1 && held == 1) }' "$dir/wheel" || { cat "$dir/wheel"; return 1; }
	done
}

# The vault's root in each sort, with a folder left open staying open. Each file's creation time
# is the order it was written in, c, a then B, apart by more than a coarse clock's tick.
# Presentation's laser pointer over a presented diagram, PDF and note, put up and away by a real
# `L`: a drag's stroke held, fading, brought back by a press and gone, the document under it
# neither turning its page nor selecting, the pointer the laser's dot until it goes or the pointer
# rests, which keys leave as it is, a tail behind the moving dot but none behind a press, and `l` typed into the find bar and a code tab there, where
# the palette's Laser Pointer puts it up and its dot outlasts a key typed (DESIGN.md, Views).
drill_laser() {
	test -e "$pdfium" || { echo "SKIPPED the laser drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_CHROME=laser >"$dir/laser"
	for kind in diagram pdf note; do
		has "$dir/laser" \
			"bench laser $kind on=true" \
			"bench laser $kind drawing strokes=1 strength=full marked=true" \
			"bench laser $kind held strokes=1 strength=full marked=true" \
			"bench laser $kind fading strokes=1 strength=fading" \
			"bench laser $kind again strokes=2 strength=full marked=true" \
			"bench laser $kind gone strokes=0 strength=none marked=false" \
			"bench laser $kind trail drawing=0 moved=true stopped=true" \
			"bench laser $kind off on=false"
	done
	has "$dir/laser" \
		'bench laser diagram kept=true page=1 selected=[]' \
		'bench laser diagram clicked page=2 selected=[]' \
		'bench laser pdf kept=true page=Some("Page 1 of 1")' \
		'bench laser note kept=true scrollY=0 selected=Some(false)' \
		'bench laser diagram cursor rest=dot moved=dot off=default' \
		'bench laser pdf cursor rest=dot moved=dot off=text' \
		'bench laser pdf idle rested=none keyed=none moved=dot' \
		'bench laser note cursor rest=dot moved=dot off=text' \
		'bench laser find query="l" on=false' \
		'bench laser find closed on=true' \
		'bench laser left presenting=false on=false' \
		'bench laser code text=Some("x = 1l\n") on=false' \
		'bench laser code palette on=true' \
		'bench laser code cursor typed=dot moved=dot' \
		'bench laser button before shown=true on=true active=true' \
		'bench laser button pressed shown=true on=false active=false' \
		'bench laser button again shown=true on=true active=true' \
		'bench laser code left on=false' \
		'bench laser button left shown=false on=false active=false'
}

# The keys that turn a presented diagram's page and a presented PDF's, each previous-page key
# mirroring its next-page one, on a deck of pages fitted shorter than half the view too, which a
# turn has to go on from at the top and the status bar names while presenting, reading naming the
# page under the middle. That deck read at Fit Height ends at its last page's bottom, and
# presenting it shows each page alone and centred, the wheel, Up, Down, Page Up and Page Down
# turning it too, as does a click in the scrollbar's trough, a page towards it with Shift and to the
# page under it without, the same click scrolling the deck read, and a drag of the slider, while the
# page at the top stays there on the way in and out, and Go to Page
# closed by Return or Escape, the laser up or not, leaves the keyboard on the page, as Escape in the
# sidebar's search does, presentation staying on (DESIGN.md, Find bar, Status bar, Views and Zoom).
drill_paging() {
	test -e "$pdfium" || { echo "SKIPPED the paging drill: no libpdfium"; return 0; }
	launch 120 ACCENT_BENCH_CHROME=paging >"$dir/paging"
	for kind in diagram pdf; do
		has "$dir/paging" \
			"bench paging $kind Right 2>3" "bench paging $kind Left 2>1" \
			"bench paging $kind space 2>3" "bench paging $kind shift+space 2>1" \
			"bench paging $kind n 2>3" "bench paging $kind p 2>1" \
			"bench paging $kind End 2>3" "bench paging $kind Home 2>1" \
			"bench paging $kind goto Return 1>3" "bench paging $kind goto Escape 1>2" \
			"bench paging $kind goto laser 1>3 on=false" \
			"bench paging $kind goto sidebar 1>2 presenting=true sidebar=false"
	done
	has "$dir/paging" \
		'bench paging diagram Page_Down 2>3' 'bench paging diagram Page_Up 2>1' \
		'bench paging wide range reading top=3 room=false status="Page 4 of 8"' \
		'bench paging wide reading Right 3>4 status="Page 5 of 8"' \
		'bench paging wide range presented top=3 room=false status="Page 3 of 8"' \
		'bench paging wide alone presented page=3 centred=true beside=0' \
		'bench paging wide Right 3>4 status="Page 4 of 8"' \
		'bench paging wide Left 3>2 status="Page 2 of 8"' \
		'bench paging wide space 3>4 status="Page 4 of 8"' \
		'bench paging wide shift+space 3>2 status="Page 2 of 8"' \
		'bench paging wide n 3>4 status="Page 4 of 8"' \
		'bench paging wide p 3>2 status="Page 2 of 8"' \
		'bench paging wide End 3>8 status="Page 8 of 8"' \
		'bench paging wide Home 3>1 status="Page 1 of 8"' \
		'bench paging wide end 8 "Page 8 of 8" Left 7 "Page 7 of 8"' \
		'bench paging wide notch_down 3>4 status="Page 4 of 8"' \
		'bench paging wide alone notch_down page=4 centred=true beside=0' \
		'bench paging wide notch_up 3>2 status="Page 2 of 8"' \
		'bench paging wide alone notch_up page=2 centred=true beside=0' \
		'bench paging wide Down 3>4 status="Page 4 of 8"' \
		'bench paging wide alone Down page=4 centred=true beside=0' \
		'bench paging wide Up 3>2 status="Page 2 of 8"' \
		'bench paging wide alone Up page=2 centred=true beside=0' \
		'bench paging wide Page_Down 3>4 status="Page 4 of 8"' \
		'bench paging wide alone Page_Down page=4 centred=true beside=0' \
		'bench paging wide Page_Up 3>2 status="Page 2 of 8"' \
		'bench paging wide alone Page_Up page=2 centred=true beside=0' \
		'bench paging wide scrollbar down 3>4 status="Page 4 of 8"' \
		'bench paging wide alone scrollbar_down page=4 centred=true beside=0' \
		'bench paging wide scrollbar up 3>2 status="Page 2 of 8"' \
		'bench paging wide alone scrollbar_up page=2 centred=true beside=0' \
		'bench paging wide scrollbar warp 3>6 status="Page 6 of 8"' \
		'bench paging wide alone scrollbar_warp page=6 centred=true beside=0' \
		'bench paging wide scrollbar drag 3>6 status="Page 6 of 8"' \
		'bench paging wide alone scrollbar_drag page=6 centred=true beside=0' \
		'bench paging wide range left top=3 room=false status="Page 4 of 8"' \
		'bench paging wide scrollbar reading 3>5 status="Page 6 of 8"'
}

drill_sort() {
	mkdir "$vault/Alpha" "$vault/beta"
	for f in c a B beta/inner; do
		echo "# $f" >"$vault/$f.md"
		sleep 0.1
	done
	touch -m -d @3000 "$vault/a.md"
	touch -m -d @1000 "$vault/B.md"
	touch -m -d @2000 "$vault/c.md"
	touch -m -d @500 "$vault/Alpha"
	touch -m -d @4000 "$vault/beta"
	launch 60 ACCENT_BENCH_SORT=1 >"$dir/sort"
	has "$dir/sort" \
		'bench sort name-asc ["Alpha", "beta", "a.md", "B.md", "c.md"] open=true' \
		'bench sort name-desc ["beta", "Alpha", "c.md", "B.md", "a.md"] open=true' \
		'bench sort modified-new ["Alpha", "beta", "a.md", "c.md", "B.md"] open=true' \
		'bench sort modified-old ["Alpha", "beta", "B.md", "c.md", "a.md"] open=true' \
		'bench sort created-new ["Alpha", "beta", "B.md", "a.md", "c.md"] open=true' \
		'bench sort created-old ["Alpha", "beta", "c.md", "a.md", "B.md"] open=true' \
		'bench sort among ["beta", "a.md", "c.md", "B.md", "Alpha"] open=true' \
		'bench sort session modified-new'
}

# Where the keyboard is after each way Sort Files used to keep it: the window coming up, Files shown
# by Ctrl+Shift+E from the Search box, the Sort menu closed by Escape and by an item, opened by its
# action, and the Git pane hidden while in front; then the window coming up on the note it left.
drill_sort_focus() {
	echo "# Note" >"$vault/note.md"
	git -C "$vault" init -q
	launch 60 ACCENT_BENCH_SORT=focus >"$dir/sort-focus"
	launch 60 ACCENT_BENCH_SORT=startup >>"$dir/sort-focus"
	has "$dir/sort-focus" \
		'bench sort focus startup none' \
		'bench sort focus search sidebar:GtkText' \
		'bench sort focus pane-files tree files=true' \
		'bench sort focus opened menu' \
		'bench sort focus escape document' \
		'bench sort focus item document sort=name-desc' \
		'bench sort focus action menu' \
		'bench sort focus action-escape document' \
		'bench sort focus git-hidden tree files=true' \
		'bench sort focus restored document'
}

# Links in the root, Show Hidden Files on: one to nothing marked, an editor's lock never listed
# (one there from the start and one made while open), a dot-named link to a file outside listed,
# and a link into the vault listed beside the file it names, dimmed with a link after its name,
# the index holding the file once; then the marked one listed so once its file is written; last
# a second link's name, which a link and Go to File find the file by, Go to File in one row
# though the window opened the link by its own path too.
drill_dangling() {
	mkdir "$vault/real"
	ln -s real/x.md "$vault/link.md"
	ln -s user@host.1:1 "$vault/.#note.md"
	echo "# Outside" >"$dir/outside.md"
	ln -s "$dir/outside.md" "$vault/.linked.md"
	echo "# Pre" >"$vault/real/pre.md"
	ln -s real/pre.md "$vault/pre.md"
	ln -s real/pre.md "$vault/shortcut.md"
	launch 60 ACCENT_BENCH_DANGLING=1 >"$dir/dangling"
	has "$dir/dangling" \
		'bench dangling open show_hidden=Some(true) link.md=b .#note.md=- .linked.md=fi pre.md=f+link real/pre.md=fi' \
		'bench dangling made gone.md=b .#other.md=-' \
		'bench dangling target link.md=f+link real/x.md=fi once=true' \
		'bench dangling alias followed=Some("real/pre.md")' \
		'bench dangling goto ["alias shortcut.md real/pre.md"]'
}

# Open Folder… on the primary menu after Open File…, and a folder outside the vault handed to it
# listed under its heading, its own .gitignore dimming its build folder and a dot-named file
# dimmed, a file written in it listed within a second, one opened from its row as a tab on its own
# path, its text found by the Search pane under a heading of its own, a link to a folder inside it
# revealed there rather than listed twice, a folder of the vault handed to Open Folder… revealed in
# the vault and the folder holding the vault refused, and the arrow keys walking from the vault's
# last row over the heading into the folder, a file's tab revealed in it, a note's link climbing
# out of the vault followed in the preview, a PDF in HOME, a scratch one, opened at the page a link
# names, from home, absolute or a wikilink's, and a note there at the heading, each from the
# preview, the editor and a notebook's cell, and the folder taken out again by its ×, clicked
# through XTEST.
drill_outside() {
	export HOME="$dir/home"
	mkdir "$HOME"
	out=$dir/out
	mkdir -p "$out/sub" "$out/build" "$vault/notes"
	echo 'build/' >"$out/.gitignore"
	printf '# A\nzorblatoutside\n' >"$out/a.md"
	echo 'built zorblatoutside' >"$out/build/b.md"
	echo 'deep' >"$out/sub/c.md"
	echo '# N' >"$vault/notes/n.md"
	launch 60 ACCENT_BENCH_OUTSIDE="$out" >"$dir/outside"
	has "$dir/outside" \
		'bench outside menu after_open_file=Some("Open Folder…")' \
		'bench outside listed rows=["~:di", "~/build:d-dim", "~/sub:di", "~/.gitignore:fi-dim", "~/a.md:fi"]' \
		'bench outside down from=notes to=Some("~")' \
		'bench outside relisted fresh.md=true' \
		'bench outside opened key=Some("~/a.md")' \
		'bench outside search rows=Some(["Outside the Vault", "a.md"])' \
		'bench outside nested selected=Some("~/sub") roots=1' \
		'bench outside vault selected=Some("notes") roots=1' \
		'bench outside reveal selected=Some("~/a.md")' \
		'bench outside preview followed=true selected=Some("~/sub")' \
		'bench outside cell selected=Some("~/sub")' \
		'bench outside page preview Some(3)' \
		'bench outside page editor Some(3)' \
		'bench outside page cell Some(3)' \
		'bench outside absolute preview Some(3)' \
		'bench outside absolute editor Some(3)' \
		'bench outside absolute cell Some(3)' \
		'bench outside wikilink preview Some(3)' \
		'bench outside wikilink editor Some(3)' \
		'bench outside wikilink cell Some(3)' \
		'bench outside heading preview Some(5)' \
		'bench outside heading editor Some(5)' \
		'bench outside heading cell Some(5)' \
		'bench outside removed heading=false roots=0'
}

# The Graph tab opened on the whole vault, then unchecked round a note: the notes it links to and
# is linked from, a ghost for one not written yet, a press opening a note beside the graph as the
# other pane's preview with the keyboard left on the graph and growing the graph by its links,
# Info and Outline speaking for the note in front, the tab back with the session, its roots too,
# started again round a note it does not hold, settled in one frame with animations off, and
# opened on the whole vault again once closed.
drill_graph() {
	printf '# Alpha\n[[b]] [[c]] [[gone]] #topic ![[pic.png]]\n' >"$vault/a.md"
	echo '[[c]]' >"$vault/b.md"
	echo '[[f]]' >"$vault/c.md"
	echo 'alone' >"$vault/d.md"
	echo 'end' >"$vault/f.md"
	echo 'alone' >"$vault/lone.md"
	echo '[[a]]' >"$vault/e.md"
	echo 'import util' >"$vault/main.py"
	echo 'x = 1' >"$vault/util.py"
	cp "$repo/docs/guide/social-preview.png" "$vault/pic.png"
	launch 120 ACCENT_BENCH_GRAPH=check:a.md >"$dir/graph"
	launch 60 ACCENT_BENCH_GRAPH=restored >>"$dir/graph"
	expect graph
}

# GNOME Shell's search (`accent --search-provider`) asked as the shell asks it: the files the
# vault's index answers, its terms in any order, a host's address in the recent vaults answering
# nothing, their rows, and a row opened as `accent <vault> <file>` opens it. Each line is said
# with the call it answers.
drill_search_provider() {
	cli=$(dirname "$accent")/accent-cli
	test -x "$cli" || { echo "SKIPPED the search provider drill: no accent-cli"; return 0; }
	command -v gdbus >/dev/null || { echo "SKIPPED the search provider drill: no gdbus"; return 0; }
	mkdir -p "$vault/sub" "$XDG_CONFIG_HOME/accent"
	printf '# Alpha\nThe zebrafish swims.\n' >"$vault/a.md"
	printf '# Beta\nzebrafish again\n' >"$vault/sub/b.md"
	"$cli" index --vault "$vault" >/dev/null 2>&1
	printf 'recent_vaults = ["ssh://box/srv/x", "%s"]\n' "$vault" >"$XDG_CONFIG_HOME/accent/config.toml"
	name=io.github.stroblme.Accent.SearchProvider
	ask() {
		method=$1
		shift
		printf '%s ' "$method"
		gdbus call --session --dest $name --object-path /io/github/stroblme/Accent/SearchProvider \
			--method "org.gnome.Shell.SearchProvider2.$method" "$@" |
			sed "s|$vault|VAULT|g; s|'gicon': <'[^']*'>|'gicon': <icon>|g"
	}
	a="'[\"$vault\",\"a.md\"]'" b="'[\"$vault\",\"sub/b.md\"]'"
	"$accent" --search-provider &
	provider=$!
	gdbus wait --session --timeout 10 $name
	{
		ask GetInitialResultSet '["swims"]'
		ask GetInitialResultSet '["again"]'
		ask GetSubsearchResultSet "[$a, $b]" '["swims", "zebrafish"]'
		ask GetResultMetas "[$a, $b]"
		ask ActivateResult "$a" '["swims"]' 0
		gdbus wait --session --timeout 30 io.github.stroblme.Accent
	} >"$dir/provider"
	# What the provider started, its one child.
	app=$(cat /proc/$provider/task/*/children | tr -d ' \n')
	echo "Opened $(tr '\0' ' ' </proc/"$app"/cmdline | cut -d' ' -f2- | sed "s|$vault|VAULT|; s| $||")" \
		>>"$dir/provider"
	kill "$app" $provider
	has "$dir/provider" \
		"GetInitialResultSet (['[\"VAULT\",\"a.md\"]'],)" \
		"GetInitialResultSet (['[\"VAULT\",\"sub/b.md\"]'],)" \
		"GetSubsearchResultSet (['[\"VAULT\",\"a.md\"]'],)" \
		"GetResultMetas ([{'description': <'The zebrafish swims.'>, 'gicon': <icon>, 'id': <'[\"VAULT\",\"a.md\"]'>, 'name': <'Alpha'>}, {'description': <'zebrafish again'>, 'gicon': <icon>, 'id': <'[\"VAULT\",\"sub/b.md\"]'>, 'name': <'Beta'>}],)" \
		"ActivateResult ()" \
		"Opened VAULT a.md"
}

for part in "$repo"/build-aux/drills/*.sh; do
	# shellcheck source=/dev/null
	. "$part"
done

if [ -n "${HEADLESS_DIR-}" ]; then
	# Inside the launch headless.sh set up for the one drill named.
	dir=$HEADLESS_DIR vault=$HEADLESS_DIR/vault
	"drill_$1"
else
	# shellcheck disable=SC2046 # one word per drill name
	[ $# -gt 0 ] || set -- $(sed -n 's/^drill_\([a-z_]*\)() {$/\1/p' "$0" "$repo"/build-aux/drills/*.sh)
	failed=
	for drill; do
		echo "drill $drill"
		"$repo/build-aux/headless.sh" "$0" "$accent" "$pdfium" "$drill" || failed="$failed $drill"
	done
	[ -z "$failed" ] || { echo "failed:$failed"; exit 1; }
fi
