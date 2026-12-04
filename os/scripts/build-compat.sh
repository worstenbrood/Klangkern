#!/usr/bin/env bash
set -euo pipefail

if (( $# != 3 )); then
    printf 'Usage: %s BOX64_CHECKOUT WINE_ARCHIVE NEW_OUTPUT_DIRECTORY\n' "$0" >&2
    exit 2
fi

os=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
source "$os/versions.env"
box64=$(realpath -e -- "$1")
wine=$(realpath -e -- "$2")
[[ $(uname -m) == aarch64 && $(git -C "$box64" rev-parse HEAD) == "$BOX64_COMMIT" ]]
printf '%s  %s\n' "$WINE_SHA256" "$wine" | sha256sum --check
mkdir -- "$3"
out=$(realpath -e -- "$3")
install -d "$out/compat/wine" "$out/compat/guest-libraries"
cmake -S "$box64" -B "$out/build" -DRPI5ARM64=ON -DARM_DYNAREC=ON \
    -DBOX32=OFF -DBUNDLE_X86_LIBS=OFF -DCMAKE_BUILD_TYPE=Release
cmake --build "$out/build" --parallel "${JOBS:-$(nproc)}" --target box64
install -m 0755 "$out/build/box64" "$out/compat/box64"
install -m 0644 "$box64/LICENSE" "$out/compat/BOX64-LICENSE"
for library in libgcc_s.so.1 libstdc++.so.6 libunwind.so.8; do
    install -m 0644 "$box64/x64lib/$library" "$out/compat/guest-libraries/$library"
done
tar --extract --xz --file="$wine" --directory="$out/compat/wine" \
    --strip-components=1 --no-same-owner --no-same-permissions
test -x "$out/compat/wine/bin/wine"
test -x "$out/compat/wine/bin/wineserver"
printf 'Staged Box64 and Wine in %s/compat\n' "$out"
