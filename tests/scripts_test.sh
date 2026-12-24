#!/bin/bash
# Checks the scripts that pack and install the app: scripts_test.sh <build directory>
# Uses its own home folder and stands in for the tools that would change this Mac.
set -euo pipefail
build=$1
scripts=$(cd "$(dirname "$0")/../scripts" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
fail() { echo "failed: $1" >&2; exit 1; }

mkdir "$work/bin" "$work/home"
for tool in pluginkit qlmanage pkill lsregister; do
    printf '#!/bin/bash\necho "%s $*" >>"%s/calls"\n' "$tool" "$work" >"$work/bin/$tool"
done
printf '#!/bin/bash\necho "${TEST_HOST:-mac}"\n' >"$work/bin/hostname"
chmod +x "$work"/bin/*
export PATH="$work/bin:$PATH" LSREGISTER="$work/bin/lsregister"

# No path of the build machine stays in the programs, not even one with a space.
mkdir "$work/build"
for part in DataQuickLook.app Preview.appex Thumbnail.appex libDataCore.dylib; do
    cp -Rc "$build/$part" "$work/build/$part"
done
install_name_tool -add_rpath "$work/some folder/lib" "$work/build/DataQuickLook.app/Contents/MacOS/DataQuickLook" 2>/dev/null
"$scripts/package.sh" "$work/build" "$work/dist" >"$work/log" 2>&1 || { cat "$work/log"; fail "package.sh"; }
app="$work/dist/Data Quick Look.app"
find "$app" -type f -perm +111 | while read -r program; do
    if otool -l "$program" | grep -A2 LC_RPATH | grep "path /"; then fail "rpath in $program"; fi
    [[ "$(lipo -archs "$program")" == "$(lipo -archs "$build/libDataCore.dylib")" ]] || fail "architectures of $program"
done

# The app has every license and notice that it needs.
licenses="$app/Contents/Resources/Licenses"
cmp -s "$scripts/../LICENSE" "$licenses/LICENSE.txt" || fail "our license"
while IFS= read -r text; do
    grep -qF -- "$text" "$licenses/NOTICES.md" || fail "no notice with: $text"
done <<'END'
The author disclaims copyright to this source code.
Copyright (c) Meta Platforms, Inc. and affiliates. All rights reserved.
Copyright (c) 2026 Ian Norden
Copyright (c) 2016 Dropbox, Inc.
Copyright 2016-2026 The Apache Software Foundation
TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION
The Rust standard library
UNICODE LICENSE V3
LLVM Exceptions to the Apache 2.0 License
### addr2line
### cfg-if
### gimli
### hashbrown
### libc
### memchr
### object
### rustc-demangle
END
for name in hdf5-core hdf5-reader parquet rusqlite libsqlite3-sys zstd zstd-safe zstd-sys snap brotli lz4_flex zlib-rs flate2 bytes; do
    version=$(awk -F'"' -v name="$name" '/^name/ { found = $2 == name } /^version/ && found { print $2 }' "$scripts/../core/Cargo.lock")
    grep -qxF "### $name $version" "$licenses/NOTICES.md" || fail "no notice for $name $version"
done
if grep -qi "GNU GENERAL PUBLIC LICENSE" "$licenses/NOTICES.md"; then fail "a license that doesn't fit"; fi
[[ "$(plutil -extract NSHumanReadableCopyright raw "$app/Contents/Info.plist")" == '© 2026 Furkan "Asil" Sarıboğa' ]] || fail "the line in the About window"
for program in "$app"/Contents/{MacOS,PlugIns/*/Contents/MacOS,Frameworks}/*; do
    [[ $(otool -arch x86_64 -l "$program" | grep -cE "(minos|version) 10\.15") -ge 1 ]] || fail "the oldest system of $program for Intel"
    [[ $(otool -arch arm64 -l "$program" | grep -cE "minos 11\.0") -ge 1 ]] || fail "the oldest system of $program for Apple silicon"
done

# Installing, also over itself.
installed="$work/home/Applications/Data Quick Look.app"
HOME="$work/home" "$scripts/install.sh" "$app" >/dev/null || fail "install.sh"
HOME="$work/home" "$scripts/install.sh" "$installed" >/dev/null || fail "install.sh with the installed app"
codesign --verify --deep --strict "$installed" || fail "the installed app"
[[ $(ls "$work/home/Applications" | wc -l) -eq 1 ]] || fail "something else was left behind"
codesign --remove-signature "$app"
if HOME="$work/home" "$scripts/install.sh" "$app" >/dev/null 2>&1; then fail "an app without a signature was installed"; fi
[[ -d "$installed" ]] || fail "the installed app is gone"

# A computer called "Mac" is not a reason to complain about "MacOSX".
echo "MacOSX workstation7 " >"$work/text"
TEST_HOST=Mac "$scripts/check-privacy.sh" "$work/text" >/dev/null || fail "check-privacy.sh with a short name"
if TEST_HOST=workstation7 "$scripts/check-privacy.sh" "$work/text" >/dev/null 2>&1; then fail "check-privacy.sh missed the name"; fi
echo "/Users/somebody" >"$work/text"
if "$scripts/check-privacy.sh" "$work/text" >/dev/null 2>&1; then fail "check-privacy.sh missed a path"; fi
echo "all checks passed"
