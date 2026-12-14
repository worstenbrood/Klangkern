#!/usr/bin/env bash
set -euo pipefail
os=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)
if (( $# < 1 || $# > 2 )) || [[ $(uname -m) != aarch64 || $EUID != 0 ]]; then
    printf 'Usage on an ARM64 Linux builder as root: %s BUILD_DIRECTORY [--windows-vst3-fex]\n' "$0" >&2
    exit 2
fi
build=$(realpath -e -- "$1")
cd "$build"
raw="$build/base.img"
test -f "$raw"
test ! -L "$raw"
windows_profile=${2:---windows-vst3}
case $windows_profile in --windows-vst3|--windows-vst3-fex) ;; *) exit 2 ;; esac
bash "$os/scripts/stage.sh" artifacts overlay --preview "$windows_profile"
old_id=$(sfdisk --disk-id "$raw")
truncate -s 5G "$raw"
printf ', +\n' | sfdisk -N 2 "$raw"
new_id=0x$(od -An -N4 -tx4 /dev/urandom | tr -d ' ')
sfdisk --disk-id "$raw" "$new_id"
root=$(mktemp -d "$build/root.XXXXXX")
boot=$(mktemp -d "$build/boot.XXXXXX")
loop=''
cleanup() {
    set +e
    for path in "$root/proc" "$root/dev/pts" "$root/dev/tty" "$root/dev/urandom" "$root/dev/random" "$root/dev/zero" "$root/dev/null" "$root/dev" "$root" "$boot"; do
        if mountpoint -q "$path"; then umount "$path"; fi
    done
    if [[ -n "$loop" ]]; then losetup -d "$loop"; fi
    rmdir "$root" "$boot"
}
trap cleanup EXIT
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
loop=$(losetup --find --show --partscan "$raw")
[[ "$loop" =~ ^/dev/loop[0-9]+$ ]]
for attempt in {1..15}; do
    if [[ -b ${loop}p1 && -b ${loop}p2 ]]; then break; fi
    sleep 1
done
mount "${loop}p1" "$boot"
e2fsck -pf "${loop}p2" || [[ $? == 1 ]]
resize2fs "${loop}p2"
mount "${loop}p2" "$root"
sed -i "s/${old_id#0x}/${new_id#0x}/g" "$boot/cmdline.txt" "$root/etc/fstab"
grep -F "root=PARTUUID=${new_id#0x}-02" "$boot/cmdline.txt"
test "$(findmnt -no SOURCE "$root")" = "${loop}p2"
test -s "$boot/kernel8.img"
test -s "$boot/bcm2712-rpi-5-b.dtb"
test -s "$boot/overlays/hifiberry-dac8x.dtbo"
kernel_config=$(find "$root/boot" -maxdepth 1 -name 'config-*-rpi-v8' -print -quit)
if [[ -z "$kernel_config" ]]; then
    kernel_config=$(find "$root/usr/lib/modules" -path '*/config' -path '*-rpi-v8/*' -print -quit)
fi
test -n "$kernel_config"
grep -x 'CONFIG_ARM64_4K_PAGES=y' "$kernel_config"
kernel_release=$(basename "$kernel_config")
if [[ "$kernel_release" == config-* ]]; then kernel_release=${kernel_release#config-};
else kernel_release=$(basename "$(dirname "$kernel_config")"); fi
test -d "$root/lib/modules/$kernel_release"
install -m 0644 "$os/boot/pi5-4k.conf" "$boot/klangkern-4k.conf"
install -m 0644 "$os/boot/raspiaudio-8x8.conf" "$boot/klangkern-raspiaudio.conf"
if ! grep -Fxq 'include klangkern-4k.conf' "$boot/config.txt"; then
    printf '\n[all]\ninclude klangkern-4k.conf\ninclude klangkern-raspiaudio.conf\n' >> "$boot/config.txt"
fi
df -h "$root"
test ! -e "$root/usr/sbin/policy-rc.d"
printf '#!/bin/sh\nexit 101\n' > "$root/usr/sbin/policy-rc.d"
chmod 0755 "$root/usr/sbin/policy-rc.d"
mv "$root/etc/resolv.conf" "$root/etc/resolv.conf.klangkern-build"
cp -L /etc/resolv.conf "$root/etc/resolv.conf"
mount -t tmpfs -o mode=0755,size=4m tmpfs "$root/dev"
for dev in null zero random urandom tty; do
    touch "$root/dev/$dev"
    mount --bind "/dev/$dev" "$root/dev/$dev"
done
mkdir "$root/dev/pts"
mount -t devpts -o newinstance devpts "$root/dev/pts"
mount -t proc proc "$root/proc"
mapfile -t packages < <(awk '!/^#/ && NF {print $1}' "$os"/packages/*.txt | sort -u)
packages+=(openssh-server caddy)
chroot "$root" apt-get -o Acquire::Retries=2 update
chroot "$root" env DEBIAN_FRONTEND=noninteractive apt-get -y --no-install-recommends install "${packages[@]}"
chroot "$root" apt-get clean
find "$root/var/lib/apt/lists" -maxdepth 1 -type f ! -name lock -delete
rm "$root/usr/sbin/policy-rc.d" "$root/etc/resolv.conf"
mv "$root/etc/resolv.conf.klangkern-build" "$root/etc/resolv.conf"
chroot "$root" sh -ec 'test -x /usr/sbin/sshd'
install -d "$root/etc/ssh/sshd_config.d"
printf 'PasswordAuthentication no\nKbdInteractiveAuthentication no\n' > "$root/etc/ssh/sshd_config.d/01-klangkern-key-only.conf"
cp -a overlay/. "$root/"
chown -R root:root "$root/opt/klangkern"
systemd-sysusers --root="$root"
install -m 0644 "$os/config/image-lan.Caddyfile" "$root/etc/caddy/Caddyfile"
test -e "$root/usr/lib/systemd/system/regenerate_ssh_host_keys.service" || test -e "$root/lib/systemd/system/regenerate_ssh_host_keys.service"
systemctl --root="$root" enable regenerate_ssh_host_keys.service
rm -f "$root"/etc/ssh/ssh_host_*_key "$root"/etc/ssh/ssh_host_*_key.pub
systemctl --root="$root" enable klangkern.service klangkern-preview.service ssh.service caddy.service
chroot "$root" caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile
chroot "$root" dpkg-query -W > "$build/packages.tsv"
systemctl --root="$root" is-enabled klangkern.service
binaries=(klangkern klangkern-api klangkern-vst3-probe)
if [[ $windows_profile == --windows-vst3-fex ]]; then
    binaries+=(../compat/wine/bin/wine ../compat/wine/bin/wineserver)
else
    binaries+=(../compat/box64)
fi
for binary in "${binaries[@]}"; do
    deps=$(chroot "$root" ldd "/opt/klangkern/bin/$binary")
    printf '%s\n' "$deps"
    [[ "$deps" != *'not found'* ]]
done
test -f "$root/opt/klangkern/web/index.html"
if [[ $windows_profile == --windows-vst3-fex ]]; then
    chroot "$root" /opt/klangkern/compat/wine/bin/wine --version
else
    chroot "$root" /opt/klangkern/compat/box64 -v
    chroot "$root" env BOX64_NORCFILES=1 BOX64_DYNACACHE=0 BOX64_LD_LIBRARY_PATH=/opt/klangkern/compat/wine/lib64:/opt/klangkern/compat/wine/lib:/opt/klangkern/compat/guest-libraries /opt/klangkern/compat/box64 /opt/klangkern/compat/wine/bin/wine --version
fi
test ! -e "$root/usr/bin/startx"

test ! -e "$root/usr/bin/cargo"
test ! -e "$root/var/lib/klangkern/.klangkern/audio-config.json"
printf '%s\n' "$kernel_release" > "$build/kernel-release.txt"
sync -f "$root"
sync -f "$boot"
umount "$root/proc" "$root/dev/pts"
for dev in tty urandom random zero null; do umount "$root/dev/$dev"; done
umount "$root/dev" "$root" "$boot"
fsck.fat -n "${loop}p1"
e2fsck -fn "${loop}p2"
lsblk -o NAME,SIZE,FSTYPE,PARTUUID "$loop"
