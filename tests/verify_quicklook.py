#!/usr/bin/env python3
"""Shows a file in the system's Quick Look, and saves a picture of what the
installed extension shows.

usage: verify_quicklook.py <quicklook-host> <file> <directory for pictures>

Needs an installed build with DQL_DIAGNOSTICS. Reads the extension's log
messages, so it needs no permission for screen recording or accessibility.
"""
import base64
import re
import subprocess
import sys
import time
from pathlib import Path

host, path, output = sys.argv[1], Path(sys.argv[2]), Path(sys.argv[3])
start = time.strftime("%Y-%m-%d %H:%M:%S")
print(subprocess.run([host, "preview", str(path), "5"], capture_output=True, text=True, timeout=60).stdout, end="")
time.sleep(1)
lines = subprocess.run(["/usr/bin/log", "show", "--start", start, "--style", "compact", "--predicate",
                        'subsystem == "io.github.furkansariboga.DataQuickLook"'], capture_output=True, text=True).stdout.splitlines()
chunks = {}
for line in lines:
    if m := re.search(r"picture (\d+) (\S+)$", line):
        chunks[int(m[1])] = m[2]
    elif "preview]" in line:
        print(line[line.index("preview]") + 9:])
if not chunks or sorted(chunks) != list(range(len(chunks))):
    sys.exit("The extension gave no picture.")
output.mkdir(parents=True, exist_ok=True)
(output / f"{path.name}.jpg").write_bytes(base64.b64decode("".join(chunks[i] for i in sorted(chunks))))
