#!/usr/bin/env bash
set -euo pipefail

required_args=5
editor_args=3
max_editors=24
screen_geometry=1920x1200x24
tile_width=1920
tile_height=1200
tile_columns=4
startup_retries=100
startup_poll_seconds=.05
editor_start_timeout_seconds=10
windows_editor_start_timeout_seconds=30
editor_warmup_seconds=2
linux_editor_niceness=5
windows_editor_title='Klangkern Windows VST3 editor'
single_editor=false
windows_host=false
linux_editor=false
shared_display_enabled=false
if [[ ${1:-} == --live-catalog ]]; then
    [[ $# == 4 && $2 =~ ^:[0-9]+$ ]]
    export KLANGKERN_EDITOR_LIVE_CATALOG=1
    export KLANGKERN_EDITOR_SHARED_DISPLAY=$2
    export KLANGKERN_WINDOWS_EDITOR_PROBE
    KLANGKERN_WINDOWS_EDITOR_PROBE=$(realpath -e -- "$3")
    export KLANGKERN_WINDOWS_EDITOR_API
    KLANGKERN_WINDOWS_EDITOR_API=$(realpath -e -- "$4")
    export KLANGKERN_WINDOWS_EDITOR_LAUNCHER
    KLANGKERN_WINDOWS_EDITOR_LAUNCHER=$(realpath -e -- "$0")
    live_catalog=true
else
    live_catalog=false
fi
if [[ ${1:-} == --shared-display ]]; then
    shared_display_enabled=true
    shift
fi
if [[ ${1:-} == --windows-editor ]]; then
    single_editor=true
    shift
fi
if [[ ${1:-} == --linux-editor ]]; then
    linux_editor=true
    single_editor=true
    shift
fi
if [[ ${1:-} == --windows-host ]]; then
    windows_host=true
    single_editor=true
    shift
fi

if ! $live_catalog && (( $# < required_args || ($# - required_args) % editor_args != 0 || ($# - required_args) / editor_args >= max_editors )); then
    printf 'Usage: %s [--shared-display] :DISPLAY PROBE BUNDLE CLASS_ID API_BINARY [:DISPLAY BUNDLE CLASS_ID ...]\n' "$0" >&2
    exit 2
fi
script_dir=$(dirname "$(realpath -e -- "$0")")
if ! $live_catalog; then
    probe=$(realpath -e -- "$2")
    api=$(realpath -e -- "$5")
    first_display=$1 first_bundle=$3 first_class=$4
    shift "$required_args"
fi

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
if $single_editor; then
    api_authority=${XAUTHORITY:?Missing preview Xauthority}
    # Watch the API control pipe during startup as well as while the host is ready.
    exec {control_fd}<&0
    (
        while IFS= read -r _ <&"$control_fd"; do :; done
        kill -TERM "$$"
    ) &
    control_watch=$!
    processes+=("$control_watch")
    exec {control_fd}<&-
else
    files+=("$api_authority")
    touch "$api_authority"
fi
windows=
entry_index=0

start_display() {
    local display=$1 authority=$2 geometry=$3 number=${1#:}
    local cookie attempt xvfb
    if [[ -S /tmp/.X11-unix/X$number || -e /tmp/.X${number}-lock ]]; then
        printf 'Choose an unused Xvfb display number.\n' >&2
        return 2
    fi
    cookie=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
    xauth -q -f "$authority" source - <<<"add $display MIT-MAGIC-COOKIE-1 $cookie"
    if [[ $api_authority != "$authority" ]]; then
        xauth -q -f "$api_authority" source - <<<"add $display MIT-MAGIC-COOKIE-1 $cookie"
    fi
    Xvfb "$display" -screen 0 "$geometry" -nolisten tcp -auth "$authority" &
    xvfb=$!
    processes+=("$xvfb")
    for (( attempt=0; attempt<startup_retries; attempt++ )); do
        if DISPLAY=$display XAUTHORITY=$authority xdpyinfo >/dev/null 2>&1; then return; fi
        kill -0 "$xvfb" || return 1
        sleep "$startup_poll_seconds"
    done
    printf 'Xvfb did not start.\n' >&2
    return 1
}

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

is_windows_bundle() {
    [[ -d $1/Contents/x86_64-win && ! -d $1/Contents/aarch64-linux ]]
}

start_editor() {
    local display=$1 bundle=$2 class=$3
    if [[ ! $display =~ ^:[0-9]+$ || ! $class =~ ^[0-9A-Fa-f]{32}$ ]]; then
        printf 'Expected a local X display and a VST3 class ID.\n' >&2
        return 2
    fi
    bundle=$(realpath -e -- "$bundle")
    entry_index=$((entry_index + 1))
    local number=$entry_index title=${bundle%/}
    title=${title##*/}
    title=${title%.vst3}
    local authority="$work/Xauthority.$number" pipe="$work/editor.$number"
    local window editor marker
    display=${KLANGKERN_EDITOR_SHARED_DISPLAY:-$display}
    local executable=probe startup_timeout=$editor_start_timeout_seconds
    local launch=(bash "$script_dir/probe-vst3.sh" "$probe")
    if ! $single_editor && $shared_display_enabled && ! is_windows_bundle "$bundle"; then
        printf -v windows '%s%s\t0\t%s\t%s\t\tlinux\t%s\n' "$windows" "$display" "$class" "$title" "$bundle"
        return
    fi
    if is_windows_bundle "$bundle"; then
        if [[ $(getconf PAGESIZE) != 4096 ]]; then
            printf 'Skipping Windows preview %s on a non-4 KiB kernel.\n' "$title" >&2
            return 0
        fi
        local windows_root
        windows_root=$(realpath -e -- "${KLANGKERN_WINDOWS_VST_DIRECTORY:?Set the Windows VST3 directory}")
        [[ $windows_root != / && $bundle == "$windows_root/"* ]] || return 2
        if ! $single_editor; then
            printf -v windows '%s%s\t0\t%s\t%s\t\t\t%s\n' \
                "$windows" "$display" "$class" "$title" "$bundle"
            return
        fi
        launch=(bash "$script_dir/experiments/run-windows-vst-worker.sh")
        executable=probe.exe
        startup_timeout=$windows_editor_start_timeout_seconds
    fi
    if $linux_editor; then launch=(nice -n "$linux_editor_niceness" "${launch[@]}"); fi
    files+=("$pipe.in" "$pipe.out")
    mkfifo -m 600 "$pipe.in" "$pipe.out"
    if $linux_editor || [[ -n ${KLANGKERN_EDITOR_SHARED_DISPLAY:-} ]]; then
        authority=$api_authority
    else
        files+=("$authority")
        touch "$authority"
        start_display "$display" "$authority" "$screen_geometry"
    fi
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
    if $linux_editor || ! $single_editor; then sleep "$editor_warmup_seconds"; fi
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

if $live_catalog; then
    rows=$(((max_editors + tile_columns - 1) / tile_columns))
    start_display "$KLANGKERN_EDITOR_SHARED_DISPLAY" "$api_authority" "$((tile_columns * tile_width))x$((rows * tile_height))x24"
    XAUTHORITY=$api_authority "$KLANGKERN_WINDOWS_EDITOR_API" &
    api_pid=$!
    processes+=("$api_pid")
    wait "$api_pid"
    exit
fi

if $windows_host; then
    display=${KLANGKERN_EDITOR_SHARED_DISPLAY:?Missing shared editor display}
    bundle_root=${KLANGKERN_WINDOWS_VST_DIRECTORY:?Missing Windows plug-in directory}
    pipe="$work/windows-host"
    files+=("$pipe.in" "$pipe.out")
    mkfifo -m 600 "$pipe.in" "$pipe.out"
    KLANGKERN_EDITOR_DISPLAY=$display XAUTHORITY=$api_authority \
        bash "$script_dir/experiments/run-windows-vst-worker.sh" "$bundle_root" --editor-host \
        <>"$pipe.in" 1<>"$pipe.out" &
    editor=$!
    processes+=("$editor")
    if ! IFS= read -r -t "$windows_editor_start_timeout_seconds" marker <>"$pipe.out" ||
        [[ $marker != WINDOWS_HOST_READY ]]; then
        printf 'The reusable Windows editor host did not start.\n' >&2
        exit 1
    fi
    worker=$(find_editor_process "$editor" probe.exe)
    stat=$(<"/proc/$worker/stat")
    read -r -a fields <<<"${stat##*) }"
    identity="$worker:${fields[19]}"
    frozen_workers+=("$identity")
    printf '%s\n' "$pipe"
    wait "$control_watch"
    exit
fi

if $shared_display_enabled; then
    [[ $first_display =~ ^:[0-9]+$ ]]
    slots=$((1 + $# / editor_args))
    columns=$((slots < tile_columns ? slots : tile_columns))
    rows=$(((slots + tile_columns - 1) / tile_columns))
    export KLANGKERN_EDITOR_SHARED_DISPLAY=$first_display
    start_display "$first_display" "$api_authority" "$((columns * tile_width))x$((rows * tile_height))x24"
fi
start_editor "$first_display" "$first_bundle" "$first_class"
if $single_editor; then
    [[ -n $windows ]]
    printf '%s' "$windows"
    wait "$control_watch"
    exit
fi
while (( $# )); do
    start_editor "$1" "$2" "$3"
    shift "$editor_args"
done
XAUTHORITY=$api_authority KLANGKERN_EDITOR_WINDOWS=$windows \
    KLANGKERN_WINDOWS_EDITOR_LAUNCHER="$script_dir/${0##*/}" \
    KLANGKERN_WINDOWS_EDITOR_PROBE="$probe" KLANGKERN_WINDOWS_EDITOR_API="$api" "$api" &
api_pid=$!
processes+=("$api_pid")
wait "$api_pid"
