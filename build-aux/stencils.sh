#!/bin/sh
# Fetches all of draw.io's stencil packs, the XML files that draw a diagram's `shape=mxgraph.…`
# shapes, into the folder accent reads them from. accent offers each as a diagram needs it, so this
# is for having them all at once.
#
# accent does not ship them, since draw.io's LICENSE for them, which comes along, restricts their use
# in Atlassian's products. They are 43 MB, and about 6 MB to download.
# Only `src/main/webapp/stencils` of draw.io is fetched, at the commit accent's own list of its files
# is from, through a blobless sparse checkout, so the download is the packs and not the whole
# repository.
#
# Usage: build-aux/stencils.sh [dest]
# dest defaults to $XDG_DATA_HOME/accent/stencils, and the script does nothing when it holds them.
set -eu
repo=https://github.com/jgraph/drawio
list=$(dirname "$0")/../crates/drawio/src/downloads.txt
commit=$(head -n 1 "$list")
dest=${1:-${XDG_DATA_HOME:-$HOME/.local/share}/accent/stencils}

missing=$(sed -n 's/^[^ ]* [^ ]* [^ ]* stencils\///p' "$list" | while read -r file; do
	[ -f "$dest/$file" ] || echo "$file"
done)
if [ -z "$missing" ]; then
	echo "The stencil packs are already in $dest."
	exit 0
fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
git -C "$tmp" init -q
git -C "$tmp" sparse-checkout set --no-cone /src/main/webapp/stencils/
git -C "$tmp" fetch -q --depth 1 --filter=blob:none "$repo" "$commit"
fetched=$(git -C "$tmp" rev-parse FETCH_HEAD)
if [ "$fetched" != "$commit" ]; then
	echo "Fetched $fetched instead of draw.io's $commit." >&2
	exit 1
fi
# The checkout downloads the blobs the sparse pattern keeps, and only those.
git -C "$tmp" checkout -q FETCH_HEAD
mkdir -p "$dest"
cp -R "$tmp/src/main/webapp/stencils/." "$dest"
echo "The stencil packs are in $dest."
