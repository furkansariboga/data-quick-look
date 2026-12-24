#!/bin/bash
# Fails if a file below the given paths contains a path or name of the machine
# that built it.
set -euo pipefail
found=0
texts=("/Users/" "/home/" "$(id -un)@")
# A short name such as "Mac" is also a part of ordinary words.
host=$(hostname -s)
[[ ${#host} -lt 6 ]] || texts+=("$host")
while IFS= read -r -d '' file; do
    for text in "${texts[@]}"; do
        if LC_ALL=C grep -aqF -- "$text" "$file"; then
            echo "$file contains \"$text\":" >&2
            strings -a - "$file" | grep -F -- "$text" | head -5 >&2
            found=1
        fi
    done
done < <(find "$@" -type f -print0)
[[ $found == 0 ]] && echo "No build machine details found."
exit $found
