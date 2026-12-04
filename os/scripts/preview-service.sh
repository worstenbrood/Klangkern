#!/usr/bin/env bash
set -euo pipefail

if (( $# != 1 )); then
    printf 'Usage: %s EDITOR_LIST.tsv\n' "$0" >&2
    exit 2
fi

app=/opt/klangkern
display=:96
editors=()
while IFS=$'\t' read -r bundle class extra || [[ -n ${bundle:-} ]]; do
    [[ -z $bundle || $bundle == \#* ]] && continue
    if [[ $bundle != /* || ! -d $bundle || ! $class =~ ^[0-9A-Fa-f]{32}$ || -n $extra ]]; then
        printf 'Invalid VST3 preview entry for %s\n' "$bundle" >&2
        exit 2
    fi
    editors+=("$display" "$bundle" "$class")
done < "$1"

if (( ${#editors[@]} == 0 )); then
    printf 'Configure at least one VST3 editor in %s.\n' "$1" >&2
    exit 2
fi
exec "$app/scripts/start-vst3-editor-preview.sh" --shared-display \
    "${editors[0]}" "$app/bin/klangkern-vst3-probe" "${editors[1]}" "${editors[2]}" \
    "$app/bin/klangkern-api" "${editors[@]:3}"
