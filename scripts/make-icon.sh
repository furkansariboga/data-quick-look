#!/bin/bash
# Makes the icon: the SVG files, AppIcon.iconset and AppIcon.icns in
# packaging/icon, and the picture for the README.
# Only needed after a change to the icon; the results are in the repository.
set -euo pipefail
cd "$(dirname "$0")/.."
icon=packaging/icon
python3 $icon/make-icon.py
rm -rf $icon/AppIcon.iconset
mkdir $icon/AppIcon.iconset
small=()
large=()
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        file="$icon/AppIcon.iconset/icon_${size}x$size$([[ $scale == 1 ]] || echo @2x).png"
        pixels=$((size * scale))
        if [[ $pixels -le 32 ]]; then small+=($pixels "$file"); else large+=($pixels "$file"); fi
    done
done
swift $icon/render.swift $icon/AppIcon-small.svg "${small[@]}"
swift $icon/render.swift $icon/AppIcon.svg "${large[@]}"
iconutil --convert icns --output $icon/AppIcon.icns $icon/AppIcon.iconset
cp "$icon/AppIcon.iconset/icon_128x128@2x.png" docs/icon.png
