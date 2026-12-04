#!/usr/bin/env bash
set -euo pipefail

if (( $# != 2 )); then
    printf 'Usage: %s PI_LINUX_CHECKOUT NEW_OUTPUT_DIRECTORY\n' "$0" >&2
    exit 2
fi

os=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
source "$os/versions.env"
linux=$(realpath -e -- "$1")
[[ $(git -C "$linux" rev-parse HEAD) == "$PI_KERNEL_COMMIT" ]]
if [[ $(uname -m) != aarch64 && -z ${CROSS_COMPILE:-} ]]; then
    printf 'Set CROSS_COMPILE to the ARM64 toolchain prefix on a non-ARM64 builder.\n' >&2
    exit 2
fi
mkdir -- "$2"
out=$(realpath -e -- "$2")
mkdir -- "$out/build" "$out/rootfs"
kernel=(make -C "$linux" ARCH=arm64 "O=$out/build")
"${kernel[@]}" bcm2711_defconfig
"$linux/scripts/config" --file "$out/build/.config" \
    --enable ARM64_4K_PAGES --enable USER_NS --enable PID_NS \
    --enable NET_NS --enable IPC_NS --enable UTS_NS
"${kernel[@]}" olddefconfig
for option in ARM64_4K_PAGES USER_NS PID_NS NET_NS IPC_NS UTS_NS; do
    grep -qx "CONFIG_$option=y" "$out/build/.config"
done
"${kernel[@]}" -j"${JOBS:-$(nproc)}" Image modules dtbs
boot="$out/rootfs/boot/firmware"
install -d "$boot/overlays"
install -m 0644 "$out/build/arch/arm64/boot/Image" "$boot/kernel8.img"
install -m 0644 "$out"/build/arch/arm64/boot/dts/broadcom/bcm2712*.dtb "$boot/"
install -m 0644 "$out/build/arch/arm64/boot/dts/overlays/hifiberry-dac8x.dtbo" "$boot/overlays/"
"${kernel[@]}" "INSTALL_MOD_PATH=$out/rootfs" modules_install
install -m 0644 "$os/boot/pi5-4k.conf" "$boot/klangkern-4k.conf"
printf 'Staged kernel, DTBs and modules in %s/rootfs\n' "$out"
