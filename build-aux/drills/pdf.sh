# shellcheck shell=sh
# Drills on PDFs, read in and run by build-aux/drills.sh.

# After the Search row, a real Ctrl+Shift+F has to take a selection on the page and one in the find
# bar's box to Search, and leave Search's query alone from that box with nothing selected.
drill_pdf_search() {
	test -e "$pdfium" || { echo "SKIPPED the PDF search drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_SEARCH=pdf:zebrafish >"$dir/pdf-search"
	has "$dir/pdf-search" \
		'bench search label=pdf rows=["accent-bench-search.pdf | p. 3"]' \
		'bench search pdf opened page=3 matches=1 of 1' \
		'bench search pdf seeded "The third"' \
		'bench search find seeded "names"' \
		'bench search find kept "old query"'
}

# A drawing ring in the pane that is not the active one takes a real press, beside a PDF and beside
# a diagram, and picks the tool on its own tab alone against what that ring shows, and every pane's
# ring is out again after Reload Window (DESIGN.md, PDF).
drill_ring_panes() {
	test -e "$pdfium" || { echo "SKIPPED the ring panes drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_PDF=ring-panes >"$dir/ring-panes"
	has "$dir/ring-panes" \
		'bench ring panes pdfs greyed=0 of=18' \
		"bench ring panes pdfs window's Line pressed=true a=Line b=Line active=true keyboard=true" \
		'bench ring panes pdfs shown Line pressed=true a=Line b=Read active=true keyboard=true' \
		'bench ring panes pdfs other Circle pressed=true a=Line b=Circle active=true keyboard=true' \
		'bench ring panes diagram held greyed=0 of=16' \
		'bench ring panes diagram Delete Selection pressed=true a=Line deleted=true active=true keyboard=true' \
		'bench ring panes diagram greyed=0 of=8' \
		'bench ring panes diagram Add Rectangle pressed=true a=Line tool=Rect active=true keyboard=true' \
		'bench ring panes beside diagram greyed=0 of=18' \
		'bench ring panes beside diagram Highlighter pressed=true a=Highlighter tool=Rect active=true keyboard=true' \
		'bench ring panes split ring-a.pdf*=true ring-b.pdf=true ring.drawio=true' \
		'bench ring panes restored ring-a.pdf*=true ring-b.pdf=true ring.drawio=true'
}

# A finger's selection drag shows the loupe above the line under it, kept to that line however the
# finger wobbles, sharp once its band has landed and on the screen at the view's top and its left
# edge, a pen's too and a mouse's not, through the view's own path and through XTEST. The handles
# it leaves move either end out and back to where it was, under a finger and an XTEST mouse, and
# a mouse's selection, a key and the keyboard leaving put them away. An XTEST mouse's drag held at
# the view's bottom edge scrolls on, its selection running from the text pressed to the second
# page (DESIGN.md, PDF).
drill_pdf_loupe() {
	test -e "$pdfium" || { echo "SKIPPED the PDF loupe drill: no libpdfium"; return 0; }
	launch 150 ACCENT_BENCH_PDF=loupe >"$dir/loupe"
	for want in \
		'read shown=true ' \
		'touch step=5 shown=true .* above=true .* on_screen=true .* selected="The loupe' \
		'sharp shown=true .* source_scale=2 ' \
		'lifted none selected="The loupe.* handles=start=(' \
		'grip end took=true' \
		'grip end step=1 dx=60 shown=true .* source_scale=2 ' \
		'grip start took=true' \
		'grip start step=1 dx=60 shown=true ' \
		'xtest_grip grown=true' \
		'heading shown=true .* above=false .* on_screen=true ' \
		'edge shown=true .* on_screen=true ' \
		'pen shown=true .* handles=start=(' \
		'key gone=true' \
		'focus_out up=true gone=true' \
		'mouse none .* handles=none' \
		'xtest_mouse none selected="The loupe.* handles=none' \
		'xtest_mouse changed=true' \
		'xtest_edge reached=true kept=true' \
		'dense shown=true .* source_scale=2 '; do
		grep -q "^bench loupe $want" "$dir/loupe" || { cat "$dir/loupe"; return 1; }
	done
	lines=$(sed -n 's/^bench loupe touch .* source=([^,]*,\([^,]*\),.*/\1/p' "$dir/loupe" | sort -u | wc -l)
	test "$lines" -eq 1 || { cat "$dir/loupe"; return 1; }
	# Out, the end's handle grows the selection past where it ended and the start's takes it in
	# from where it began, the other end staying; back, each leaves it as it found it.
	kept=$(sed -n 's/^bench loupe lifted .* selected="\(.*\)" handles=.*/\1/p' "$dir/loupe")
	sel() { sed -n "s/^bench loupe grip $1 step=$2 .* selected=\"\(.*\)\" handles=.*/\1/p" "$dir/loupe"; }
	grown=$(sel end 1) shrunk=$(sel start 1)
	case $grown in "$kept"?*) ;; *) cat "$dir/loupe"; return 1 ;; esac
	case $kept in ?*"$shrunk") test -n "$shrunk" ;; *) false ;; esac || { cat "$dir/loupe"; return 1; }
	test "$(sel end 3)" = "$kept" && test "$(sel start 3)" = "$kept" || { cat "$dir/loupe"; return 1; }
}

# A PDF drawn on in one tab while it is open in a window of its own too: that window's tab reads the
# file again without a frame of its pages or its thumbnail strip other than sharp, only the stroke's
# tile and its page's stand-in come out different, and a page it held out of reach is drawn afresh
# once it is gone to after a zoom; a tab on an alias of the file reads it again too (DESIGN.md, PDF).
drill_pdf_reread() {
	test -e "$pdfium" || { echo "SKIPPED the PDF reread drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_PDF=reread >"$dir/reread"
	has "$dir/reread" \
		'bench pdf reread first read=true view_unsharp_frames=0 strip_unsharp_frames=0' \
		'bench pdf reread first changed tiles=["0:0,0"] stand_ins=[0]' \
		'bench pdf reread alias read=true' \
		'bench pdf reread last read=true view_unsharp_frames=0 strip_unsharp_frames=0' \
		'bench pdf reread last changed tiles=[] stand_ins=[3]' \
		'bench pdf reread gone_to changed tiles=["3:0,0"]'
}

# A note's link to a PDF's page, the PDF open in two windows of its own: with Follow Links into Other
# Windows on, a real Ctrl+click lands in the more recently active of them and so does the preview's
# link, off it opens in the note's window, and on again a window with the PDF open keeps the link
# (DESIGN.md, Preferences).
drill_link_window() {
	test -e "$pdfium" || { echo "SKIPPED the link window drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_PDF=windows >"$dir/link-window"
	has "$dir/link-window" \
		'bench pdf windows start pages=vault:-,older:0,newer:0 active=vault order=vault,newer,older' \
		'bench pdf windows on pages=vault:-,older:0,newer:2 active=newer order=newer,vault,older' \
		'bench pdf windows preview pages=vault:-,older:1,newer:2 active=older order=older,vault,newer' \
		'bench pdf windows off pages=vault:2,older:1,newer:2 active=vault order=vault,older,newer' \
		'bench pdf windows here pages=vault:3,older:1,newer:2 active=vault order=vault,older,newer'
}

# The fixture form's fields as the tab reads them, the pointer and the tooltip over each, its check
# box and radio buttons clicked and undone, a text field typed into at 100 % and 200 %, left by
# Escape and undone, a combo box's and a list box's options picked from their lists, Tab through
# every field and Space on one, and the form reset from the palette and by its button, each
# undone, against the file; then on a page turned by /Rotate and shown from a box whose corner is
# not 0 0, the editors of text fields turned a quarter, a half and three quarters opened where
# each is drawn, turned over it and filled, and a check box ticked where it is drawn (DESIGN.md,
# PDF Forms).
drill_pdf_form() {
	test -e "$pdfium" || { echo "SKIPPED the PDF form drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_PDF=form >"$dir/form"
	has "$dir/form" \
		'bench form fields page=0 count=13 name:text address:multiline person.email:text agree:check size:radio size:radio code:comb amount:text(read-only) country:combo fruit:list secret:password reset:button sign:signature' \
		'bench form cursor name=text address=text person.email=text agree=pointer size=pointer size=pointer code=text amount=default country=pointer fruit=pointer secret=default reset=pointer sign=default' \
		'bench form tips name="Your name" secret="Accent does not store passwords"' \
		'bench form ticked name="Ada" agree=true size=false size=true amount="12.50" country=[fr] fruit=[Apple,Cherry]' \
		'bench form picked name="Ada" agree=true size=true size=false amount="12.50" country=[fr] fruit=[Apple,Cherry]' \
		'bench form undone name="Ada" agree=true size=false size=true amount="12.50" country=[fr] fruit=[Apple,Cherry]' \
		'bench form editing open over=Some(true) size=12.0 focus=true' \
		'bench form typed closed name="Ada Lovelace" agree=true size=false size=true amount="12.50" country=[fr] fruit=[Apple,Cherry]' \
		'bench form zoomed open over=Some(true) size=12.0 focus=true' \
		'bench form escaped closed name="Ada Lovelace" agree=true size=false size=true amount="12.50" country=[fr] fruit=[Apple,Cherry]' \
		'bench form typed_undone name="Ada" agree=true size=false size=true amount="12.50" country=[fr] fruit=[Apple,Cherry]' \
		'bench form choosing open=true rows=3' \
		'bench form chose open=false name="Ada" agree=true size=false size=true amount="12.50" country=[it] fruit=[Apple,Cherry]' \
		'bench form ticked_list name="Ada" agree=true size=false size=true amount="12.50" country=[it] fruit=[Apple,Banana,Cherry]' \
		'bench form list_undone name="Ada" agree=true size=false size=true amount="12.50" country=[it] fruit=[Apple,Cherry]' \
		'bench form spaced name="Ada" agree=false size=false size=true amount="12.50" country=[it] fruit=[Apple,Cherry]' \
		'bench form tabbed name person.email address agree size size code country fruit reset address size -' \
		'bench form reset agree=false size=false size=false country=[] fruit=[]' \
		'bench form reset_undone name="Ada" agree=false size=false size=true amount="12.50" country=[it] fruit=[Apple,Cherry]' \
		'bench form pressed agree=false size=false size=false country=[] fruit=[]' \
		'bench form pressed_undone name="Ada" agree=false size=false size=true amount="12.50" country=[it] fruit=[Apple,Cherry]' \
		'bench form returned closed' \
		'bench form turned turned turn=90 rect=200,10,230,250 over=Some((true, true))' \
		'bench form turned up turn=270 rect=60,10,90,250 over=Some((true, true))' \
		'bench form turned flipped turn=180 rect=20,260,180,290 over=Some((true, true))' \
		'bench form turned typed turned="turned" tick=false up="up" flipped="flipped"' \
		'bench form turned ticked turned="turned" tick=true up="up" flipped="flipped"'
}

# Comb fields typed into at the least zoom, at 100 % and at 400 %, each letter in the middle of its
# cell to the pixel, however the field sets its text across (DESIGN.md, PDF Forms).
drill_pdf_comb() {
	test -e "$pdfium" || { echo "SKIPPED the PDF comb drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_PDF=comb >"$dir/comb"
	has "$dir/comb" \
		'bench comb zoom=least in_cells IIIII=true WWWWW=true Wi=true iW=true WiWiW=true' \
		'bench comb zoom=100 in_cells IIIII=true WWWWW=true Wi=true iW=true WiWiW=true' \
		'bench comb zoom=400 in_cells IIIII=true WWWWW=true Wi=true iW=true WiWiW=true' \
		'bench comb filled left="WiWiW" middle="Wi" right="iW"'
}

# One-line fields typed into at 100 % and at 400 %, the letters where the fill then sets them and
# the editor no taller than its box: in Helvetica, in a font that says how far its glyphs reach, in
# a box shorter than its line and at a size fitted to the box (DESIGN.md, PDF Forms).
drill_pdf_baseline() {
	test -e "$pdfium" || { echo "SKIPPED the PDF baseline drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_PDF=baseline >"$dir/baseline"
	has "$dir/baseline" \
		'bench baseline zoom=100 same,in_box plain=true,true own=true,true short=true,true fitted=true,true' \
		'bench baseline zoom=400 same,in_box plain=true,true own=true,true short=true,true fitted=true,true'
}

# A field on a form's second page filled in and found: by the find bar before the save, its box the
# mark, by the Search pane once it is saved, whose row opens that page, and by neither once it is
# undone (DESIGN.md, PDF Forms).
drill_pdf_found() {
	test -e "$pdfium" || { echo "SKIPPED the PDF found drill: no libpdfium"; return 0; }
	launch 90 ACCENT_BENCH_PDF=found >"$dir/found"
	has "$dir/found" \
		'bench found read=true' \
		'bench found bar 1 of 1 boxed=true' \
		'bench found indexed=true' \
		'bench search label=found rows=["form-found.pdf | p. 2"]' \
		'bench found opened page=2 1 of 1' \
		'bench found undone No results gone=true'
}

# On a page turned by /Rotate and shown from a box whose corner is not 0 0, its line selected by a
# drag, and a pen stroke and a typed text each in the file where the pointer put them and drawn
# there by pdfium (DESIGN.md, PDF).
drill_pdf_turned() {
	test -e "$pdfium" || { echo "SKIPPED the turned PDF drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_PDF=turned >"$dir/turned"
	has "$dir/turned" \
		'bench turned selected="Hello"' \
		'bench turned stroke under=true drawn=true' \
		'bench turned typed under=true drawn=true'
}

# A stroke undone and a page deleted, then Compact PDF from the tab's menu, after Export as PDF…:
# the file shrinks to the stroke and the pages left, the tab reads it again with Undo empty, and a
# second Compact PDF has nothing to drop (DESIGN.md, PDF).
drill_pdf_compact() {
	test -e "$pdfium" || { echo "SKIPPED the Compact PDF drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_PDF=compact >"$dir/compact"
	has "$dir/compact" \
		'bench compact edited pages=2 inks=1 undo=true' \
		'bench compact menu ["Print…", "Export as PDF…", "Compact PDF"]' \
		'bench compact compacted toast=true smaller=true pages=2 inks=1 undo_empty=true' \
		'bench compact again toast=Some("compact-drill.pdf has nothing to drop") same_size=true'
}

# A hidden document lets go of its glyphs, its last page and all pdfium parsed, and comes back with
# its selection, its matches, its place, its history and its pixels as they were (DESIGN.md, PDF).
drill_pdf_rest() {
	test -e "$pdfium" || { echo "SKIPPED the PDF rest drill: no libpdfium"; return 0; }
	launch 60 ACCENT_BENCH_PDF=rest >"$dir/rest"
	has "$dir/rest" \
		'bench rest selected=true links=3 text_and_links=true matches_place_history=true pixels=true glyph_pages=3' \
		'bench rest redone inks=1' \
		'bench rest unselected glyph_pages=0' \
		'bench rest again glyph_pages=3'
}

# On a PDF, through XTEST, a double click selects a word, a drag on from one grows by words, a
# triple click selects the line and a fourth press starts over, as GTK's text view does, and a
# double click takes what a note's does on `isn't`, `a,b` and `beta_gamma`; Ctrl+F takes a word
# double-clicked, leaves the query alone over two lines and over one typed in the bar, and takes a
# line over an open bar; Ctrl+Shift+F takes a line to Search; the readout says it is searching
# until the page has been, Match Whole Word ends a word where a buffer's `\b` does, a match is
# marked a line of the font high, one running onto the next line is one match marked on both lines,
# and with the bar put away F3 and Shift+F3 step on from the match
# it left shown, which a click on the page lets go of; the window draws a match and the current one
# in the colours a note's editor paints them in, light and dark, and dims the current one on a page
# left white under the dark theme. Then over a presented note a double click selects a word of the
# preview and of a table cell, and Ctrl+F takes the preview's selection rather than its hidden
# editor's and the cell's, which Ctrl+Shift+F takes too, a diagram label's being edited and a
# notebook output's. Last a double and a triple click on a link follow it and select nothing where
# it led (DESIGN.md, PDF and Find bar).
drill_pdf_words() {
	test -e "$pdfium" || { echo "SKIPPED the PDF words drill: no libpdfium"; return 0; }
	launch 120 ACCENT_BENCH_PDF=words >"$dir/words"
	has "$dir/words" \
		'bench words double selected="beta_gamma"' \
		'bench words double_drag selected="alpha beta_gamma delta"' \
		'bench words triple selected="second line here"' \
		'bench words fourth selected=""' \
		'bench words find seeded query="delta" readout="1 of 1"' \
		'bench words find lines selected_lines=2 query="delta"' \
		'bench words find open query="alpha beta_gamma delta, e.g. done"' \
		'bench words find typed query="beta"' \
		'bench words escape open=false on_page=true' \
		'bench words search seeded "second line here"' \
		'bench words searching first="Searching…" then="No results"' \
		'bench words whole x="1 of 1"' \
		'bench words two_lines "1 of 1" lines=Some(2)' \
		'bench words closed open=false next="3 of 8" previous="2 of 8" kept=8' \
		'bench words clicked painted=false' \
		'bench words preview double selected=Some("gamma")' \
		'bench words preview seeded query="gamma"' \
		'bench words cell double selected=Some("psi")' \
		'bench words cell seeded query="psi"' \
		'bench words cell search Some("omega")' \
		'bench words diagram seeded query="eta"' \
		'bench words notebook seeded query="lambda"' \
		'bench words link double page=2 selected="" triple page=2 selected="" after="delta"'
	# The page's own word rule is held. The note's double click beside it is GTK's and Pango's, whose
	# word breaks differ between releases (Fedora 44 selects nothing on `a,b`), so it is only printed.
	grep -qx 'bench words rule isn .* pdf="isn"' "$dir/words" &&
		grep -qx 'bench words rule a,b .* pdf="a"' "$dir/words" &&
		grep -qx 'bench words rule beta_ .* pdf="beta_gamma"' "$dir/words" &&
		grep -q '^bench words mark line_high=true ' "$dir/words" &&
		grep -q '^bench words colour light other=true current=true ' "$dir/words" &&
		grep -q '^bench words colour dark other=true current=true ' "$dir/words" &&
		grep -q '^bench words colour plain dimmed=true ' "$dir/words" || { cat "$dir/words"; return 1; }
}
