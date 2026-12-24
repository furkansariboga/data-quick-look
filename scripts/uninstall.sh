#!/bin/bash
# Removes the app and its extensions.
set -euo pipefail
target="$HOME/Applications/Data Quick Look.app"
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister

pkill -x DataQuickLook || true
if [[ -d "$target" ]]; then
    for extension in Preview Thumbnail; do
        pluginkit -r "$target/Contents/PlugIns/$extension.appex" 2>/dev/null || true
    done
    "$lsregister" -u "$target" || true
    rm -rf "$target"
fi
qlmanage -r >/dev/null 2>&1
echo "Data Quick Look is removed."
