#!/usr/bin/env bash
set -euo pipefail

if (( $# < 2 || $# > 3 )) || [[ ${3:---fex} != --fex || ! $2 =~ ^([1-9]|[1-5][0-9]|6[0-4])$ ]]; then
    printf 'Usage: %s INITIALIZED_PREFIX STREAM_SLOTS_1_TO_64 [--fex]\n' "$0" >&2
    exit 2
fi
if [[ $(id -un) != klangkern || $(getconf PAGESIZE) != 4096 ]]; then
    printf 'Run as klangkern on a 4 KiB kernel.\n' >&2
    exit 2
fi

source /etc/klangkern/windows-vst3.env
if [[ ${3:-} == --fex ]]; then
    KLANGKERN_WINDOWS_VST_STATE_ROOT=${KLANGKERN_WINDOWS_VST_FEX_STATE_ROOT:?Set the secondary FEX prefix pool}
fi
template=$(realpath -e -- "$1")
test -f "$template/system.reg"
test -f "$template/user.reg"
test -d "$template/drive_c/windows"
if [[ -n $(find "$template" -type s -print -quit) ]]; then
    printf 'Stop Wine before copying a prefix containing sockets.\n' >&2
    exit 2
fi

umask 077
prepare() {
    local slot=$1
    if [[ -d $slot/prefix ]]; then
        printf 'Keeping existing Wine prefix %s\n' "$slot/prefix"
        return
    fi
    mkdir -p -- "$slot"
    local incoming
    incoming=$(mktemp -d "$slot/.prefix.XXXXXX")
    cp -a -- "$template/." "$incoming/"
    mv -T --no-clobber -- "$incoming" "$slot/prefix"
}
prepare "$KLANGKERN_WINDOWS_VST_STATE_ROOT/scan/1"
prepare "$KLANGKERN_WINDOWS_VST_STATE_ROOT/editor/1"
for (( slot = 1; slot <= $2; slot++ )); do
    prepare "$KLANGKERN_WINDOWS_VST_STATE_ROOT/stream/$slot"
done
