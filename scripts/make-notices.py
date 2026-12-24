#!/usr/bin/env python3
"""Writes third_party/NOTICES.md from the license files of what is linked in:
the crates in core/Cargo.lock with the C libraries inside them, and the Rust
standard library with its parts.

Needs Rust with its documentation (component rust-docs) and downloaded crates.
"""
import html
import json
import re
import subprocess
import tarfile
from pathlib import Path

root = Path(__file__).resolve().parent.parent
# What the standard library uses on macOS, mostly to describe a panic. Its own
# list of notices leaves some out; their crates are read from cargo's cache.
# To find the versions: strings on the libraries in the Rust toolchain.
STANDARD_PARTS = {"addr2line": "0.27.1", "cfg-if": "1.0.4", "gimli": "0.34.0", "hashbrown": "0.17.1", "libc": "0.2.189",
                  "memchr": "2.8.3", "object": "0.39.1", "rustc-demangle": "0.1.28"}


# Crates without a license file. The texts in third_party/texts come from their
# repositories, at the commit that the crate was made from.
FROM_REPOSITORY = {
    "hdf5-core 0.13.1": ("hdf5-0.13.1.txt", "2ba2501be5115868cfefddb82907903104f4ba61", "LICENSE-MIT"),
    "hdf5-reader 0.13.1": ("hdf5-0.13.1.txt", "2ba2501be5115868cfefddb82907903104f4ba61", "LICENSE-MIT"),
    "alloc-stdlib 0.3.0": ("alloc-stdlib-0.3.0.txt", "0a81fd6928ea3b33c8cd484aa4575d50ffb98012", "LICENSE"),
}


def run(*command):
    return subprocess.run(command, check=True, capture_output=True, text=True, cwd=root / "core").stdout


def block(text):
    return "```text\n" + "\n".join(line.rstrip() for line in text.strip().splitlines()) + "\n```\n"


out = ["# Third-party software\n",
       "Data Quick Look itself is under the MIT License; see `LICENSE`. The app also",
       "contains the software below. `scripts/make-notices.py` writes this file.\n",
       "Names of file formats and projects are only used to say which files the app can",
       "read and what it contains. They belong to their owners, who have no part in this",
       "project.\n",
       "## Rust crates\n"]
used = set()  # what is linked on macOS, without build tools
for target in ("aarch64", "x86_64"):
    used |= {" ".join(line.split()[:2]).replace(" v", " ") for line in run(
        "cargo", "tree", "--locked", "--edges", "normal", "--target", f"{target}-apple-darwin", "--prefix", "none").splitlines()}
folders = {}
for package in json.loads(run("cargo", "metadata", "--format-version", "1", "--locked"))["packages"]:
    name = f"{package['name']} {package['version']}"
    if package["source"] is None or name not in used:
        continue
    folder = folders[package["name"]] = Path(package["manifest_path"]).parent
    out += [f"### {name}\n", f"License: {package['license']}. Source: <{package['repository']}>\n"]
    files = sorted(f for f in folder.iterdir() if f.name.upper().startswith(("LICENSE", "COPYING", "NOTICE")))
    if name in FROM_REPOSITORY:
        assert not files, name
        text, commit, original = FROM_REPOSITORY[name]
        out += [f"`{original}` of its repository at the commit {commit}:\n", block((root / "third_party/texts" / text).read_text())]
        continue
    chosen = [f for f in files if "APACHE" not in f.name.upper()]  # the texts of the other choices are complete
    assert chosen, name
    for f in chosen:
        out += [f"`{f.name}`:\n", block(f.read_text())]

zstandard = folders["zstd-sys"] / "zstd"
sqlite = (folders["libsqlite3-sys"] / "sqlite3/sqlite3.c").read_text(errors="replace")
version = re.search(r'#define SQLITE_VERSION +"(.+)"', sqlite)[1]
out += ["## C libraries\n",
        f"### SQLite {version}, inside of libsqlite3-sys\n",
        "Public domain. Source: <https://sqlite.org>. Its source code says:\n",
        block("The author disclaims copyright to this source code.  In place of\na legal notice, here is a blessing:\n\n"
              "   May you do good and not evil.\n   May you find forgiveness for yourself and forgive others.\n"
              "   May you share freely, never taking more than you give."),
        f"### Zstandard {re.search('zstd.([0-9.]+)', zstandard.parent.name)[1]}, inside of zstd-sys\n",
        "It is offered under two licenses. This app uses it under the BSD license. Source:",
        "<https://github.com/facebook/zstd>\n", "`LICENSE`:\n", block((zstandard / "LICENSE").read_text())]
assert "The author disclaims copyright to this source code.  In place of" in sqlite

documents = Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust"
version = run("rustc", "--version").split()[1]
page = (documents / "COPYRIGHT-library.html").read_text()
page = html.unescape(re.sub(r"<[^>]+>", "", re.sub(r"<(h\d|p|li|br|pre)[^>]*>", "\n", page)))
out += [f"## The Rust standard library {version}\n",
        "Copyright: The Rust Project Developers (see <https://thanks.rust-lang.org>). License:",
        "Apache-2.0 OR MIT. The Unicode tables in it are Copyright 1991-2024 Unicode, Inc., under",
        "the license Unicode-3.0. `compiler_builtins` in it has parts of LLVM, Copyright 2003-2019",
        "University of Illinois at Urbana-Champaign, under Apache-2.0 WITH LLVM-exception.",
        "Source: <https://github.com/rust-lang/rust>\n"]
for name in ("MIT", "Unicode-3.0", "Apache-2.0", "LLVM-exception"):
    out += [f"`{name}`:\n", block((documents / f"licenses/{name}.txt").read_text())]
parts = re.split(r"📦\s*", page)[1:]
for name, number in STANDARD_PARTS.items():
    found = [p for p in parts if p.startswith(f"{name}-{number}\n")]
    texts = []
    if found:
        license_line = re.search(r"License:\s*(.+)", found[0])[1].strip()
        notices = "\n" + found[0].split("Notices:", 1)[1]
        pieces = re.split(r"\n\s*((?:LICENSE|COPYING|COPYRIGHT|NOTICE|UNLICENSE)[\w.\-/]*)\s*\n", notices, flags=re.I)
        texts = list(zip(pieces[1::2], pieces[2::2]))
    else:
        crate = next((Path.home() / ".cargo/registry/cache").glob(f"*/{name}-{number}.crate"))
        with tarfile.open(crate) as archive:
            def read(member):
                return archive.extractfile(member).read().decode()
            license_line = re.search(r'^license = "(.+)"', read(f"{name}-{number}/Cargo.toml"), re.M)[1]
            texts = [(m.name.split("/")[1], read(m)) for m in archive.getmembers()
                     if m.name.count("/") == 1 and m.name.split("/")[1].upper().startswith(("LICENSE", "COPYING", "NOTICE"))]
    out += [f"### {name} {number}, a part of the standard library\n", f"License: {license_line}\n"]
    # The Apache license is above, so its copies are left out.
    chosen = [(file, text) for file, text in texts if "APACHE" not in file.upper() and text.strip()]
    assert chosen, name
    for file, text in chosen:
        out += [f"`{file}`:\n", block(text)]
out.append("adler2 and miniz_oxide, which are above, are parts of the standard library too.\n")
(root / "third_party/NOTICES.md").write_text("\n".join(out))
