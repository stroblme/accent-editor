#!/bin/sh
# A stand-in for `ssh` in the drills on a remote vault, first on their PATH: the host is this
# machine, where the command, ssh's last argument, is run as sshd runs one, and its master is up.
for arg; do [ "$arg" = -O ] && exit 0; done
exec "${SHELL:-/bin/sh}" -c "$arg"
