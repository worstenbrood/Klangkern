#!/usr/bin/env bash
set -euo pipefail

if (( $# < 4 )); then
    printf 'Usage: %s EXTRACTED_WINE_USR PROBE_EXE MODULE STATE_DIR [WORKER_ARGS...]\n' "$0" >&2
    exit 2
fi

runtime=$(realpath -e -- "$1")
probe=$(realpath -e -- "$2")
module=$(realpath -e -- "$3")
state=$(realpath -e -- "$4")
shift 4
sandbox=${KLANGKERN_BWRAP:-bwrap}
time_limit=90s
headless_scan=false
wine_overrides='mscoree,mshtml='
if [[ ${1:-} == --scan && ${KLANGKERN_WINDOWS_VST_HEADLESS_SCAN:-0} == 1 ]]; then
    headless_scan=true
    wine_overrides+=';winemenubuilder.exe='
fi

if [[ ! -x $runtime/bin/wine || ! -x $runtime/bin/wineserver || ! -f $probe ||
      ! -e $module || ! -d $state || $state == / || $state == "$HOME" ]]; then
    printf 'Expected an extracted Wine runtime, probe, plugin and dedicated state directory.\n' >&2
    exit 2
fi

box_options=()
loader=(/wine/bin/wine)
backend=${KLANGKERN_WINDOWS_VST_BACKEND:-box64}
case $backend in
    box64|fex-arm64ec) ;;
    *) printf 'Unknown Windows VST3 backend: %s\n' "$backend" >&2; exit 2 ;;
esac
if [[ $backend == box64 && -n ${KLANGKERN_BOX64:-} ]]; then
    box64=$(realpath -e -- "$KLANGKERN_BOX64")
    box_options=(
        --ro-bind "$box64" /box64
        --setenv BOX64_DYNACACHE 0
        --setenv BOX64_LD_LIBRARY_PATH /wine/lib64:/wine/lib:/guest-libraries
    )
    if $headless_scan ||
       [[ ${2:-} == --stream && ${KLANGKERN_WINDOWS_VST_LEGACY_STREAM:-0} != 1 ]] ||
       [[ ${1:-} == --editor-host && ${KLANGKERN_WINDOWS_VST_EDITOR_BACKGROUND_DYNAREC:-0} != 1 ]]; then
        profile=$(dirname "$(realpath -e -- "$0")")/box64-background.rc
        box_options+=(--ro-bind "$profile" /box64-background.rc --setenv BOX64_RCFILE /box64-background.rc)
    else
        box_options+=(--setenv BOX64_NORCFILES 1)
    fi
    if [[ ${2:-} == --editor || ${1:-} == --editor-host ]]; then
        case ${KLANGKERN_WINDOWS_VST_EDITOR_DYNAREC:-1} in
            0|1) box_options+=(--setenv BOX64_DYNAREC "${KLANGKERN_WINDOWS_VST_EDITOR_DYNAREC:-1}") ;;
            *) printf 'Expected KLANGKERN_WINDOWS_VST_EDITOR_DYNAREC to be 0 or 1.\n' >&2; exit 2 ;;
        esac
    fi
    if [[ -n ${KLANGKERN_BOX64_LIBS:-} ]]; then
        box_options+=(--ro-bind "$(realpath -e -- "$KLANGKERN_BOX64_LIBS")" /guest-libraries)
    fi
    loader=(/box64 /wine/bin/wine)
fi

display_options=()
display_runner=(/usr/bin/xvfb-run -a)
if $headless_scan; then
    display_runner=()
fi
deadline=(timeout --kill-after=5s "$time_limit")
module_options=(--ro-bind "$module" "/input/${module##*/}")
worker_args=("Z:\input\\${module##*/}" "$@")
if [[ ${1:-} == --editor-host ]]; then
    module_options=(--ro-bind "$module" /plugins)
    worker_args=("$@")
fi
if [[ ${2:-} == --editor || ${1:-} == --editor-host ]]; then
    if [[ ! ${KLANGKERN_EDITOR_DISPLAY:-} =~ ^:([0-9]+)$ || ! -f ${XAUTHORITY:-} ]]; then
        printf 'The Windows editor requires an isolated Xvfb display.\n' >&2
        exit 2
    fi
    socket="/tmp/.X11-unix/X${BASH_REMATCH[1]}"
    [[ -S $socket ]]
    display_options=(--ro-bind "$socket" "$socket" --ro-bind "$XAUTHORITY" /xauthority
        --setenv XAUTHORITY /xauthority --setenv DISPLAY "$KLANGKERN_EDITOR_DISPLAY")
    display_runner=()
    deadline=()
elif [[ ${2:-} == --stream ]]; then
    deadline=()
    if [[ ${KLANGKERN_WINDOWS_VST_LEGACY_STREAM:-0} != 1 ]]; then
        display_runner=()
    fi
fi

# Give Wine its own display, prefix, and process namespace.
exec "${deadline[@]}" "$sandbox" \
    --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --ro-bind /lib /lib --ro-bind /bin /bin \
    --ro-bind-try /lib64 /lib64 --ro-bind /etc/ld.so.cache /etc/ld.so.cache \
    --ro-bind-try /etc/fonts /etc/fonts --ro-bind-try /etc/alternatives /etc/alternatives \
    --proc /proc --dev /dev --tmpfs /tmp \
    --ro-bind "$runtime" /wine --ro-bind "$probe" /input/probe.exe \
    "${module_options[@]}" --bind "$state" /state \
    --setenv HOME /state --setenv WINEPREFIX /state/prefix --setenv LANG C.UTF-8 \
    --setenv PATH /wine/bin:/usr/bin:/bin --setenv WINESERVER /wine/bin/wineserver \
    --setenv WINELOADER /wine/bin/wine --setenv WINEDLLOVERRIDES "$wine_overrides" \
    --setenv WINEDEBUG -all --chdir /state "${box_options[@]}" "${display_options[@]}" \
    "${display_runner[@]}" "${loader[@]}" 'Z:\input\probe.exe' "${worker_args[@]}"
