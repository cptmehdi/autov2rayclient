#!/bin/sh
# Build helper for this machine.
#
# The Rust GNU toolchain ships its own linker (rust-lld) and CRT objects, but
# neither the linker nor the mingw import libraries are found by default, and
# its bundled dlltool needs a real `as` to build raw-dylib import libraries.
# `toolchain-bin/` holds the two binutils programs needed for that.
#
# This script repairs the toolchain on demand, so a fresh `rustup update` does
# not break the build:
#   * replaces the bundled dlltool stub (it cannot spawn its assembler here)
#     with the working copy from toolchain-bin/ and puts `as` next to it;
#   * generates libwininet.a, which the self-contained CRT set does not ship.
set -e
HERE=$(cd "$(dirname "$0")" && pwd)
TC="${RUSTUP_HOME:-$HOME/.rustup}/toolchains/stable-x86_64-pc-windows-gnu"
SELF="$TC/lib/rustlib/x86_64-pc-windows-gnu/lib/self-contained"
BIN="$TC/lib/rustlib/x86_64-pc-windows-gnu/bin/self-contained"
export PATH="$HOME/.cargo/bin:$HERE/toolchain-bin:$BIN:$PATH"
export RUSTFLAGS="-C link-self-contained=yes -L native=$SELF"

# --- toolchain repair ------------------------------------------------------
if [ -x "$HERE/toolchain-bin/dlltool.exe" ] && [ -d "$BIN" ]; then
    if ! "$BIN/dlltool.exe" --version >/dev/null 2>&1; then
        echo "build.sh: installing working dlltool into the rust toolchain"
        cp -f "$BIN/dlltool.exe" "$BIN/dlltool.exe.broken" 2>/dev/null || true
        cp -f "$HERE/toolchain-bin/dlltool.exe" "$BIN/dlltool.exe"
        cp -f "$HERE/toolchain-bin/as.exe" "$BIN/as.exe" 2>/dev/null || true
    fi
fi

if [ ! -f "$SELF/libwininet.a" ] && [ -x "$HERE/toolchain-bin/dlltool.exe" ]; then
    echo "build.sh: generating libwininet.a"
    TMP=$(mktemp -d)
    cat > "$TMP/wininet.def" <<'DEF'
LIBRARY wininet.dll
EXPORTS
InternetSetOptionW
InternetSetOptionA
InternetOpenW
InternetOpenA
InternetCloseHandle
InternetQueryOptionW
InternetSetCookieW
DEF
    "$HERE/toolchain-bin/dlltool.exe" -d "$TMP/wininet.def" -D wininet.dll \
        -l "$SELF/libwininet.a" -m i386:x86-64 -f --64 --no-leading-underscore
    rm -rf "$TMP"
fi

exec cargo "$@"
