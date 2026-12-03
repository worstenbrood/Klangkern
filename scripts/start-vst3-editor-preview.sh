#!/usr/bin/env bash
set -euo pipefail

required_args=5
editor_args=3
max_editors=8
screen_geometry=1920x1200x24
startup_retries=100
startup_poll_seconds=.05
editor_start_timeout_seconds=10
editor_warmup_seconds=2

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
cleanup() {
    local pid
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
    local pid=$1 name children child
    IFS= read -r name <"/proc/$pid/comm" || return 1
    if [[ $name == probe ]]; then
        printf '%s\n' "$pid"
        return
    fi
    children=$(<"/proc/$pid/task/$pid/children") || return 1
    for child in $children; do
        if find_editor_process "$child"; then return; fi
    done
    return 1
}

start_editor() {
    local display=$1 bundle=$2 class=$3
    if [[ ! $display =~ ^:[0-9]+$ || ! $class =~ ^[0-9A-Fa-f]{32}$ ]]; then
        printf 'Expected a local X display and a VST3 class ID.\n' >&2
        return 2
    fi
    local number=${display#:} title=${bundle%/}
    title=${title##*/}
    title=${title%.vst3}
    if [[ -S /tmp/.X11-unix/X$number || -e /tmp/.X${number}-lock ]]; then
        printf 'Choose an unused Xvfb display number.\n' >&2
        return 2
    fi
    local authority="$work/Xauthority.$number" pipe="$work/editor.$number"
    local cookie window attempt xvfb editor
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
        bash "$script_dir/probe-vst3.sh" "$probe" "$bundle" "$class" --editor <>"$pipe.in" >"$pipe.out" &
    editor=$!
    processes+=("$editor")
    local deadline=$((SECONDS + editor_start_timeout_seconds))
    while (( SECONDS < deadline )) && IFS= read -r -t "$((deadline - SECONDS))" window; do
        if [[ $window =~ ^[0-9]+$ ]]; then break; fi
    done <>"$pipe.out"
    if [[ ! ${window:-} =~ ^[0-9]+$ ]]; then
        printf 'VST3 editor did not open.\n' >&2
        return 1
    fi
    # Give the editor time to finish its initial redraw before suspending it.
    sleep "$editor_warmup_seconds"
    local worker stat
    local -a fields
    worker=$(find_editor_process "$editor") || { printf 'VST3 editor process not found.\n' >&2; return 1; }
    stat=$(<"/proc/$worker/stat")
    read -r -a fields <<<"${stat##*) }"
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
