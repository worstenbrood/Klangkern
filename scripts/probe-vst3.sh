#!/usr/bin/env bash
set -euo pipefail

if (( $# < 3 || $# > 5 )); then
    printf 'Usage: %s PROBE BUNDLE CLASS [--verify-delay PARAMETER|--stream RATE|--editor]\n' "$0" >&2
    exit 2
fi

probe=$(realpath -e -- "$1")
bundle=$(realpath -e -- "$2")
shift 2
sandbox=${KLANGKERN_BWRAP:-bwrap}
arm64_bundle_dir=Contents/aarch64-linux
scan_timeout=15s

if [[ $(uname -m) != aarch64 || ! -x $probe || $bundle != *.vst3 || ! -d $bundle/$arm64_bundle_dir ]]; then
    printf 'Expected a native Linux ARM64 VST3 bundle and an executable probe.\n' >&2
    exit 2
fi

shopt -s nullglob
modules=("$bundle/$arm64_bundle_dir/"*.so)
if (( ${#modules[@]} != 1 )) || [[ $(realpath -e -- "${modules[0]}") != "${modules[0]}" ]]; then
    printf 'Expected one regular ARM64 shared object in the VST3 bundle.\n' >&2
    exit 2
fi
header=$(LC_ALL=C readelf -h -- "${modules[0]}")
if [[ $header != *'ELF64'* || $header != *'AArch64'* || $header != *'DYN ('* ]]; then
    printf 'The VST3 module must be a native ARM64 ELF shared object.\n' >&2
    exit 2
fi

# Plugins run in a separate process with no network, user home or audio devices.
ulimit -c 0
runner=(timeout --kill-after=2s "$scan_timeout")
editor_args=()
file_limit_kib=256
if [[ ${2:-} == --stream && $# == 3 && $1 =~ ^[0-9A-Fa-f]{32}$ ]]; then
    runner=()
elif [[ ${2:-} == --editor && $# == 2 && $1 =~ ^[0-9A-Fa-f]{32}$ ]]; then
    if [[ ! ${KLANGKERN_EDITOR_DISPLAY:-} =~ ^:([0-9]+)$ || ! -f ${XAUTHORITY:-} ]]; then
        printf 'The editor needs a dedicated local Xvfb display and Xauthority file.\n' >&2
        exit 2
    fi
    display_socket="/tmp/.X11-unix/X${BASH_REMATCH[1]}"
    [[ -S $display_socket ]] || exit 2
    runner=()
    editor_args=(--dir /tmp/.X11-unix --ro-bind "$display_socket" "$display_socket"
        --ro-bind "$(realpath -e -- "$XAUTHORITY")" /editor-xauthority
        --setenv XAUTHORITY /editor-xauthority --setenv DISPLAY "$KLANGKERN_EDITOR_DISPLAY")
    # GUI libraries can allocate file-backed pixel buffers. Keep the smaller
    # limit for the scan and DSP workers.
    file_limit_kib=16384
elif (( $# > 1 )) && [[ $# != 3 || $2 != --verify-delay ]]; then
    printf 'Unsupported sandbox mode.\n' >&2
    exit 2
fi
ulimit -f "$file_limit_kib"
exec "${runner[@]}" "$sandbox" --unshare-all --die-with-parent --new-session \
    --clearenv --setenv HOME /tmp --setenv LANG C.UTF-8 \
    --ro-bind /usr /usr --ro-bind /lib /lib --proc /proc --dev /dev --tmpfs /tmp \
    "${editor_args[@]}" \
    --ro-bind "$probe" /probe --ro-bind "$bundle" "/plugin/${bundle##*/}" \
    /probe "/plugin/${bundle##*/}" "$@"
