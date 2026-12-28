# Debugging

Accent debugs Python and Rust, on the computer holding your [vault](vaults.md).

## Python

Install Python and `debugpy`.
Accent uses the nearest `.venv` or `venv` for your program, or `python3` if neither exists.
Use **Python Environment** in the Code pane to choose another detected interpreter for the vault.
The choice is shared with notebooks and Python language analysis, and a running debug session changes interpreter only when restarted.
If your interpreter lives elsewhere, set it in `~/.config/accent/config.toml`:

```toml
[debug]
python = ["env/bin/python"]
```

The path in this example is relative to the vault root.

## Rust

Install [Rust](https://rustup.rs) and LLDB 18 or newer, which is the package `lldb` on most systems.
LLDB 19 is the first to show text, collections and enums the way Rust does.
Accent looks for `lldb-dap`, and if yours goes by another name, set it in `~/.config/accent/config.toml`:

```toml
[debug.adapters]
rust = ["/opt/llvm/bin/lldb-dap"]
```

Accent debugs the program, example or test file you have open, and for any other file of a package the program that `cargo run` would start.
If a package has several programs and no default, open the file of the one you want and start there.
To debug a single test, put the cursor in it before you start.
Cargo builds the program first, and the **Debug Console** shows what it says.
Run `rustup component add rust-src` to step through the standard library as well.

The program stops when it panics, which **Rust Panics** above the breakpoints in the Code pane switches off.
A single line of Rust can be several places to LLDB, so a log message on a `println!` may print more than once, and a breakpoint on a `for` line stops when the loop begins and again on each pass.

## Start and stop

Open a Python or Rust file and press `Ctrl+F5` to start debugging it.
Accent saves your open changes first, then opens the program in a terminal tab.
**Preferences → Terminal → Debug Terminal** chooses whether it opens behind the source or in a split pane.
Click the editor gutter to add or remove a breakpoint, or press `Ctrl+F9` on its line.
Breakpoints return when you reopen the vault.

The Code pane shows the call stack, variables, watches, and breakpoints when the program pauses.
Pick a stack frame to inspect it, or add an expression in Watch to see its value at each stop.
Hover over a variable in the editor to see its value.
Use **Edit Breakpoint** on a breakpoint's row to stop only where a condition holds or after a number of hits, or to log a message without stopping.

Use `F5` to continue, `F6` to pause, and `F10`, `F11`, or `Shift+F11` to step over, into, or out.
Press `Shift+F5` to stop or `Ctrl+Shift+F5` to restart.
The same controls are in the Code pane and the [command palette](keyboard.md).

While a session runs, open **Debug Console** from the Code pane to see the debugger's messages and evaluate expressions.
Expressions run in the selected stack frame while the program is paused.
In a Rust program they read like C, so `value * 2` and `point.x` work and a method such as `name.len()` does not.
Your program's own input and output stay in its terminal tab.

To debug a notebook's cells, see [Notebooks](notebooks.md#debug-a-cell).
On a [remote vault](remote.md), install `debugpy` or LLDB on the host, where the program runs.
The Flatpak cannot debug a file in a local vault yet, though remote debugging and notebook cells work.

## Pass arguments to a program

Press the arrow beside **Debug** in the Code pane, or choose **Program Arguments** from the command palette, and type what you would put after the program's name in a terminal.
**Debug** and **Play** both pass the line from then on, and their tooltips show it.
Accent keeps it for each program until you change it, and all files of one Rust program share it.

Put quotes around an argument with spaces in it, as in `--title "My notes"`.
Nothing is expanded, so the program gets `~`, `$HOME` and `*.csv` just as you typed them.
A word that starts with `#` begins a comment, so put quotes around that one too, as in `"#1"`.
A test you run by putting the cursor in it gets no arguments.

The line is kept as plain text on your computer and never in the vault, so don't put a password in it.

## Run without debugging

Press **Play** beside **Debug** in the Code pane, or choose **Run Without Debugging** from the command palette, to run the file in front without the debugger.
It uses the same terminal tab as a debug session, with the same Python interpreter or through cargo, so the program or test runs past its breakpoints, on the host for a remote vault.
Like debugging, it does not run a local vault's file in the Flatpak yet.
