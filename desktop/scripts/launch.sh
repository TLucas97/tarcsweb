#!/bin/sh
set -eu

root=$(CDPATH= cd "$(dirname "$0")/../.." && pwd -P)
export TARCSWEB_ROOT="$root"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:/usr/local/bin:${PATH:-/usr/bin:/bin}"
case "${TARCSWEB_NODE:-}" in
    /*) export PATH="$(dirname "$TARCSWEB_NODE"):$PATH" ;;
esac
cd "$root"

if [ "${1:-}" != "--terminal" ] && [ -n "${WAYLAND_DISPLAY:-}${DISPLAY:-}" ] && [ -x /usr/bin/konsole ]; then
    exec /usr/bin/konsole --nofork -e /bin/sh "$root/desktop/scripts/launch.sh" --terminal
fi

if cargo build --release --locked -j 4 --manifest-path "$root/desktop/Cargo.toml" --target-dir "$root/desktop/target"; then
    # Detach so the build terminal can close while the app keeps running.
    if [ "${1:-}" = "--terminal" ]; then
        setsid -f "$root/desktop/target/release/tarcsweb-desktop" >/dev/null 2>&1 </dev/null
        exit 0
    fi
    exec "$root/desktop/target/release/tarcsweb-desktop"
fi
if [ "${1:-}" = "--terminal" ]; then
    printf '\nBuild failed. Press Enter to close.\n'
    read -r ignored || true
fi
exit 1
