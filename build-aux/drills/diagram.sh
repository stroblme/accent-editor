# shellcheck shell=sh
# Drills on diagrams, read in and run by build-aux/drills.sh.

# A diagram's pages turned by real wheel notches: pulled off their edge while edited, turned at the
# third notch, a spin turning a page every third, and a presented one turned by a notch (DESIGN.md,
# Diagram).
drill_diagram_spring() {
	launch 60 ACCENT_BENCH_DIAGRAM_NAV=spring:spring.drawio >"$dir/spring"
	has "$dir/spring" \
		'bench nav spring one notch page=1 pull=21 rested=0' \
		'bench nav spring two notches page=1 pull=43 rested=0' \
		'bench nav spring three notches page=2 pull=43 rested=0' \
		'bench nav spring a spin of six page=4 pull=43 rested=0' \
		'bench nav spring one notch up page=4 pull=-21 rested=0' \
		'bench nav spring presented one notch page=5 pull=0'
}

# A steady wheel reading on through a diagram's pages: fitted ones edited a page every third notch,
# at 120 ms a notch and at 450 ms, the page springing back between, presented ones a page a notch,
# pages taller than the view scrolled through and turned at each edge, down and up, and Alt paging
# them a notch a page onto each one's top at the zoom it was at (DESIGN.md, Diagram).
drill_diagram_steady() {
	launch 90 ACCENT_BENCH_DIAGRAM_NAV=steady:steady.drawio >"$dir/steady"
	has "$dir/steady" \
		'bench nav steady fitted nine at 120 ms pages=1>2>3>4 pull=0' \
		'bench nav steady fitted nine at 450 ms pages=1>2>3>4 pull=0' \
		'bench nav steady presented four at 120 ms pages=1>2>3>4>5 pull=0' \
		'bench nav steady tall down twenty-eight at 120 ms pages=1>2>3 pull=0' \
		'bench nav steady tall up twenty-eight at 120 ms pages=4>3>2 pull=0' \
		'bench nav steady tall alt down three at 120 ms pages=1>2>3>4 pull=0' \
		'bench nav steady alt down page=4 zoom=1.00 on_top=true' \
		'bench nav steady tall alt up three at 120 ms pages=4>3>2>1 pull=0' \
		'bench nav steady alt up page=1 zoom=1.00 on_top=true'
}

# A diagram's labels found in the find bar through its pages and round, every hit on the page
# painted in the editor's match colours while the bar is up, by a regular expression and not by
# one that does not compile, a page gone to from Go to Diagram Page…, F3 and
# Shift+F3 stepping on with the bar put away, and a label edited under the bar, the edit undone
# and the file changed on disk matched again at once, the hit shown kept, the bar's readout left
# to the note in front while the diagram behind it is read again (DESIGN.md, Find bar).
drill_diagram_find() {
	launch 60 ACCENT_BENCH_DIAGRAM_NAV=find:find.drawio >"$dir/find"
	has "$dir/find" \
		'bench nav find alpha readout="1 of 2" page=1 selected=["a"]' \
		'bench nav find painted hit=true other=false' \
		'bench nav find next readout="2 of 2" page=2 selected=["c"]' \
		'bench nav find round readout="1 of 2" page=1 selected=["a"]' \
		'bench nav find regex readout="1 of 1" page=1 selected=["b"]' \
		'bench nav find invalid readout="Invalid pattern" page=1 selected=["b"]' \
		'bench nav find go to page 3 readout="" page=3 selected=[]' \
		'bench nav find closed next readout="2 of 2" page=2 selected=["c"]' \
		'bench nav find painted closed=false' \
		'bench nav find closed previous readout="1 of 2" page=1 selected=["a"]' \
		'bench nav find painted dark=true readable=true' \
		'bench nav find edited readout="2 of 2" page=3 selected=["e"]' \
		'bench nav find undone readout="1 of 1" page=3 selected=["e"]' \
		'bench nav find painted edited=true undone=false' \
		'bench nav find reloaded readout="2 of 2" page=3 selected=["e"]' \
		'bench nav find painted reloaded=true' \
		'bench nav find behind readout="No results" diagram="1 of 1"'
}

# A diagram's links shown with Ctrl held and followed by a click on that popover or on a presented
# page, Ctrl+click and a plain click while editing selecting, and the popover of a link near each
# corner of the pane inside it, below a link at the top and above one at the foot, as is one
# whose thumbnail of a page taller than the pane is cut to the room and centred above its wider
# caption (DESIGN.md, Diagram). Then a presented click opens the note a link names beside the
# diagram, not the one of that name at the root (Preferences), and Go to Definition on a note's
# link to a page opens the diagram there, open already or not, or says there is no such page.
drill_diagram_links() {
	launch 60 ACCENT_BENCH_DIAGRAM_NAV=links:d/links.drawio >"$dir/links"
	has "$dir/links" \
		'bench nav link preview=Some("https://example.org/")' \
		'bench nav link ctrl-click page=1 selected=["go"]' \
		'bench nav link popover page=2 selected=[]' \
		'bench nav link click page=2 selected=["back"]' \
		'bench nav link presented click page=1 selected=[]' \
		'bench nav link corner top-left side=Bottom inside=true' \
		'bench nav link corner top-right side=Bottom inside=true' \
		'bench nav link corner bottom-left side=Top inside=true' \
		'bench nav link corner bottom-right side=Top inside=true' \
		'bench nav link tall inside=true' \
		'bench nav link tall centred=true' \
		'bench nav link file opened=Some("d/linked.md")' \
		'bench nav definition open page=Some(2) missing=false' \
		'bench nav definition shut page=Some(2) missing=false' \
		'bench nav definition missing page=Some(2) missing=true'
}

# A diagram's picture named by a path, read beside it in the vault, on the canvas and in a note's
# embed, with no web banner, and drawn again in both as its file changes, goes and comes back.
drill_diagram_file_picture() {
	mkdir -p "$vault/d/pics"
	echo iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGP4z8AARwzEcQCukw/x0F8jngAAAABJRU5ErkJggg== |
		base64 -d >"$vault/d/pics/red.png"
	launch 60 ACCENT_BENCH_DIAGRAM=web:d/pic.drawio:pics/red.png >"$dir/file_picture"
	has "$dir/file_picture" \
		'bench diagram web opened banner=false allowed=false pixel=Some([255, 0, 0]) downloaded=false' \
		'bench diagram web embed pictures=1' \
		'bench diagram web changed banner=false allowed=false pixel=Some([0, 0, 255]) downloaded=false' \
		'bench diagram web changed embed pictures=1 new=true' \
		'bench diagram web removed banner=false allowed=false pixel=Some([255, 255, 255]) downloaded=false' \
		'bench diagram web removed embed pictures=0 new=true' \
		'bench diagram web added banner=false allowed=false pixel=Some([255, 0, 0]) downloaded=false' \
		'bench diagram web added embed pictures=1 new=true'
}

# The same of a diagram outside the vault, whose picture's folder no vault's watcher sees.
drill_diagram_loose_picture() {
	mkdir -p "$dir/loose/pics"
	echo iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAIAAAAmkwkpAAAAEElEQVR4nGP4z8AARwzEcQCukw/x0F8jngAAAABJRU5ErkJggg== |
		base64 -d >"$dir/loose/pics/red.png"
	launch 60 "ACCENT_BENCH_DIAGRAM=web:$dir/loose/pic.drawio:pics/red.png" >"$dir/loose_picture"
	has "$dir/loose_picture" \
		'bench diagram web opened banner=false allowed=false pixel=Some([255, 0, 0]) downloaded=false' \
		'bench diagram web embed pictures=1' \
		'bench diagram web changed banner=false allowed=false pixel=Some([0, 0, 255]) downloaded=false' \
		'bench diagram web changed embed pictures=1 new=true' \
		'bench diagram web removed banner=false allowed=false pixel=Some([255, 255, 255]) downloaded=false' \
		'bench diagram web removed embed pictures=0 new=true' \
		'bench diagram web added banner=false allowed=false pixel=Some([255, 0, 0]) downloaded=false' \
		'bench diagram web added embed pictures=1 new=true'
}

# draw.io's own shapes and pictures behind the banner's Download, which keeps a file only where it
# is the one listed, and draws it on the canvas and in a note's embed. The next launch has them.
drill_diagram_shapes() {
	mkdir -p "$vault/d"
	launch 60 LC_ALL=C.UTF-8 ACCENT_BENCH_DIAGRAM=shapes:d/shapes.drawio >"$dir/shapes"
	# The diagram the session brings back could be drawn, and accent's own list of files read for
	# good, before the drill has put its list in the place of that.
	rm -rf "$XDG_STATE_HOME/accent"
	launch 60 LC_ALL=C.UTF-8 ACCENT_BENCH_DIAGRAM=shapes:d/shapes.drawio >>"$dir/shapes"
	expect shapes "diagram shapes"
}

# A page `accent --export` shrinks to a pixel a unit for `accent-cli mcp`, its 1 wide line on
# whole pixels of that, a line 0 wide drawn a tenth of a pixel wide, a list's marker left of its
# item, a rule across a class box and a table's borders across and down its box, as draw.io draws
# them (DESIGN.md, Diagram).
drill_diagram_render() {
	launch 60 ACCENT_BENCH_DIAGRAM=render >"$dir/render"
	has "$dir/render" 'bench diagram render size=102x1568 line=[255, 0, 255] hairline=true marker=true rule=[154] table=[[1, 2, 46, 47, 90, 91], [1, 2, 51, 61]]'
}

# A picture in a diagram's PDF as pdfium draws it at 72, 99, 150 and 300 dpi, with no seam around
# its box darker than the paper.
drill_diagram_edges() {
	test -e "$pdfium" || { echo "SKIPPED the picture edges drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_DIAGRAM=edges >"$dir/edges"
	has "$dir/edges" 'bench diagram edges drawn=true seams=[0, 0, 0, 0]'
}

# A diagram's PDF as pdfium reads its outline: a bookmark for each page, in order, named as the
# Outline lists it, an unnamed one "Page 2"; and a label's text, as it was typed.
drill_diagram_outline() {
	test -e "$pdfium" || { echo "SKIPPED the diagram outline drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_DIAGRAM=outline >"$dir/outline"
	has "$dir/outline" 'bench diagram outline [(0, "Grüße", Some(0)), (0, "Page 2", Some(1)), (0, "Plan (v2) \\ draft", Some(2)), (0, "图表 ∑ 🚀", Some(3))]' \
		'bench diagram outline text="A label on several lines of cafe\u{301}"'
}

# What real clicks and bands select among a diagram's groups, as draw.io selects, a drag moving
# only what is selected and can move, showing no move where nothing can, and how the groups fit
# what they hold (DESIGN.md, Diagram).
drill_diagram_select() {
	launch 60 ACCENT_BENCH_DIAGRAM=select:select.drawio >"$dir/select"
	has "$dir/select" \
		'bench diagram select band over g ["g", "c", "d"]' \
		'bench diagram select band over c1 ["c1"]' \
		'bench diagram select click c ["g"]' \
		'bench diagram select click c again ["c"]' \
		'bench diagram select click sibling d ["d"]' \
		'bench diagram select click c1 ["G"]' \
		'bench diagram select click c1 again ["g1"]' \
		'bench diagram select click c1 a third time ["c1"]' \
		'bench diagram select click cousin d1 ["g2"]' \
		'bench diagram select click c again moving 2 px ["c"]' \
		'bench diagram select click inside g between its shapes ["c", "d"]' \
		'bench diagram select band from inside g over c2 and d1 ["c2", "d1"]' \
		'bench diagram select first click p1 ["p"]' \
		'bench diagram select first click t1 ["t1"]' \
		'bench diagram select first click xl ["xl"]' \
		'bench diagram select click t1 again ["tb"]' \
		'bench diagram select tb frame (300.0, 280.0, 200.0, 60.0)' \
		'bench diagram select click t1 a third time ["t1"]' \
		'bench diagram select band from lane p over p1 ["p1"]' \
		'bench diagram select band from p moved=false history=(false, false)' \
		'bench diagram select ctrl band from lane p over p1 ["s1", "p1"]' \
		'bench diagram select click s2 moving 4 px []' \
		'bench diagram select click s2 moving 2 px ["s2"]' \
		'bench diagram select cursor s2=Some("move") p1=None' \
		'bench diagram select drag selected s2 unmoved_before=true s2=Some((600.0, 160.0)) history=(true, false)' \
		'bench diagram select drag c of selected g ["g"]' \
		'bench diagram select drag c of selected g g=Some((40.0, 80.0))' \
		'bench diagram select undone true' \
		'bench diagram select drag pinned s2 grid=false guides=0 s2=Some((560.0, 160.0))' \
		'bench diagram select cursor pinned s2=None beside s1=Some("move")' \
		'bench diagram select drag pinned s2 beside s1 s1=Some((600.0, 40.0)) s2=Some((560.0, 160.0))' \
		'bench diagram select ctrl click pinned s2 []' \
		'bench diagram select select all ["g", "c", "d", "G", "g1", "c1", "c2", "g2", "d1", "d2", "p", "p1", "tb", "t1", "t2", "s1", "s2", "x", "xl"]' \
		'bench diagram select open inside g Some("g")' \
		'bench diagram select paste inside g [Some("g")] open=Some("g")' \
		'bench diagram select paste outside [Some("1")] open=None' \
		'bench diagram select fit move c g=Some("0,40,240,100") c=Some("0,40,80,60") d=Some("160,0,80,60")' \
		'bench diagram select fit delete d g=Some("0,50,130,90") c=Some("0,30,80,60") d=None' \
		'bench diagram select fit delete the rest g=None c=None d=None' \
		'bench diagram select fit move tb tb=Some("0,0,0,0") t1=Some("320,280,80,60")' \
		'bench diagram select fit resize G G=Some("40,160,660,90") g2=Some("360,0,300,90") d2=Some("180,0,120,90")'
}

# An arrow's waypoints added from the canvas's menu, taken away by a double click on their handle and
# by the menu's Remove Waypoint, and cleared from a shape the arrow is on, each one undo step; the
# arrow turned round by the menu's Reverse Arrow, saved and read back running from b to a; an
# elbow turned the other way by a double click on its handle, as one step, and the label a double
# click elsewhere on the arrow opens; a resize with Shift held keeping the box's proportions; a band held on the fitted sheet's corner
# scrolling nothing; and a move held at the canvas's bottom edge scrolling on past where the canvas
# ended and landing there (DESIGN.md, Diagram).
drill_diagram_handles() {
	launch 60 ACCENT_BENCH_DIAGRAM=handles:handles.drawio >"$dir/handles"
	has "$dir/handles" \
		'bench diagram handles menu line ["Add Waypoint", "Clear Waypoints"] picked=true' \
		'bench diagram handles added points=[(250.0, 130.0)] history=(true, false)' \
		'bench diagram handles double clicked points=[] history=(true, false)' \
		'bench diagram handles undone points=[(250.0, 130.0)] history=(true, true)' \
		'bench diagram handles menu waypoint ["Remove Waypoint", "Clear Waypoints"] picked=true' \
		'bench diagram handles removed points=[] history=(true, false)' \
		'bench diagram handles menu shape ["Clear Waypoints"] picked=true' \
		'bench diagram handles cleared points=[] history=(true, false)' \
		'bench diagram handles reversed offered=true picked=true saved=true ends=Some((Some("b"), Some("a"))) route=[(400.0, 130.0), (180.0, 130.0)] history=(true, false)' \
		'bench diagram handles flipped (Some("vertical"), None)' \
		'bench diagram handles flip undone (None, None)' \
		'bench diagram handles elbow label Some("w")' \
		'bench diagram handles shift resize s=Some("100,300,120,90")' \
		'bench diagram handles corner scrolled=false' \
		'bench diagram handles edge beyond_canvas=true under_pointer=true'
}

# The Shape tool through real input: its ring button and slot, the grid the slot opens on the shape
# picked, the arrow keys moving through it and on from one palette's grid to the next, Escape
# keeping the pick and Return taking another, a drag drawing it in its palette entry's style, a
# Basic shape clicked in the grid, and a click dropping it at its entry's size (DESIGN.md, Diagram).
drill_shape_tool() {
	launch 60 ACCENT_BENCH_DIAGRAM=shape:shape.drawio >"$dir/shape"
	has "$dir/shape" \
		'bench shape ring tool=Shape slot=Diamond checked=true' \
		'bench shape grid open=true general=20 selected=["Diamond"] focus=Some("Diamond")' \
		'bench shape right focus=Some("Parallelogram") selected=["Parallelogram"]' \
		'bench shape escape open=false slot=Diamond config=Diamond tool=Shape keyboard=true' \
		'bench shape return open=false slot=Triangle config=Triangle tool=Shape keyboard=true' \
		'bench shape drawn title=Triangle size=80x80 match=true style=triangle;whiteSpace=wrap;html=1;shapeInside=1; tool=Select' \
		'bench shape click open=false slot=Diagonal Rounded Rectangle config=Diagonal Rounded Rectangle tool=Shape keyboard=true' \
		'bench shape Home palette=Basic focus=Partial Rectangle' \
		'bench shape Up palette=General focus=And' \
		'bench shape Down palette=Basic focus=Partial Rectangle' \
		'bench shape dropped title=Diagonal Rounded Rectangle size=100x60 match=true style=verticalLabelPosition=bottom;verticalAlign=top;html=1;shape=mxgraph.basic.diag_round_rect;dx=6;whiteSpace=wrap; tool=Select'
	# How many Basic shapes show changes as more are ported.
	grep -q '^bench shape basic shown=[0-9]* diagonal=true$' "$dir/shape" || { cat "$dir/shape"; return 1; }
}

# The style editor: Edit Style's tab of a cell's style, what is typed reaching the cell after the
# pause, a name on its way to a key waiting for its `=` and a named style a key starts with for the
# caret to leave its line, the diagram's Undo showing in the tab, completion, the star's state, Save and the session
# leaving no trace of it, and the tab closing with its cell and with its diagram (DESIGN.md,
# Diagram).
drill_diagram_style() {
	launch 60 ACCENT_BENCH_DIAGRAM=style:style.drawio >"$dir/style"
	has "$dir/style" \
		'bench diagram style star Some(("non-starred-symbolic", "Set Default Style for rectangles"))' \
		'bench diagram style opened title="A (style.drawio)" front=true language=drawio-style text="rounded=1\nwhiteSpace=wrap\nhtml=1\nfillColor=#dae8fc\nstrokeColor=#6c8ebf"' \
		'bench diagram style complete "fil" rows=["fillColor", "fillOpacity"]' \
		'bench diagram style complete "shape=ell" rows=["ellipse", "doubleEllipse"]' \
		'bench diagram style untouched a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;") history=(false, false)' \
		'bench diagram style half typed a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;") history=(false, false)' \
		'bench diagram style keyed a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;dashed=1;") history=(true, false)' \
		'bench diagram style keyed undone a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;")' \
		'bench diagram style named paused a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;")' \
		'bench diagram style named keyed a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;labelPosition=left;") history=(true, false)' \
		'bench diagram style named returned a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;label;")' \
		'bench diagram style named left a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;label;")' \
		'bench diagram style typing a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;")' \
		'bench diagram style applied a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;shadow=1;") history=(true, false)' \
		'bench diagram style undone text="rounded=1\nwhiteSpace=wrap\nhtml=1\nfillColor=#dae8fc\nstrokeColor=#6c8ebf"' \
		'bench diagram style again editors=1 front=true' \
		'bench diagram style set Some(("starred-symbolic", "Clear Default Style for rectangles"))' \
		'bench diagram style cleared Some(("non-starred-symbolic", "Set Default Style for rectangles"))' \
		'bench diagram style undo_clear Some(("starred-symbolic", "Clear Default Style for rectangles"))' \
		'bench diagram style deleted editors=0' \
		'bench diagram style typed "shape=" rows=["label", "rectangle"]' \
		'bench diagram style saved a=Some("rounded=1;whiteSpace=wrap;html=1;fillColor=#dae8fc;strokeColor=#6c8ebf;shadow=1;") files=0 session=false' \
		'bench diagram style closed editors=0 written=true'
}

# The Properties pane on the sample by XTEST: a width typed for two shapes, Show Grid's switch
# following the palette and clicked, X typed shown on the canvas as it is typed and landing with
# Return as one step, the keyboard passing through a shape's X and Y and a free line end's
# writing nothing, and Reverse Arrow shown for an arrow alone, turning it round as one step
# (DESIGN.md, Diagram).
drill_diagram_props() {
	launch 120 ACCENT_BENCH_DIAGRAM=props:props.drawio >"$dir/props"
	has "$dir/props" \
		'bench diagram props many typed f=Some(Rect { x: 100.0, y: 380.0, w: 170.0, h: 80.0 }) m=Some(Rect { x: 100.0, y: 300.0, w: 170.0, h: 30.0 })' \
		'bench diagram props grid off=(Some(false), false)' \
		'bench diagram props grid palette=(Some(true), true)' \
		'bench diagram props grid clicked=(Some(false), false)' \
		'bench diagram props live typed held=Some("Resize { id: \"m\", rect: Rect { x: 333.0, y: 300.0, w: 80.0, h: 30.0 }, alone: false }") model=Some(Rect { x: 130.0, y: 300.0, w: 80.0, h: 30.0 })' \
		'bench diagram props live entered held=None model=Some(Rect { x: 333.0, y: 300.0, w: 80.0, h: 30.0 })' \
		'bench diagram props live typed_undone=true' \
		'bench diagram props passed through rows=[Some("100"), Some("299.53"), Some("80.25"), Some("30")] kept=true' \
		'bench diagram props passed through undone=true' \
		'bench diagram props ends passed through rows=[Some("600"), Some("100"), Some("700.13"), Some("150.38")] kept=true' \
		'bench diagram props ends passed through undone=true' \
		'bench diagram props reverse arrow=Some("Position") reversed=Some((Some("b"), Some("a"))) undone=Some((Some("a"), Some("b"))) text=None'
}
