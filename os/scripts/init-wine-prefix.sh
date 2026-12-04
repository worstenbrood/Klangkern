#!/usr/bin/env bash
set -euo pipefail

if (( $# != 1 )) || [[ $(id -un) != klangkern || $(getconf PAGESIZE) != 4096 ]]; then
    printf 'Usage on a 4 KiB kernel as klangkern: %s NEW_PREFIX_DIRECTORY\n' "$0" >&2
    exit 2
fi

source /etc/klangkern/windows-vst3.env
umask 077
mkdir -- "$1"
prefix=$(realpath -e -- "$1")
timeout --kill-after=5s 120s bwrap \
    --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --ro-bind /lib /lib --ro-bind /bin /bin \
    --ro-bind-try /lib64 /lib64 --ro-bind /etc/ld.so.cache /etc/ld.so.cache \
    --ro-bind-try /etc/fonts /etc/fonts --ro-bind-try /etc/alternatives /etc/alternatives \
    --proc /proc --dev /dev --tmpfs /tmp \
    --ro-bind "$KLANGKERN_WINDOWS_VST_WINE" /wine \
    --ro-bind "$KLANGKERN_BOX64" /box64 \
    --ro-bind "$KLANGKERN_BOX64_LIBS" /guest-libraries --bind "$prefix" /prefix \
    --setenv HOME /prefix --setenv WINEPREFIX /prefix --setenv LANG C.UTF-8 \
    --setenv PATH /wine/bin:/usr/bin:/bin --setenv WINESERVER /wine/bin/wineserver \
    --setenv WINELOADER /wine/bin/wine --setenv WINEDLLOVERRIDES 'mscoree,mshtml=' \
    --setenv WINEDEBUG -all --setenv BOX64_DYNACACHE 0 --setenv BOX64_NORCFILES 1 \
    --setenv BOX64_LD_LIBRARY_PATH /wine/lib64:/wine/lib:/guest-libraries --chdir /prefix \
    /usr/bin/xvfb-run -a /bin/sh -ec '
        /box64 /wine/bin/wine wineboot -i
        /box64 /wine/bin/wineserver -k
        /box64 /wine/bin/wineserver -w
    '
test -s "$prefix/system.reg"
test -s "$prefix/user.reg"
printf 'Initialized Wine prefix %s\n' "$prefix"
