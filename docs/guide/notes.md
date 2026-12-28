# Notes

A note is a Markdown file ending in `.md`.
Write in the editor, and Accent saves your changes after a short pause.
Headings, lists, tables, task lists, footnotes and math work in notes.
For example, `- [ ] Pack a notebook` makes a task, while `$x^2$` adds inline math.
A `\newcommand` in any formula holds for the whole note, and the macros you want in every note go in a `preamble.sty` at the root of the vault.
Quantities and chemistry need no package, so `$\qty{9.81}{\metre\per\second\squared}$` prints a number with its unit and `$\ce{2H2 + O2 -> 2H2O}$` a reaction.
The shorthands of LaTeX's physics package work as well, so `$\dv{f}{x}$` is a derivative and `$\abs{x}$` an absolute value.
End a display formula or a row of an `align` with `\tag{1}` to put that label at the right edge of the page.
Press `Alt+X` to cycle a task through open `[ ]`, in progress `[/]` and done `[x]`.
An ordinary list item becomes a task on the first press.

## Links and tags

Use `[[Trip plan]]` to link to another note, or `[[Trip plan#Packing]]` to link to its heading.
Add a label with `[[Trip plan|our plan]]`, and write the bar as `\|` inside a table.
If the note does not exist yet, following the link offers to create it.
Accent suggests notes as you type `[[`, and you can browse the links to and from the current note in [Info](search.md#info-and-outline).

Add `#travel` in the text to tag a note.
You can also put tags and alternative names in front matter at the top:

```yaml
---
tags: [travel, ideas]
aliases: [Summer trip]
---
```

Search for an alias in **Go to File**, or pick a tag from the **Info** pane.
See [Search](search.md) for both.

Paste an image or drop one into a note to copy it into the vault and insert an embed.
You can also write `![[map.png]]` by hand.
Add a width in pixels to resize it, as in `![[map.png|300]]`, or a width and a height, as in `![[map.png|300x200]]`.
Set the destination under **Preferences → This Vault → Attachments Folder**.

## Org files

Accent opens an [Org mode](https://orgmode.org) file (`.org`) as a note, with styled markup and spell checking.
Its headings fill the **Outline** and fold, and its links work as a note's do: `[[file:Trip plan.md]]` or `[[./trip.org::*Packing]]` reaches a file, `[[*Packing]]` a heading in the same file, and `F12` or `Ctrl`+click follows one.
A note reaches an Org file as `[[trip]]`; a note of the same name wins.
Heading tags such as `:travel:` and `#+FILETAGS` are listed with the note tags, `#+TITLE` names the file in search, and moving or renaming a file updates the links in Org files too.
`Ctrl+M` opens its preview, and its file menu offers printing, PDF and HTML export as for Markdown.
The rendered page includes lists, tables, source blocks, quotes, footnotes, images and math.
Drawers, planning lines and most keyword lines stay out of the page, and source blocks are displayed without execution.
`[[id:…]]` links are not followed.
Use `Alt+X` to cycle checkboxes through `[ ]`, `[-]` and `[X]`, or to cycle a heading's TODO state.
`Tab` aligns a table and moves to the next cell.

## Templates

Put `.md` files directly in the vault's **Templates Folder**, which is `Templates/` by default.
When you create a note with **New File**, choose a template to fill it in.
**Insert Template…** puts any template at the caret of an open note.
You can use `{{title}}`, `{{date}}`, `{{time}}` and `{{cursor}}` in the template.
The first `{{cursor}}` sets the caret, and `Tab` moves through any later ones.

Give a template its own destination to use **New from Template…** (`Ctrl+Shift+D`):

```markdown
---
accent-target: Daily/{{date:%Y-%m-%d}}.md
---
# {{date}}

{{cursor}}
```

Running this command again on the same day opens the existing note without changing it.
For a different day, `{{date-1}}` means yesterday, and `{{date+1}}` means tomorrow.
The `accent-target` line is only an instruction to Accent, so it does not appear in the new note.

## Clip a web page

Run **Clip Link…** from the command palette to save a web page's address, title, author, date, description and article as a note.
It takes the link at the caret or on the clipboard, and you can also right-click a link in the preview.
The first clip writes the template `Clip.md` into your Templates Folder, where you can change what a clip looks like and where it goes.
A clip template has an `accent-target:` line and a `{{url}}`, and it can use `{{title}}`, `{{site}}`, `{{description}}`, `{{author}}` and `{{published}}` as well.
Put `{{content}}` on a line of its own, with an empty line before and after it, for the page's article.
Some pages do not mark their article, and their clip has only the rest.
If you clip an address again, Accent opens the note you already have and offers **Clip Again**.

## Preview and export

Press `Ctrl+M` to open the rendered preview in a tab beside the note, or switch between that preview and its editor.
Drag the preview into a split pane to read it alongside the editor.
The preview follows your edits and lets you follow links and tags.
Run **Toggle Book Layout** to read notes on a page set like a book's.
Markdown callouts such as `> [!note] A useful detail` render as titled blocks.
On the desktop, Mermaid fences show their source.
Use a [`search` fence](search.md#saved-searches) to show live vault results in the preview.
Right-click a note's tab or its row in the Files pane and choose **Print…**, **Export as PDF…** or **Export as HTML…** when you want to share it.
The PDF lays the rendered page out on paper, with its headings as bookmarks and its links kept, and printing sends that same PDF to the print dialog.
Choose the paper under [Preferences → Editor](preferences.md#editor-and-files) with **Paper Size**.
The HTML export includes local images, so it works as one file.
Accent suggests the rest of a line as faint **ghost text**, from what your vault has written before.
Press `Tab` to accept it, `Ctrl+Right` to take one word, or `Esc` to dismiss it.
Turn **Ghost Text** on or off under [Preferences → Editor](preferences.md#editor-and-files).
The suggestions come from [merl](https://github.com/stroblme/merl), which is built into Accent.
To try a merl build of your own, set `ghost = ["/path/to/merl-rt"]` under `[lsp]` in `~/.config/accent/config.toml`.
