#!/bin/sh
# A stand-in for `ssh` in the drills on a remote vault, first on their PATH: the host is this
# machine, where the command, ssh's last argument, is run as sshd runs one, and its master is up.
# The host `down` cannot be reached, and a file `ssh-wait` in HOME has each command take that many
# seconds more, as a distant host's does.
for arg; do
	[ "$arg" = -O ] && master=1
	[ "$arg" = down ] && down=1
done
[ -n "${master-}" ] && exit "${down:-0}"
[ -e "$HOME/ssh-wait" ] && sleep "$(cat "$HOME/ssh-wait")"
[ -n "${down-}" ] && { echo 'ssh: connect to host down port 22: No route to host' >&2; exit 255; }
exec "${SHELL:-/bin/sh}" -c "$arg"
