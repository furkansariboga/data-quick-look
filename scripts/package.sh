#!/bin/bash
# Makes the signed app from the parts that CMake built:
#
#   scripts/package.sh <build directory> <output directory>
#
# Environment: SIGN_IDENTITY  see scripts/build.sh
set -euo pipefail
cd "$(dirname "$0")/.."
build=$1
output=$2
identity=${SIGN_IDENTITY:--}

# Put the bundle together, sign it from the inside out, and pack it.
app="$output/Data Quick Look.app"
rm -rf "$app"
mkdir -p "$output"
ditto --norsrc --noextattr "$build/DataQuickLook.app" "$app"
mkdir -p "$app/Contents/Frameworks" "$app/Contents/PlugIns" "$app/Contents/Resources/Licenses"
for extension in Preview Thumbnail; do
    ditto --norsrc --noextattr "$build/$extension.appex" "$app/Contents/PlugIns/$extension.appex"
done
ditto --norsrc --noextattr "$build/libDataCore.dylib" "$app/Contents/Frameworks/libDataCore.dylib"
cp LICENSE "$app/Contents/Resources/Licenses/LICENSE.txt"
cp third_party/NOTICES.md "$app/Contents/Resources/Licenses/"
# CMake adds its own directory to the search path for libraries.
for path in "$app"/Contents/MacOS/DataQuickLook "$app"/Contents/PlugIns/{Preview,Thumbnail}.appex/Contents/MacOS/*; do
    for arch in arm64 x86_64; do
        otool -arch $arch -l "$path" | sed -n '/LC_RPATH/,/^Load/ s/^ *path \(.*\) (offset [0-9]*)$/\1/p'
    done | sort -u | { grep -v '^@' || true; } | while read -r rpath; do install_name_tool -delete_rpath "$rpath" "$path"; done
done
find "$app" -type f -perm +111 -exec strip -x {} \;
# Only a real identity can use the hardened runtime: with it, an ad hoc signed
# app may not load its own library.
options=(--force --sign "$identity")
if [[ "$identity" == - ]]; then options+=(--timestamp=none); else options+=(--timestamp --options runtime); fi
codesign "${options[@]}" "$app/Contents/Frameworks/libDataCore.dylib"
for extension in Preview Thumbnail; do
    codesign "${options[@]}" --entitlements mac/shared/Extension.entitlements "$app/Contents/PlugIns/$extension.appex"
done
codesign "${options[@]}" "$app"
codesign --verify --deep --strict "$app"
scripts/check-privacy.sh "$app"
