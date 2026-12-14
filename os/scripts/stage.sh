#!/usr/bin/env bash
set -euo pipefail

if (( $# < 2 )); then
    printf 'Usage: %s ARTIFACT_DIRECTORY NEW_OVERLAY [--native-vst3] [--preview] [--windows-vst3|--windows-vst3-fex] [--lan-web]\n' "$0" >&2
    exit 2
fi

os=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
repo=$(dirname -- "$os")
artifacts=$(realpath -e -- "$1")
output=$2
shift 2
native=false preview=false windows=false lan_web=false
windows_backend=box64
while (( $# )); do
    case $1 in
        --native-vst3) native=true ;;
        --preview) preview=true; native=true ;;
        --windows-vst3) windows=true; native=true ;;
        --windows-vst3-fex) windows=true; native=true; windows_backend=fex-arm64ec ;;
        --lan-web) lan_web=true ;;
        *) printf 'Unknown profile: %s\n' "$1" >&2; exit 2 ;;
    esac
    shift
done

for binary in klangkern klangkern-api; do
    test -x "$artifacts/$binary"
done
test -f "$artifacts/web/index.html"
test -d "$artifacts/web/assets"
if $native; then
    test -x "$artifacts/klangkern-vst3-probe"
fi
if $windows; then
    test -f "$artifacts/klangkern-vst3-windows.exe"
    test -x "$artifacts/compat/wine/bin/wine"
    test -x "$artifacts/compat/wine/bin/wineserver"
    if [[ $windows_backend == box64 ]]; then
        test -x "$artifacts/compat/box64"
        for lib in libgcc_s.so.1 libstdc++.so.6 libunwind.so.8; do
            test -f "$artifacts/compat/guest-libraries/$lib"
        done
    else
        for executable in wine wineserver; do
            LC_ALL=C file -Lb "$artifacts/compat/wine/bin/$executable" | grep -Eq '^ELF .*ARM aarch64'
        done
    fi
fi

mkdir -- "$output"
root=$(realpath -e -- "$output")
app="$root/opt/klangkern"
units="$root/etc/systemd/system"
config="$root/etc/klangkern"
tmpfiles="$root/usr/lib/tmpfiles.d"
install -d "$app/bin" "$app/scripts" "$units" "$config" "$tmpfiles" \
    "$root/usr/lib/sysusers.d"
install -m 0755 "$artifacts/klangkern" "$artifacts/klangkern-api" "$app/bin/"
cp -a "$artifacts/web" "$app/web"
install -m 0644 "$os/systemd/klangkern.service" "$units/"
install -m 0644 "$os/systemd/klangkern.conf" "$root/usr/lib/sysusers.d/"
install -m 0644 "$os/systemd/klangkern-tmpfiles.conf" "$tmpfiles/klangkern.conf"

if $lan_web; then
    install -m 0644 "$os/systemd/klangkern-lan.socket" "$os/systemd/klangkern-lan.service" "$units/"
fi

if $native; then
    install -m 0755 "$artifacts/klangkern-vst3-probe" "$app/bin/"
    install -m 0755 "$repo/scripts/probe-vst3.sh" "$app/scripts/"
    install -D -m 0644 "$os/systemd/native-vst3.conf" "$units/klangkern.service.d/20-native-vst3.conf"
fi
if $preview; then
    install -m 0644 "$os/systemd/klangkern-preview.service" "$units/"
    install -m 0755 "$repo/scripts/start-vst3-editor-preview.sh" "$os/scripts/preview-service.sh" "$app/scripts/"
    install -m 0644 "$os/config/preview.Caddyfile" "$config/"
fi
if $windows; then
    install -m 0644 "$artifacts/klangkern-vst3-windows.exe" "$app/bin/"
    cp -a "$artifacts/compat" "$app/compat"
    install -d "$app/scripts/experiments"
    install -m 0755 "$repo/scripts/experiments/run-windows-vst-worker.sh" \
        "$repo/scripts/experiments/run-windows-vst-probe.sh" "$app/scripts/experiments/"
    install -m 0644 "$repo/scripts/experiments/box64-background.rc" "$app/scripts/experiments/"
    install -m 0644 "$os/config/windows-vst3.env" "$config/"
    if [[ $windows_backend == fex-arm64ec ]]; then
        sed -i '/^KLANGKERN_BOX64/d; s|/\.klangkern/wine$|/.klangkern/wine-fex|' "$config/windows-vst3.env"
        printf 'KLANGKERN_WINDOWS_VST_BACKEND=%s\n' "$windows_backend" >> "$config/windows-vst3.env"
    fi
    install -m 0644 "$os/systemd/windows-tmpfiles.conf" "$tmpfiles/klangkern-windows.conf"
    install -m 0755 "$os/scripts/init-wine-prefix.sh" "$os/scripts/prepare-wine-prefixes.sh" "$app/scripts/"
    install -D -m 0644 "$os/systemd/windows-vst3.conf" "$units/klangkern.service.d/30-windows-vst3.conf"
    if $preview; then
        install -D -m 0644 "$os/systemd/windows-vst3.conf" "$units/klangkern-preview.service.d/30-windows-vst3.conf"
    fi
fi

printf 'Staged Klangkern overlay in %s\n' "$root"
