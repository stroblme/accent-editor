//! The user's own commands, `[[commands]]` in config.toml: a window action each, `win.command-<i>`
//! in the file's order, which Run Command lists by the command's name and its shortcut fires. It
//! runs the command line in a held shell of a terminal tab of its own, as New Terminal opens one
//! (DESIGN.md, Terminal).

use crate::open::Opened;
use crate::{App, palette, terminal};
use accent_core::config::Config;
use accent_core::scope::Scope;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::path::Path;
use std::rc::Rc;

/// What a command's action is called on the window, before its index.
const NAME: &str = "command-";

/// The window action that runs the command at `index`.
pub fn action(index: usize) -> String {
    format!("win.{NAME}{index}")
}

/// The index of the command a `win.command-<i>` action runs.
pub fn index(action: &str) -> Option<usize> {
    action
        .strip_prefix("win.")?
        .strip_prefix(NAME)?
        .parse()
        .ok()
}

/// The command's chord as the table lists chords: its shortcut, or none.
pub fn accels(config: &Config, index: usize) -> Vec<String> {
    let command = config.commands.get(index);
    command
        .and_then(|c| c.shortcut.clone())
        .into_iter()
        .collect()
}

/// Run Command's rows for the commands, after the table's, `used` being the window's recently
/// run commands.
pub fn items(config: &Config, used: &[String]) -> Vec<palette::Item> {
    (0..config.commands.len())
        .map(|i| palette::Item::Command {
            action: action(i),
            label: config.commands[i].name.clone(),
            accels: accels(config, i),
            recent: used.iter().position(|a| *a == action(i)),
            why: None,
            listed: true,
        })
        .collect()
}

impl App {
    /// Give the window an action for each command, and take away those of commands gone.
    pub(crate) fn sync_commands(self: &Rc<Self>) {
        let count = self.config.borrow().commands.len();
        for name in self.window.list_actions() {
            let at = name
                .strip_prefix(NAME)
                .and_then(|i| i.parse::<usize>().ok());
            if at.is_some_and(|at| at >= count) {
                self.window.remove_action(&name);
            }
        }
        for i in 0..count {
            let name = format!("{NAME}{i}");
            if self.window.lookup_action(&name).is_some() {
                continue;
            }
            let run = gio::SimpleAction::new(&name, None);
            run.connect_activate(glib::clone!(
                #[weak(rename_to = app)]
                self,
                move |_, _| app.run_command(i)
            ));
            self.window.add_action(&run);
        }
    }

    /// Run the command at `index` in a new terminal tab, as New Terminal opens a shell: at the
    /// vault root, on the host for a remote vault, at home without a vault. One marked
    /// `sandbox = true` runs sandboxed where agents are limited to folders of the vault, and
    /// plainly where they are not, a remote vault's host saying so for itself.
    fn run_command(self: &Rc<Self>, index: usize) {
        let Some(command) = self.config.borrow().commands.get(index).cloned() else {
            return;
        };
        let shell = match self.vault().and_then(|v| v.remote()) {
            Some(remote) => match self.remote_shell(remote.url().clone()) {
                Ok(shell) => shell,
                Err(why) => return self.cannot(&format!("run {} on the host", command.name), why),
            },
            None => terminal::Shell::Local(self.vault().map_or_else(glib::home_dir, |v| v.root())),
        };
        let sandbox = match command.sandbox {
            true => match self.limits_agents() {
                Ok(limited) => terminal::Sandbox::of(limited, &shell),
                Err(why) => {
                    // The parser draws the line it stopped at under the first.
                    let (what, why) = (format!("run {} sandboxed", command.name), why.to_string());
                    return self.cannot(&what, why.lines().next().unwrap_or_default());
                }
            },
            false => terminal::Sandbox::Off,
        };
        let run = terminal::Run::new(command.name, command.run, sandbox);
        self.open_term(terminal::new_key(), shell, Opened::Kept, None, Some(run));
    }

    /// Whether this machine's config limits agents to folders of the window's vault: as the file
    /// says, whose last hand edit may not be taken in yet, or as the running settings do, which
    /// may not be written yet. Never for a remote vault, whose path is one on its host. A file
    /// nobody can read is an error, whatever the window holds.
    fn limits_agents(&self) -> accent_core::Result<bool> {
        let root = self.vault().filter(|v| !v.is_remote()).map(|v| v.root());
        let file = Scope::limits(root.as_deref().unwrap_or(Path::new("/")))?;
        Ok(root.is_some_and(|root| file || self.config.borrow().vault(&root).agent_dirs.is_some()))
    }

    /// Raise the banner while an agent is refused this vault, one on this machine, for a
    /// `config.toml` accent moved aside that names `agent_dirs`, by the files as the MCP server
    /// reads them (`Scope::checked`). A remote vault's host reads its own.
    pub(crate) fn show_broken_limit(&self) {
        let root = self.vault().filter(|v| !v.is_remote()).map(|v| v.root());
        let refused = accent_core::config::broken_limits()
            && root.is_some_and(|root| Scope::checked(&root).is_err());
        self.broken_limit.set_revealed(refused);
    }

    /// The banner's Open: the file moved aside in a tab after `config.toml`'s, so its limit can be
    /// carried over by hand.
    pub(crate) fn open_broken_config(self: &Rc<Self>) {
        let config = accent_core::config::config_path();
        if config.is_file() {
            self.open_path(&config.to_string_lossy());
        }
        self.open_path(&accent_core::config::broken_path().to_string_lossy());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use accent_core::config::CustomCommand;

    #[test]
    fn a_command_is_its_action_and_its_shortcut_its_chord() {
        assert_eq!(index(&action(3)), Some(3));
        assert_eq!(index("win.command-x"), None);
        assert_eq!(index("win.terminal"), None);
        let config = Config {
            commands: vec![
                CustomCommand {
                    name: "Claude".into(),
                    run: "claude".into(),
                    shortcut: Some("<Control><Shift>k".into()),
                    sandbox: false,
                },
                CustomCommand {
                    name: "Build".into(),
                    run: "make".into(),
                    shortcut: None,
                    sandbox: false,
                },
            ],
            ..Config::default()
        };
        assert_eq!(accels(&config, 0), ["<Control><Shift>k"]);
        assert!(accels(&config, 1).is_empty() && accels(&config, 2).is_empty());
    }
}
