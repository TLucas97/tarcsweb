#!/usr/bin/env bash
set -euo pipefail

desktop=$(cd -- "$(dirname -- "$0")/.." && pwd)
output=$(realpath -m -- "${1:?Usage: shot.sh desktop/shots/name.png}")
case "$output" in
    "$desktop"/shots/*.png) ;;
    *) echo "Save captures under desktop/shots/" >&2; exit 2 ;;
esac
binary="${SHOT_BINARY:-$desktop/target/release/tarcsweb-desktop}"
test -x "$binary"
mkdir -p -- "$desktop/shots" "$HOME/.cache"
runtime=$(mktemp -d "$HOME/.cache/tarcsweb-shot.XXXXXX")
trap 'rm -rf -- "$runtime"' EXIT
printf '<busconfig><type>session</type><listen>unix:dir=%s</listen><policy context="default"><allow send_destination="*"/><allow receive_sender="*"/><allow own="*"/></policy></busconfig>\n' "$runtime" > "$runtime/bus.conf"

env -u DISPLAY -u WAYLAND_DISPLAY -u WAYLAND_SOCKET -u DBUS_SESSION_BUS_ADDRESS \
    XDG_RUNTIME_DIR="$runtime" XDG_CONFIG_HOME="$runtime/config" \
    XDG_DATA_HOME="$runtime/data" XDG_SESSION_TYPE=wayland QT_QPA_PLATFORM=wayland \
    dbus-run-session --config-file="$runtime/bus.conf" -- bash -s -- "$binary" "$output" <<'SESSION'
set -euo pipefail
binary=$1
output=$2
socket=tarcsweb-shot
export SHOT_WIDTH="${SHOT_WIDTH:-1440}" SHOT_HEIGHT="${SHOT_HEIGHT:-900}"
if [[ ! "$SHOT_WIDTH" =~ ^[1-9][0-9]{0,3}$ || ! "$SHOT_HEIGHT" =~ ^[1-9][0-9]{0,3}$ ]]; then
    echo "SHOT_WIDTH and SHOT_HEIGHT must be positive pixel dimensions" >&2
    exit 2
fi
mkdir -p "$XDG_DATA_HOME/applications"
python_exe=$(readlink -f "$(command -v python)")
printf '[Desktop Entry]\nType=Application\nName=Isolated capture\nExec=%s\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n' "$python_exe" \
    > "$XDG_DATA_HOME/applications/tarcsweb-shot.desktop"
kwin_wayland --virtual --no-lockscreen --no-global-shortcuts --no-kactivities \
    --width "$SHOT_WIDTH" --height "$SHOT_HEIGHT" --socket "$socket" >"$XDG_RUNTIME_DIR/kwin.log" 2>&1 &
compositor=$!
app=
cleanup() {
    local status=$?
    if ((status != 0)); then
        tail -30 "$XDG_RUNTIME_DIR/app.log" "$XDG_RUNTIME_DIR/kwin.log" 2>/dev/null || true
    fi
    if [[ -n "$app" ]]; then kill "$app" 2>/dev/null || true; wait "$app" 2>/dev/null || true; fi
    kill "$compositor" 2>/dev/null || true
    wait "$compositor" 2>/dev/null || true
}
trap cleanup EXIT
for ((attempt=0; attempt<100; attempt++)); do
    if [[ -S "$XDG_RUNTIME_DIR/$socket" ]] &&
        busctl --address="$DBUS_SESSION_BUS_ADDRESS" --no-pager status org.kde.KWin >/dev/null 2>&1; then
        break
    fi
    kill -0 "$compositor" 2>/dev/null || break
    sleep .1
done
if [[ ! -S "$XDG_RUNTIME_DIR/$socket" ]] ||
    ! busctl --address="$DBUS_SESSION_BUS_ADDRESS" --no-pager status org.kde.KWin >/dev/null 2>&1; then
    tail -30 "$XDG_RUNTIME_DIR/kwin.log" >&2
    exit 1
fi
export WAYLAND_DISPLAY="$socket"
if [[ -n ${SHOT_PREFERENCES:-} ]]; then
    mkdir -p "$XDG_CONFIG_HOME/tarcsweb"
    cp -- "$SHOT_PREFERENCES" "$XDG_CONFIG_HOME/tarcsweb/desktop-preferences.json"
fi
if [[ ${SHOT_FILM:-0} == 1 && ${SHOT_FILM_PASSIVE:-0} != 1 ]]; then
    export TARCSWEB_GPUI_CAPTURE_TRIGGER="$XDG_RUNTIME_DIR/trigger"
else
    unset TARCSWEB_GPUI_CAPTURE_TRIGGER
fi
# SHOT_WS_URL, SHOT_SESSION, SHOT_THEME and SHOT_WAIT pick what the isolated app shows.
launch_app() {
    env -u TARCSWEB_GPUI_SESSION \
        TARCSWEB_WS_URL="${SHOT_WS_URL:-ws://127.0.0.1:1/ws}" TARCSWEB_GPUI_SIZE="${SHOT_WIDTH}x${SHOT_HEIGHT}" \
        ${SHOT_SESSION:+TARCSWEB_GPUI_SESSION="$SHOT_SESSION"} ${SHOT_THEME:+TARCSWEB_GPUI_THEME="$SHOT_THEME"} \
        "$binary" >"$XDG_RUNTIME_DIR/app.log" 2>&1 &
    app=$!
}
if [[ ${SHOT_STRESS:-0} == 1 ]]; then
    IFS=, read -r -a scenarios <<< "${TARCSWEB_STRESS:?Set TARCSWEB_STRESS for an isolated stress run}"
    for scenario in "${scenarios[@]}"; do
        TARCSWEB_STRESS="$scenario" launch_app
        wait "$app"
        app=
        cat "$XDG_RUNTIME_DIR/app.log"
    done
    exit 0
fi
unset TARCSWEB_STRESS
launch_app
sleep "${SHOT_WAIT:-3}"
if ! kill -0 "$app" 2>/dev/null; then
    tail -30 "$XDG_RUNTIME_DIR/app.log" >&2
    exit 1
fi

"$python_exe" - "$output" "$compositor" <<'PYTHON'
import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from gi.repository import Gio, GLib

geometry = (int(os.environ["SHOT_WIDTH"]), int(os.environ["SHOT_HEIGHT"]))
bus = Gio.bus_get_sync(Gio.BusType.SESSION)
owner = bus.call_sync(
    "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus",
    "GetConnectionUnixProcessID", GLib.Variant("(s)", ("org.kde.KWin",)),
    None, Gio.DBusCallFlags.NO_AUTO_START, 3000, None,
).unpack()[0]
if owner != int(sys.argv[2]):
    raise SystemExit("Capture service does not belong to the nested compositor")
def capture(raw):
    raw.seek(0)
    raw.truncate()
    fds = Gio.UnixFDList.new()
    index = fds.append(raw.fileno())
    result, _ = bus.call_with_unix_fd_list_sync(
        "org.kde.KWin", "/org/kde/KWin/ScreenShot2", "org.kde.KWin.ScreenShot2",
        "CaptureArea", GLib.Variant("(iiuua{sv}h)", (0, 0, *geometry, {}, index)),
        None, Gio.DBusCallFlags.NO_AUTO_START, 5000, fds, None,
    )
    meta = result.unpack()[0]
    width, height, stride = (meta[key] for key in ("width", "height", "stride"))
    pixel_format = {4: "bgra", 5: "bgra", 6: "bgra", 16: "rgba", 17: "rgba", 18: "rgba"}[meta["format"]]
    if (width, height) != geometry or stride != width * 4:
        raise SystemExit("Unexpected nested output geometry")
    expected = stride * height
    deadline = time.monotonic() + .25
    while os.fstat(raw.fileno()).st_size < expected and time.monotonic() < deadline:
        time.sleep(.001)
    pixels = os.pread(raw.fileno(), expected, 0)
    if len(pixels) != expected:
        raise SystemExit("Incomplete nested output")
    return pixels, pixel_format

def baseline(raw):
    for _ in range(60):
        pixels, pixel_format = capture(raw)
        sample = range(0, len(pixels), 2092)
        if sum(pixels[pos:pos + 3] != b"\0\0\0" for pos in sample) > len(sample) * 0.8:
            return pixels, pixel_format
        time.sleep(.05)
    raise SystemExit("The app did not fill the nested output")

output = Path(sys.argv[1])
trigger_path = os.environ.get("TARCSWEB_GPUI_CAPTURE_TRIGGER")
with tempfile.TemporaryFile(dir=os.environ["XDG_RUNTIME_DIR"]) as raw:
    if os.environ.get("SHOT_FILM") == "1":
        from math import ceil
        from PIL import Image, ImageDraw

        duration = float(os.environ.get("SHOT_FILM_DURATION", "0.4"))
        if not 0 < duration <= 10:
            raise SystemExit("SHOT_FILM_DURATION must be between 0 and 10 seconds")
        count = ceil(duration * 60) + 1
        trigger = Path(trigger_path) if trigger_path else None
        if trigger:
            deadline = time.monotonic() + 8
            while not trigger.with_suffix(".ready").exists():
                if time.monotonic() >= deadline:
                    raise SystemExit("The capture action did not become ready")
                time.sleep(.025)
            views = os.environ.get("TARCSWEB_GPUI_OPEN", os.environ.get("SHOT_VIEW", "")).split(",")
            if {"dock:sidebar:collapse", "dock:rail:expand"}.intersection(map(str.strip, views)):
                time.sleep(.5)
        sheet = Image.new("RGB", (5 * 240, ceil((count + 1) / 5) * 168), "#252525")
        labels = ImageDraw.Draw(sheet)

        def save(frame, pixels, pixel_format, offset):
            rgb = Image.frombytes("RGBA", geometry, pixels, "raw", pixel_format.upper()).convert("RGB")
            rgb.save(output.with_name(f"{output.stem}-f{frame:03}.png"))
            x, y = frame % 5 * 240, frame // 5 * 168
            rgb.thumbnail((240, 150), Image.Resampling.LANCZOS)
            sheet.paste(rgb, (x, y))
            labels.text((x + 4, y + 151), f"{frame:03} · {offset} ms" if frame else "000 · before")

        save(0, *baseline(raw), 0)
        with tempfile.TemporaryFile(dir=os.environ["XDG_RUNTIME_DIR"]) as film:
            metadata = []
            start = time.monotonic()
            if trigger:
                trigger.touch()
            for frame in range(1, count + 1):
                time.sleep(max(0, start + (frame - 1) / 60 - time.monotonic()))
                pixels, pixel_format = capture(raw)
                metadata.append((len(pixels), pixel_format, round(1000 * (time.monotonic() - start))))
                film.write(pixels)
            film.seek(0)
            for frame, (length, pixel_format, offset) in enumerate(metadata, 1):
                save(frame, film.read(length), pixel_format, offset)
        sheet.save(output.with_name(f"{output.stem}-contact.png"))
        output.with_name(f"{output.stem}-frames.tsv").write_text(
            "frame\telapsed_ms\n000\t\n" +
            "".join(f"{frame:03}\t{offset}\n" for frame, (_, _, offset) in enumerate(metadata, 1))
        )
        print(f"Captured {count + 1} frames through {offset} ms")
        print("Frame times in ms:", ", ".join(str(record[2]) for record in metadata))
        sys.exit(0)

    pixels, pixel_format = baseline(raw)
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "rawvideo", "-pixel_format", pixel_format,
         "-video_size", f"{geometry[0]}x{geometry[1]}", "-i", "-", "-frames:v", "1", sys.argv[1]],
        input=pixels, check=True,
    )
PYTHON
SESSION
