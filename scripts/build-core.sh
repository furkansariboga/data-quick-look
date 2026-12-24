#!/bin/bash
# Builds the Rust core for one architecture:
#
#   build-core.sh <target> <target directory> <library to write>
#
# CMake calls this. No path of the build machine may end up in the library.
set -euo pipefail
cd "$(dirname "$0")/../core"
root=$(cd .. && pwd)
sysroot=$(rustc --print sysroot)
registry="${CARGO_HOME:-$HOME/.cargo}/registry/src/"
export CARGO_ENCODED_RUSTFLAGS
CARGO_ENCODED_RUSTFLAGS=$(printf '%s\x1f%s\x1f%s' \
    "--remap-path-prefix=$root/=" \
    "--remap-path-prefix=$registry=crates/" \
    "--remap-path-prefix=$sysroot/=rust/")
# SQLite and Zstandard are C.
export CFLAGS="-ffile-prefix-map=$registry=crates/ -ffile-prefix-map=$2/=build/"
"${CARGO:-cargo}" build --quiet --release --lib --locked --target "$1" --target-dir "$2"
mkdir -p "$(dirname "$3")"
cp "$2/$1/release/libdata_core.a" "$3"
