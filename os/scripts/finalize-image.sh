#!/usr/bin/env bash
set -euo pipefail
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
if (( $# != 1 )) || [[ $(uname -m) != aarch64 || $EUID != 0 ]]; then
    printf 'Usage on an ARM64 Linux builder as root: %s BUILD_DIRECTORY\n' "$0" >&2
    exit 2
fi
cd "$(realpath -e -- "$1")"
raw=$PWD/base.img
[[ -f $raw && ! -L $raw ]]
root=$(mktemp -d "$PWD/verify.XXXXXX")
loop=$(losetup --find --show --partscan "$raw")
[[ $loop =~ ^/dev/loop[0-9]+$ ]]
trap 'umount -R "$root" 2>/dev/null || true; losetup -d "$loop"; rmdir "$root"' EXIT
mount "${loop}p2" "$root"
[[ $(findmnt -no SOURCE "$root") == "${loop}p2" ]]
mapfile -t installed < <(chroot "$root" dpkg-query -W -f='${db:Status-Abbrev} ${Package}\n' | awk '$1=="ii" && $2 ~ /^(gcc|g\+\+|cpp)(-[0-9]+)?(-aarch64-linux-gnu)?$|^(build-essential|make|dpkg-dev|git|git-man|linux-libc-dev|libc6-dev|libstdc\+\+-[0-9]+-dev|libgcc-[0-9]+-dev)$/ {print $2}')
if (( ${#installed[@]} )); then
    chroot "$root" apt-get -s purge "${installed[@]}" | tee trim-plan.txt
    if grep -Eq '^Purg (linux-image|raspberrypi|raspi-|caddy|openssh|network-manager|jackd|alsa-utils|bubblewrap|libprotobuf|xvfb|systemd)' trim-plan.txt; then exit 1; fi
    chroot "$root" env DEBIAN_FRONTEND=noninteractive apt-get -y purge "${installed[@]}"
fi
chroot "$root" caddy validate --config /etc/caddy/Caddyfile --adapter caddyfile
printf 'uninitialized\n' > "$root/etc/machine-id"
rm -f -- "$root/etc/ssh/sshd_not_to_be_run"
chroot "$root" dpkg-query -W > packages.tsv
test ! -x "$root/usr/bin/gcc"
test ! -x "$root/usr/bin/startx"
test ! -x "$root/usr/bin/cargo"
systemctl --root="$root" is-enabled ssh.service caddy.service klangkern.service klangkern-preview.service
test ! -e "$root/var/lib/klangkern/.klangkern/audio-config.json"
df -h "$root"
sync -f "$root"
fstrim -v "$root" || true
umount "$root"
mount -o ro "${loop}p2" "$root"
mount -t tmpfs -o mode=0755 tmpfs "$root/dev"
for device in null zero random urandom tty; do
    touch "$root/dev/$device"
    mount --bind "/dev/$device" "$root/dev/$device"
done
mount -t proc proc "$root/proc"
mount -t tmpfs -o mode=0755 tmpfs "$root/run"
mount -t tmpfs -o mode=1777 tmpfs "$root/tmp"
mount -t tmpfs -o mode=0755 tmpfs "$root/var/lib"
install -d "$root/run/sshd"
chroot "$root" ssh-keygen -q -t ed25519 -N "" -f /tmp/sshd-test
chroot "$root" /usr/sbin/sshd -t -h /tmp/sshd-test
chroot "$root" /usr/sbin/sshd -T -h /tmp/sshd-test | grep -Fx "passwordauthentication no"
uid=$(awk -F: '$1=="klangkern" {print $3}' "$root/etc/passwd")
gid=$(awk -F: '$1=="klangkern" {print $3}' "$root/etc/group")
install -d -o "$uid" -g "$gid" -m 0700 "$root/var/lib/klangkern" "$root/run/klangkern"
unshare --net bash -euo pipefail -c '
    ip link set lo up
    ip addr add 192.168.104.1/24 dev lo
    ip addr add 198.51.100.1/24 dev lo
    root=$1 uid=$2 gid=$3
    chroot --userspec="$uid:$gid" "$root" env HOME=/var/lib/klangkern KLANGKERN_API_PORT=5080 KLANGKERN_WEB_ROOT=/opt/klangkern/web KLANGKERN_SOCKET=/run/klangkern/engine.sock /opt/klangkern/bin/klangkern-api &
    api=$!
    chroot "$root" env HOME=/tmp caddy run --config /etc/caddy/Caddyfile --adapter caddyfile &
    proxy=$!
    trap "kill $proxy $api 2>/dev/null || true; wait $proxy $api 2>/dev/null || true" EXIT
    curl -fsS --retry 8 --retry-all-errors --retry-delay 1 --interface 192.168.104.1 http://192.168.104.1/ | grep -o "<title>KLANGKERN</title>"
    curl -fsS --interface 192.168.104.1 http://192.168.104.1/api/presets
    code=$(curl -sS --interface 198.51.100.1 -o /dev/null -w "%{http_code}" http://192.168.104.1/)
    test "$code" = 403
' bash "$root" "$uid" "$gid"
umount -R "$root"
fsck.fat -n "${loop}p1"
e2fsck -fn "${loop}p2"