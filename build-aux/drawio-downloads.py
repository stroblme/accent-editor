#!/usr/bin/env python3
"""Lists the files of draw.io's that accent offers to download, which a diagram's library shapes and
sidebar pictures are drawn from: crates/drawio/src/downloads.txt, read by downloads.rs beside it.

Usage: build-aux/drawio-downloads.py <a checkout of draw.io> >crates/drawio/src/downloads.txt

The first line is the commit checked out, from which accent downloads. The second names the shapes
draw.io draws in code, which no stencil file holds, without their `mxgraph.`. Each other line is a
file under src/main/webapp: its SHA-256, its size, its size packed as GitHub sends it, and its path.
"""
import gzip
import hashlib
import pathlib
import re
import subprocess
import sys

checkout = pathlib.Path(sys.argv[1])
webapp = checkout / "src/main/webapp"
commit = ["git", "-C", checkout, "rev-parse", "HEAD"]
print(subprocess.run(commit, check=True, capture_output=True, text=True).stdout.strip())

code = set()
for script in [webapp / "js/grapheditor/Shapes.js", *webapp.glob("shapes/**/*.js")]:
    text = script.read_text()
    # A shape is registered by its name, or by a constant of its constructor's that holds it.
    constants = dict(re.findall(r"(\w+)\s*:\s*'(mxgraph\.[^']+)'", text))
    named = re.findall(r"registerShape\(\s*(?:'([^']+)'|[\w.]+\.cst\.(\w+))", text)
    code |= {name or constants.get(constant, "") for name, constant in named}
print(*sorted(name.removeprefix("mxgraph.") for name in code if name.startswith("mxgraph.")))

# accent draws the shapes of basic.xml with a file of its own.
files = {*webapp.glob("stencils/**/*.xml"), *webapp.glob("img/lib/**/*.*")}
# The picture in the sidebar's own templates, the app's and the plain editor's.
files |= {webapp / kind / "clipart/Gear_128x128.png" for kind in ("img", "stencils")}
files -= {webapp / "stencils/basic.xml"}
for file in sorted(files | {webapp / "stencils/LICENSE", webapp / "img/LICENSE"}):
    held = file.read_bytes()
    packed = len(gzip.compress(held, 6))
    print(hashlib.sha256(held).hexdigest(), len(held), packed, file.relative_to(webapp))
