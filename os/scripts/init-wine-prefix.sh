#!/usr/bin/env bash
set -euo pipefail

if (( $# < 1 || $# > 2 )) || [[ ${2:---fex} != --fex || $(id -un) != klangkern || $(getconf PAGESIZE) != 4096 ]]; then
    printf 'Usage on a 4 KiB kernel as klangkern: %s NEW_PREFIX_DIRECTORY [--fex]\n' "$0" >&2
    exit 2
fi

source /etc/klangkern/windows-vst3.env
if [[ ${2:-} == --fex ]]; then
    KLANGKERN_WINDOWS_VST_BACKEND=fex-arm64ec
    KLANGKERN_WINDOWS_VST_WINE=${KLANGKERN_WINDOWS_VST_FEX_WINE:?Set the secondary FEX Wine runtime}
fi
umask 077
mkdir -- "$1"
prefix=$(realpath -e -- "$1")
runtime_options=()
launcher=()
case ${KLANGKERN_WINDOWS_VST_BACKEND:-box64} in
    box64)
        runtime_options=(--ro-bind "$KLANGKERN_BOX64" /box64
            --ro-bind "$KLANGKERN_BOX64_LIBS" /guest-libraries
            --setenv BOX64_DYNACACHE 0 --setenv BOX64_NORCFILES 1
            --setenv BOX64_LD_LIBRARY_PATH /wine/lib64:/wine/lib:/guest-libraries)
        launcher=(/box64)
        ;;
    fex-arm64ec) ;;
    *) printf 'Unknown Windows VST3 backend.\n' >&2; exit 2 ;;
esac
timeout --kill-after=5s 120s bwrap \
    --unshare-all --die-with-parent --new-session --clearenv \
    --ro-bind /usr /usr --ro-bind /lib /lib --ro-bind /bin /bin \
    --ro-bind-try /lib64 /lib64 --ro-bind /etc/ld.so.cache /etc/ld.so.cache \
    --ro-bind-try /etc/fonts /etc/fonts --ro-bind-try /etc/alternatives /etc/alternatives \
    --proc /proc --dev /dev --tmpfs /tmp \
    --ro-bind "$KLANGKERN_WINDOWS_VST_WINE" /wine \
    "${runtime_options[@]}" --bind "$prefix" /prefix \
    --setenv HOME /prefix --setenv WINEPREFIX /prefix --setenv LANG C.UTF-8 \
    --setenv PATH /wine/bin:/usr/bin:/bin --setenv WINESERVER /wine/bin/wineserver \
    --setenv WINELOADER /wine/bin/wine --setenv WINEDLLOVERRIDES 'mscoree,mshtml=' \
    --setenv WINEDEBUG -all --chdir /prefix \
    /usr/bin/xvfb-run -a /bin/sh -ec '
        "$@" /wine/bin/wine wineboot -i
        "$@" /wine/bin/wineserver -k
        "$@" /wine/bin/wineserver -w
    ' sh "${launcher[@]}"
test -s "$prefix/system.reg"
test -s "$prefix/user.reg"
printf 'Initialized Wine prefix %s\n' "$prefix"
