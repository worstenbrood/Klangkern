#!/usr/bin/env bash
set -euo pipefail

if (( $# < 3 || $# > 5 )); then
    printf 'Usage: %s PROBE BUNDLE CLASS [--verify-delay PARAMETER|--stream RATE]\n' "$0" >&2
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
if [[ ${2:-} == --stream && $# == 3 && $1 =~ ^[0-9A-Fa-f]{32}$ ]]; then
    runner=()
elif (( $# > 1 )) && [[ $# != 3 || $2 != --verify-delay ]]; then
    printf 'Unsupported sandbox mode.\n' >&2
    exit 2
fi
ulimit -f 256
exec "${runner[@]}" "$sandbox" --unshare-all --die-with-parent --new-session \
    --clearenv --setenv HOME /tmp --setenv LANG C.UTF-8 \
    --ro-bind /usr /usr --ro-bind /lib /lib --proc /proc --dev /dev --tmpfs /tmp \
    --ro-bind "$probe" /probe --ro-bind "$bundle" "/plugin/${bundle##*/}" \
    /probe "/plugin/${bundle##*/}" "$@"
