#!/bin/bash
# Installs the app for the current user and activates its Quick Look extensions.
#
#   scripts/install.sh [path to "Data Quick Look.app"]     default: the one in dist/
set -euo pipefail
source_app=${1:-"$(dirname "$0")/../dist/Data Quick Look.app"}
target="$HOME/Applications/Data Quick Look.app"
id=io.github.furkansariboga.DataQuickLook
lsregister=${LSREGISTER:-/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister}

[[ "$(plutil -extract CFBundleIdentifier raw "$source_app/Contents/Info.plist" 2>/dev/null)" == "$id" ]] ||
    { echo "This is not Data Quick Look: $source_app" >&2; exit 1; }
codesign --verify --deep --strict "$source_app"  # macOS ignores the extensions otherwise
pkill -x DataQuickLook || true
mkdir -p "$HOME/Applications"
if [[ ! "$source_app" -ef "$target" ]]; then
    rm -rf "$target.new"
    ditto --noextattr "$source_app" "$target.new"  # also drops the quarantine mark of a download
    rm -rf "$target"
    mv "$target.new" "$target"
fi
"$lsregister" -f "$target"
for extension in Preview Thumbnail; do
    pluginkit -a "$target/Contents/PlugIns/$extension.appex"
    pluginkit -e use -i "$id.$extension"
done
qlmanage -r >/dev/null 2>&1
qlmanage -r cache >/dev/null 2>&1
echo "Installed in $target"
echo "Select a data file in Finder and press Space."
