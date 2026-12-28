# shellcheck shell=sh
# Drills on comparisons, the history and the Git pane, read in and run by build-aux/drills.sh.

# The vault a repository: note.md committed twice, and untracked.md a row in Changes, which a
# drill waits for.
history_repo() {
	note() { awk -v at="$1" 'BEGIN { for (i = 1; i <= 80; i++) print (i % at ? "Line " i : "Changed " i) ".\n" }'; }
	commit() { git -C "$vault" -c user.name=drill -c user.email=drill@invalid -c commit.gpgsign=false commit -qam "$1"; }
	git -C "$vault" init -q
	note 1000 >"$vault/note.md"
	git -C "$vault" add note.md
	commit one
	note 30 >"$vault/note.md"
	commit two
	echo "# Untracked" >"$vault/untracked.md"
}

# A file from the history, Show Changes let go, shows the commit's version alone from the line the
# comparison had at its top, and the comparison again once it is pressed, and the palette's Show
# Changes lets it go again.
drill_history_file() {
	history_repo
	launch 60 ACCENT_BENCH_COMPARE=row:commit:note.md >"$dir/history-file"
	grep -Eqx 'bench compare_row alone offered=true shown=true text=true top=([0-9]+)->\1' "$dir/history-file" ||
		{ cat "$dir/history-file"; return 1; }
	has "$dir/history-file" 'bench compare_row alone pressed shown=false down=true' \
		'bench compare_row alone action listed=true ran=true shown=true state=Some(false)'
	# A notebook's version alone is shown in the notebook viewer, read only.
	nb() { printf '{"cells": [{"cell_type": "markdown", "metadata": {}, "source": ["# Title"]}, {"cell_type": "code", "execution_count": null, "metadata": {}, "outputs": [], "source": ["x = %s"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 5}\n' "$1" >"$vault/nb.ipynb"; }
	nb 1
	git -C "$vault" add nb.ipynb
	commit nb-one
	nb 2
	commit nb-two
	launch 60 ACCENT_BENCH_COMPARE=row:commit:nb.ipynb >"$dir/history-notebook"
	has "$dir/history-notebook" 'bench compare_row alone notebook cells=2 rewritable=false found=true'
}

# The vault a repository of one diagram, d.drawio, committed twice and changed again in the working
# tree, and its copy d.xml, a diagram by its text alone. The second commit moves `a`, relabels `b`,
# removes `c`, adds `d`, widens Page-1, renames Page-2 and adds Page-3; the working tree fills `a`.
diagram_repo() {
	shape() { printf '<mxCell id="%s" value="%s" style="%s" parent="1" vertex="1"><mxGeometry x="%s" y="%s" width="60" height="40" as="geometry"/></mxCell>' "$@"; }
	page() { printf '<diagram id="%s" name="%s"><mxGraphModel %s><root><mxCell id="0"/><mxCell id="1" parent="0"/>%s</root></mxGraphModel></diagram>' "$1" "$2" "${4-}" "$3"; }
	edge='<mxCell id="e" parent="1" source="a" target="b" edge="1"><mxGeometry relative="1" as="geometry"/></mxCell>'
	write() { printf '<mxfile>%s</mxfile>\n' "$*" | tee "$vault/d.xml" >"$vault/d.drawio"; }
	commit() { git -C "$vault" -c user.name=drill -c user.email=drill@invalid -c commit.gpgsign=false commit -qam "$1"; }
	git -C "$vault" init -q
	write "$(page p1 Page-1 "$(shape a A '' 10 10)$(shape b B '' 100 10)$edge$(shape c C '' 200 10)")" \
		"$(page p2 Page-2 "$(shape x X '' 10 10)")"
	git -C "$vault" add d.drawio d.xml
	commit one
	wide='pageWidth="1000"'
	write "$(page p1 Page-1 "$(shape a A '' 10 60)$(shape b Bee '' 100 10)$edge$(shape d D '' 300 10)" "$wide")" \
		"$(page p2 Overview "$(shape x X '' 10 10)")" "$(page p3 Page-3 "$(shape y Y '' 10 10)")"
	commit two
	write "$(page p1 Page-1 "$(shape a A 'fillColor=#ffcc00;' 10 60)$(shape b Bee '' 100 10)$edge$(shape d D '' 300 10)" "$wide")" \
		"$(page p2 Overview "$(shape x X '' 10 10)")" "$(page p3 Page-3 "$(shape y Y '' 10 10)")"
}

# A diagram's comparison opens on its drawing, the new version marked with what was added and
# changed on the first page with changes, and flips to the old one marked with what was removed
# and changed, keeping its zoom and place though the page was widened. `o`, `n` and `p` on the
# canvas and Next Change step through the changes top to bottom, flipping to the version that
# holds each, on to the next page with any and round. Show Changes let go leaves the commit's
# drawing alone and unmarked, Show Drawing let go the XML comparison, built only then, and the
# working tree's row of a diagram opens a comparison too, an `.xml`'s once its text has said it is
# one, its deleted file drawn as the old version alone (DESIGN.md, Comparison). An `.xml`'s whose
# first read fails says so in the file's own tab, which, kept, shows the diagram once Retry has
# drawn the comparison in a tab of its own, and kept, a working tree's comparison comes back drawn
# after a restart, an `.xml`'s too.
drill_compare_drawing() {
	diagram_repo
	launch 60 ACCENT_BENCH_COMPARE=drawing:d.drawio >"$dir/drawing"
	launch 60 ACCENT_BENCH_COMPARE=drawing:worktree:d.drawio >>"$dir/drawing"
	launch 60 ACCENT_BENCH_FAIL_GIT_READ=1 ACCENT_BENCH_COMPARE=drawing:retry:d.xml >"$dir/drawing-retry"
	has "$dir/drawing-retry" 'bench compare_drawing failed in=Some("d.xml")' \
		'bench compare_drawing retried drawn=Some(true) file=Some("diagram") failed=false toasts=0'
	launch 60 ACCENT_BENCH_COMPARE=drawing:worktree:d.xml >"$dir/drawing-xml"
	worktree='bench compare_drawing worktree doc=diff toasts=0 counts=+0-0~1'
	deleted='bench compare_drawing deleted page=0 counts=+0-4~0 side=old marks=4 current=- flip=true note=""'
	has "$dir/drawing-xml" "$worktree" "$deleted"
	launch 60 ACCENT_BENCH_COMPARE=drawing:kept:d.drawio,d.xml >"$dir/drawing-kept"
	launch 60 ACCENT_BENCH_COMPARE=drawing:back:d.drawio,d.xml >>"$dir/drawing-kept"
	for side in kept back; do
		for rel in d.drawio d.xml; do
			has "$dir/drawing-kept" "bench compare_drawing $side diff:worktree:$rel drawn=Some(true)"
		done
	done
	first='page=0 counts=+1-1~2' note='note="Page settings changed"' last='page=2 counts=+1-0~0'
	has "$dir/drawing" \
		"bench compare_drawing opened $first side=new marks=3 current=- flip=true $note" \
		'bench compare_drawing pages ["Page-1 +1 −1 ~2", "Page-2 → Overview", "Page-3 (added)"]' \
		"bench compare_drawing old listed=true $first side=old marks=3 current=- flip=true $note kept=true" \
		"bench compare_drawing key o $first side=old marks=3 current=- flip=true $note" \
		"bench compare_drawing key o $first side=new marks=3 current=- flip=true $note" \
		"bench compare_drawing key n $first side=new marks=3 current=b flip=true $note" \
		"bench compare_drawing key p $last side=new marks=1 current=y flip=true note=\"\"" \
		"bench compare_drawing next $first side=new marks=3 current=b flip=true $note" \
		"bench compare_drawing next $first side=old marks=3 current=c flip=true $note" \
		"bench compare_drawing next $first side=new marks=3 current=d flip=true $note" \
		"bench compare_drawing next $first side=new marks=3 current=a flip=true $note" \
		"bench compare_drawing next $last side=new marks=1 current=y flip=true note=\"\"" \
		"bench compare_drawing alone $first side=new marks=0 current=b flip=false note=\"\"" \
		"bench compare_drawing again $first side=new marks=3 current=b flip=true $note" \
		'bench compare_drawing text built=false' 'bench compare_drawing text built=true' \
		'bench compare_drawing xml listed=true drawing=Some(false) finder=true next=false' \
		'bench compare_drawing drawing again=Some(true) finder=false' \
		"$worktree" "$deleted"
}

# The Git pane on a slow link, each git call held 40 ms: a Stage, an Unstage, a Commit, a Sync and
# a branch switch hold the pane until the refresh after them shows what they did, a Stage pressed
# while an older refresh is on its way included, and a Commit pressed the moment a Stage lets go
# commits what was staged. A pick of a repository never picked shows the pane's bar until its
# rows come. The status bar's branch is its first control, and is dimmed with "Fetching…" while the
# background fetch runs, and the fetch on opening has found the upstream's commit. The vault a
# repository of 210 commits, one behind its upstream, with a branch `other`, and a second
# repository in it, for a pick.
drill_git_refresh() {
	for r in "$vault" "$vault/inner"; do
		git init -q -b main "$r"
		git -C "$r" config user.name drill
		git -C "$r" config user.email drill@invalid
		git -C "$r" config commit.gpgsign false
	done
	for f in note other; do echo "# $f" >"$vault/$f.md"; echo "# $f" >"$vault/inner/$f.md"; done
	git -C "$vault/inner" add -A
	git -C "$vault/inner" commit -qm one
	git -C "$vault" add note.md other.md
	git -C "$vault" commit -qm one
	for i in $(seq 2 210); do echo "$i" >>"$vault/other.md"; git -C "$vault" commit -qam "$i"; done
	git -C "$vault" branch other HEAD~2
	git clone -q --bare "$vault" "$dir/origin.git"
	git -C "$vault" remote add origin "$dir/origin.git"
	git -C "$vault" fetch -q origin
	git -C "$vault" branch -q -u origin/main
	git clone -q "$dir/origin.git" "$dir/peer"
	echo upstream >"$dir/peer/up.md"
	git -C "$dir/peer" add up.md
	git -C "$dir/peer" -c user.name=drill -c user.email=drill@invalid -c commit.gpgsign=false commit -qm up
	git -C "$dir/peer" push -q origin main
	launch 120 ACCENT_BENCH_SLOW_GIT=40 ACCENT_BENCH_GIT=refresh:note.md,other.md >"$dir/git-refresh"
	if grep -Eq '^bench git_refresh .*(ms=timeout|stale=[1-9]|bare=[1-9])' "$dir/git-refresh" ||
		[ "$(grep -c '^bench git_refresh .* stale=0 bare=0$' "$dir/git-refresh")" -ne 18 ]; then
		cat "$dir/git-refresh"
		return 1
	fi
	has "$dir/git-refresh" 'bench git_refresh stage_commit committed=note.md' \
		'bench git_bar opened first=true fetching=false tip=Sync counts=↓1' \
		'bench git_bar fetch first=true fetching=true tip=Fetching…' \
		'bench git_bar fetched first=true fetching=false tip=Sync'
}

# A history whose first `git log` fails, as one over a link that drops does, says so in its place
# with Retry and no toast, and Retry brings its rows.
drill_git_log_failed() {
	history_repo
	launch 60 ACCENT_BENCH_FAIL_GIT_LOG=1 ACCENT_BENCH_GIT=log_failed >"$dir/git-log-failed"
	has "$dir/git-log-failed" \
		'bench git_log_failed why="the host did not answer." rows=0 toasted=false' \
		'bench git_log_failed retried failure=None rows=true'
}

# On a slow host, each read held 800 ms, a Git row's tab is up before git answers and shows the
# loading page: one of its own for a file from the history, which opens with its unchanged runs
# hidden as a quick one does, and the file's own for a change in the working tree. The first read
# of each fails, which the tab says with Retry and no toast, Retry comparing again. The commit's
# row goes first, the second launch restoring its tab on the loading page.
drill_compare_loading() {
	history_repo
	export ACCENT_BENCH_SLOW_READ=800 ACCENT_BENCH_FAIL_GIT_READ=1
	launch 60 ACCENT_BENCH_COMPARE=row:commit:note.md >"$dir/compare-loading"
	launch 60 ACCENT_BENCH_COMPARE=row:untracked.md >>"$dir/compare-loading"
	has "$dir/compare-loading" 'bench compare_row at_once file=None diff=Some("diff/loading")' \
		'bench compare_row failed file=None diff=Some("diff/failed") retry=true toasts=0' \
		'bench compare_row restored Some("diff/loading")' \
		'bench compare_row at_once file=Some("loading/loading") diff=None' \
		'bench compare_row failed file=Some("loading/failed") diff=None retry=true toasts=0'
	grep -Eq '^bench compare_row opened key=.* hidden=[1-9]' "$dir/compare-loading" &&
		grep -q '^bench compare_row opened rel="untracked.md"' "$dir/compare-loading" ||
		{ cat "$dir/compare-loading"; return 1; }
}

# On a slow host a file's tab never shows the whole file ahead of the comparison asked of it, which
# reads as a file with no changes: the loading page is up until it is in, for a file open already
# too, and one that does not come gives the file back as it was. The second launch restores one.
drill_compare_waiting() {
	lines() { awk -v at="$1" 'BEGIN { for (i = 1; i <= 80; i++) print (i % at ? "Line " i : "Changed " i) ".\n" }'; }
	commit() { git -C "$vault" -c user.name=drill -c user.email=drill@invalid -c commit.gpgsign=false commit -qam "$1"; }
	notebook() { printf '{"cells": [{"cell_type": "markdown", "id": "a", "metadata": {}, "source": ["%s"]}], "metadata": {}, "nbformat": 4, "nbformat_minor": 5}' "$1"; }
	git -C "$vault" init -qb main
	for file in long other staged reading conflict plain; do lines 1000 >"$vault/$file.md"; done
	notebook A >"$vault/nb.ipynb"
	git -C "$vault" add .
	commit one
	git -C "$vault" switch -qc side
	echo "# Side" >"$vault/conflict.md"
	commit side
	git -C "$vault" switch -q main
	echo "# Main" >"$vault/conflict.md"
	commit two
	git -C "$vault" -c user.name=drill -c user.email=drill@invalid merge -q side >/dev/null 2>&1 || true
	for file in long other staged reading; do lines 30 >"$vault/$file.md"; done
	notebook B >"$vault/nb.ipynb"
	launch 90 ACCENT_BENCH_COMPARE=waiting:first >"$dir/compare-waiting"
	launch 60 ACCENT_BENCH_SLOW_READ=800 ACCENT_BENCH_COMPARE=waiting:back >>"$dir/compare-waiting"
	export HOME="$dir/home" SHELL=/bin/sh
	mkdir "$HOME"
	ACCENT_BENCH_COMPARE=waiting:loose timeout 60 "$accent" --terminal "$vault" >>"$dir/compare-waiting"
	fuser -k "$TMPDIR/accent-$(id -u)/hold-3.lock" >/dev/null 2>&1 || true
	expect compare-waiting
}

# A changed notebook is compared in a tab of its own, as a diagram is, its own tab holding no text
# to compare in; so is a marimo one, which only its text tells from a program, and an SVG. The second
# launch restores two, and both run on a remote vault as well, whose host is this machine
# (build-aux/fake-ssh.sh).
drill_compare_notebook() {
	export HOME="$dir/home"
	mkdir -p "$HOME" "$dir/bin" "$dir/app/lib/accent"
	cp "$accent" "$dir/app/accent"
	cp "$(dirname "$accent")/accent-cli" "$dir/app/lib/accent/accent-cli-$(uname -m)"
	ln -s "$repo/build-aux/fake-ssh.sh" "$dir/bin/ssh"
	drill_git() { git -c user.name=drill -c user.email=drill@invalid -c commit.gpgsign=false -C "$@"; }
	jupyter() { printf '{"cells": [{"cell_type": "code", "id": "a", "execution_count": null, "metadata": {}, "outputs": [], "source": ["x = %s"]}],\n "metadata": {}, "nbformat": 4, "nbformat_minor": 5}\n' "$1"; }
	marimo() { printf 'import marimo\n\napp = marimo.App()\n\n\n@app.cell\ndef _():\n    x = %s\n    return\n\n\nif __name__ == "__main__":\n    app.run()\n' "$1"; }
	versions() {
		for file in nb stale; do jupyter "$2" >"$1/$file.ipynb"; done
		marimo "$2" >"$1/app.py"
		echo "x = $2" >"$1/plain.py"
		echo "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"${2}0\" height=\"10\"/>" >"$1/logo.svg"
	}
	sides() {
		for file in merge ours; do jupyter "$2" >"$1/$file.ipynb"; done
		marimo "$2" >"$1/merge.py"
	}
	for at in "$vault" "$dir/host"; do
		mkdir -p "$at"
		git -C "$at" init -qb main
		echo "# Note" >"$at/note.md"
		versions "$at" 1
		sides "$at" 1
		git -C "$at" add .
		drill_git "$at" commit -qm one
		git -C "$at" switch -qc side
		sides "$at" 2
		drill_git "$at" commit -qam side
		git -C "$at" switch -q main
		sides "$at" 3
		drill_git "$at" commit -qam two
		drill_git "$at" merge -q side >/dev/null 2>&1 || true
		git -C "$at" checkout -q --ours ours.ipynb
		versions "$at" 2
	done
	launch 240 ACCENT_BENCH_COMPARE=notebook:first >"$dir/compare-notebook"
	launch 120 ACCENT_BENCH_COMPARE=notebook:back >>"$dir/compare-notebook"
	expect compare-notebook
	for step in first back; do
		env PATH="$dir/bin:$PATH" ACCENT_BENCH_COMPARE=notebook:$step timeout 240 "$dir/app/accent" "ssh://box$dir/host"
	done >"$dir/remote"
	grep '^bench' "$dir/compare-notebook" >"$dir/here"
	grep '^bench' "$dir/remote" | diff -u "$dir/here" -
}

# A view let go of while a window still has it as its focus, as a window keeps one that left it
# until its next frame: told it lost the keyboard after that, it has to be whole still (a GTK
# critical otherwise, which `compare_loading` met on a slow runner).
drill_compare_released() {
	launch 30 ACCENT_BENCH_COMPARE=released >"$dir/compare-released"
	has "$dir/compare-released" 'bench compare_released focused=true released=true'
}

# Keep Theirs and Keep Mine once the note under the open comparison was renamed, its old name taken
# by another file, or went with its folder, was deleted or was written from outside: each acts on
# the files where they are now, and a version leaves for the trash only once the other is on disk.
# A note accent itself renamed first has its copy under its new name for the banner to find.
# The trash is the scratch one, for which HOME has to be on the vault's file system.
drill_compare_keep() {
	mkdir -p "$dir/home"
	export HOME="$dir/home"
	launch 150 ACCENT_BENCH_COMPARE=keep >"$dir/keep"
	expect keep compare_keep
}
