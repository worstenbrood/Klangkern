#!/usr/bin/env bash
set -euo pipefail

app=/opt/klangkern
display=:96
exec "$app/scripts/start-vst3-editor-preview.sh" --live-catalog "$display" \
    "$app/bin/klangkern-vst3-probe" "$app/bin/klangkern-api"
