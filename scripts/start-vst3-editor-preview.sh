#!/usr/bin/env bash
set -euo pipefail

required_args=5
editor_args=3
max_editors=8
screen_geometry=1920x1200x24
startup_retries=100
startup_poll_seconds=.05
editor_start_timeout_seconds=10
windows_editor_start_timeout_seconds=30
editor_warmup_seconds=2
windows_editor_title='Klangkern Windows VST3 editor'

if (( $# < required_args || ($# - required_args) % editor_args != 0 || ($# - required_args) / editor_args >= max_editors )); then
    printf 'Usage: %s :DISPLAY PROBE BUNDLE CLASS_ID API_BINARY [:DISPLAY BUNDLE CLASS_ID ...]\n' "$0" >&2
    exit 2
fi
script_dir=$(dirname "$(realpath -e -- "$0")")
probe=$(realpath -e -- "$2")
api=$(realpath -e -- "$5")
first_display=$1 first_bundle=$3 first_class=$4
shift "$required_args"

work=$(mktemp -d)
processes=()
files=()
frozen_workers=()
cleanup() {
    local pid identity stat
    local -a fields
    for identity in "${frozen_workers[@]}"; do
        pid=${identity%:*}
        if stat=$(<"/proc/$pid/stat") 2>/dev/null; then
            read -r -a fields <<<"${stat##*) }"
            if [[ ${fields[19]:-} == "${identity#*:}" ]]; then kill -CONT "$pid" 2>/dev/null || true; fi
        fi
    done
    for pid in "${processes[@]}"; do kill "$pid" 2>/dev/null || true; done
    wait || true
    if (( ${#files[@]} )); then rm -f -- "${files[@]}"; fi
    rmdir -- "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
api_authority="$work/api.Xauthority"
files+=("$api_authority")
touch "$api_authority"
windows=

# Bubblewrap stays running as supervisor. Freeze only the sandboxed editor.
find_editor_process() {
    local pid=$1 executable=$2 name children child
    IFS= read -r name <"/proc/$pid/comm" || return 1
    if [[ $name == "$executable" ]]; then
        printf '%s\n' "$pid"
        return
    fi
    children=$(<"/proc/$pid/task/$pid/children") || return 1
    for child in $children; do
        if find_editor_process "$child" "$executable"; then return; fi
    done
    return 1
}

find_windows_window() {
    local display=$1 authority=$2 deadline=$3 window
    while (( SECONDS < deadline )); do
        window=$(DISPLAY=$display XAUTHORITY=$authority xwininfo -root -tree |
            awk -v title="\"$windows_editor_title\"" '!found && index($0, title) { print $1; found=1 }')
        if [[ $window =~ ^0x[0-9a-fA-F]+$ ]] &&
            DISPLAY=$display XAUTHORITY=$authority xwininfo -id "$window" | grep -q 'Map State: IsViewable'; then
            printf '%d\n' "$window"
            return
        fi
        sleep "$startup_poll_seconds"
    done
    return 1
}

start_editor() {
    local display=$1 bundle=$2 class=$3
    if [[ ! $display =~ ^:[0-9]+$ || ! $class =~ ^[0-9A-Fa-f]{32}$ ]]; then
        printf 'Expected a local X display and a VST3 class ID.\n' >&2
        return 2
    fi
    bundle=$(realpath -e -- "$bundle")
    local number=${display#:} title=${bundle%/}
    title=${title##*/}
    title=${title%.vst3}
    if [[ -S /tmp/.X11-unix/X$number || -e /tmp/.X${number}-lock ]]; then
        printf 'Choose an unused Xvfb display number.\n' >&2
        return 2
    fi
    local authority="$work/Xauthority.$number" pipe="$work/editor.$number"
    local cookie window attempt xvfb editor marker
    local executable=probe startup_timeout=$editor_start_timeout_seconds
    local launch=(bash "$script_dir/probe-vst3.sh" "$probe")
    if [[ -d $bundle/Contents/x86_64-win && ! -d $bundle/Contents/aarch64-linux ]]; then
        if [[ $(getconf PAGESIZE) != 4096 ]]; then
            printf 'Skipping Windows preview %s on a non-4 KiB kernel.\n' "$title" >&2
            return 0
        fi
        local windows_root
        windows_root=$(realpath -e -- "${KLANGKERN_WINDOWS_VST_DIRECTORY:?Set the Windows VST3 directory}")
        [[ $windows_root != / && $bundle == "$windows_root/"* ]] || return 2
        launch=(bash "$script_dir/experiments/run-windows-vst-worker.sh")
        executable=probe.exe
        startup_timeout=$windows_editor_start_timeout_seconds
    fi
    files+=("$authority" "$pipe.in" "$pipe.out")
    touch "$authority"
    mkfifo -m 600 "$pipe.in" "$pipe.out"
    cookie=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
    xauth -q -f "$authority" source - <<<"add $display MIT-MAGIC-COOKIE-1 $cookie"
    xauth -q -f "$api_authority" source - <<<"add $display MIT-MAGIC-COOKIE-1 $cookie"
    Xvfb "$display" -screen 0 "$screen_geometry" -nolisten tcp -auth "$authority" &
    xvfb=$!
    processes+=("$xvfb")
    for (( attempt=0; attempt<startup_retries; attempt++ )); do
        if DISPLAY=$display XAUTHORITY=$authority xdpyinfo >/dev/null 2>&1; then break; fi
        kill -0 "$xvfb" || return 1
        sleep "$startup_poll_seconds"
    done
    (( attempt < startup_retries )) || { printf 'Xvfb did not start.\n' >&2; return 1; }
    KLANGKERN_EDITOR_DISPLAY=$display XAUTHORITY=$authority \
        "${launch[@]}" "$bundle" "$class" --editor <>"$pipe.in" >"$pipe.out" &
    editor=$!
    processes+=("$editor")
    local deadline=$((SECONDS + startup_timeout))
    while (( SECONDS < deadline )) && IFS= read -r -t "$((deadline - SECONDS))" marker; do
        if [[ $executable == probe && $marker =~ ^[0-9]+$ ]]; then
            window=$marker
            break
        elif [[ $executable == probe.exe && $marker == WINDOWS_EDITOR_READY ]]; then
            window=$(find_windows_window "$display" "$authority" "$deadline")
            break
        fi
    done <>"$pipe.out"
    if [[ ! ${window:-} =~ ^[0-9]+$ ]]; then
        printf 'VST3 editor did not open.\n' >&2
        return 1
    fi
    # Give the editor time to finish its initial redraw before suspending it.
    sleep "$editor_warmup_seconds"
    local worker stat
    local -a fields
    worker=$(find_editor_process "$editor" "$executable") || { printf 'VST3 editor process not found.\n' >&2; return 1; }
    stat=$(<"/proc/$worker/stat")
    read -r -a fields <<<"${stat##*) }"
    frozen_workers+=("$worker:${fields[19]}")
    kill -STOP "$worker"
    printf -v windows '%s%s\t%s\t%s\t%s\t%s\t%s:%s\n' \
        "$windows" "$display" "$window" "$class" "$title" "$pipe" "$worker" "${fields[19]}"
}

start_editor "$first_display" "$first_bundle" "$first_class"
while (( $# )); do
    start_editor "$1" "$2" "$3"
    shift "$editor_args"
done
XAUTHORITY=$api_authority KLANGKERN_EDITOR_WINDOWS=$windows "$api" &
api_pid=$!
processes+=("$api_pid")
wait "$api_pid"
