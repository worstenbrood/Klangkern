#!/usr/bin/env bash
set -euo pipefail

if (( $# < 2 || $# > 4 )); then
    printf 'Usage: %s BUNDLE --scan | BUNDLE CLASS [--stream RATE|--editor]\n' "$0" >&2
    exit 2
fi

bundle=$(realpath -e -- "$1")
shift
script_dir=$(dirname "$(realpath -e -- "$0")")
[[ $(uname -m) == aarch64 && $(getconf PAGESIZE) == 4096 ]] || {
    printf 'The Windows VST3 worker requires ARM64 Linux with 4 KiB pages.\n' >&2
    exit 2
}
module_directory="$bundle/Contents/x86_64-win"
shopt -s nullglob
modules=("$module_directory/"*.vst3)
if [[ $1 == --editor-host && $# == 1 ]]; then
    [[ -d $bundle && $bundle != / && $bundle == "$(realpath -e -- "${KLANGKERN_WINDOWS_VST_DIRECTORY:?Missing Windows plug-in directory}")" ]]
elif [[ $bundle != *.vst3 || ${#modules[@]} != 1 || ! -f ${modules[0]} ||
      $(realpath -e -- "${modules[0]}") != "${modules[0]}" ]] ||
    ! LC_ALL=C file -b -- "${modules[0]}" | grep -Eq '^PE32\+ .*\(DLL\), x86-64'; then
    printf 'Expected one Windows x64 VST3 module in the bundle.\n' >&2
    exit 2
fi
if [[ $1 == --scan && $# == 1 ]]; then
    role=scan
elif [[ $# == 3 && $1 =~ ^[0-9A-Fa-f]{32}$ && $2 == --stream && $3 =~ ^[0-9]+$ ]]; then
    role=stream
elif [[ $# == 2 && $1 =~ ^[0-9A-Fa-f]{32}$ && $2 == --editor ]] || [[ $1 == --editor-host && $# == 1 ]]; then
    role=editor
else
    printf 'Invalid Windows VST3 worker mode.\n' >&2
    exit 2
fi

wine=${KLANGKERN_WINDOWS_VST_WINE:?Set the Windows x64 Wine runtime}
worker=${KLANGKERN_WINDOWS_VST_WORKER:?Set the Windows VST worker executable}
runner=(bash "$script_dir/run-windows-vst-probe.sh" "$wine" "$worker" "$bundle")
if [[ -n ${KLANGKERN_WINDOWS_VST_STATE:-} ]]; then
    exec "${runner[@]}" "$KLANGKERN_WINDOWS_VST_STATE" "$@"
fi

pool=${KLANGKERN_WINDOWS_VST_STATE_ROOT:?Set the isolated Wine prefix pool}
for slot in "$pool/$role/"*; do
    [[ -d $slot/prefix && ! -L $slot ]] || continue
    exec {lock}>"$slot/.worker.lock"
    if flock -n "$lock"; then
        # The wrapper owns the reservation. Wine subprocesses must not retain it.
        "${runner[@]}" "$slot" "$@" <&0 {lock}>&- &
        child=$!
        trap 'kill -TERM "$child" 2>/dev/null || true; wait "$child" 2>/dev/null || true; exit 143' TERM INT
        wait "$child"
        exit $?
    fi
    exec {lock}>&-
done
printf 'No prepared Wine prefix is available for %s.\n' "$role" >&2
exit 75
