#!/usr/bin/env bash
set -u
uname -a
cat /etc/os-release
for cmd in aplay arecord aconnect jack_lsp; do
 if command -v "$cmd" >/dev/null; then case "$cmd" in aplay|arecord) "$cmd" -l;; aconnect) "$cmd" -l;; jack_lsp) "$cmd" -tp;; esac; fi
done
cat /proc/asound/cards
