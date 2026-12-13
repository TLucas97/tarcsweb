"""Run each decoder in a fresh process. The first stdout line signals a copied BGRA frame."""

import json
import os
import platform
import struct
import subprocess
import sys
import tempfile
import threading
import time
import zlib
from pathlib import Path


def screenshot(raw, path):
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))

    if len(raw) != 1920 * 1080 * 4:
        raise ValueError("incomplete BGRA screenshot")
    rgb = bytearray(1920 * 1080 * 3)
    for i in range(3):
        rgb[i::3] = raw[2 - i::4]
    rows = b"".join(b"\0" + rgb[i:i + 5760] for i in range(0, len(rgb), 5760))
    path.write_bytes(b"\x89PNG\r\n\x1a\n"
                     + chunk(b"IHDR", struct.pack(">IIBBBBB", 1920, 1080, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def run(binary, filename, env):
    clip = Path(filename)
    if not clip.is_file():
        skip = clip.with_suffix(".skip")
        reason = skip.read_text().strip() if skip.is_file() else "clip generation failed"
        return {"decoded": None, "skipped": reason}
    mode = "play" if filename == "h264.mp4" else "probe"
    with tempfile.TemporaryFile() as errors:
        start = time.perf_counter()
        process = subprocess.Popen([binary, filename, mode], stdout=subprocess.PIPE,
                                   stderr=errors, env=env)
        deadline = threading.Timer(40, process.kill)
        deadline.start()
        try:
            decoded = process.stdout.readline().strip() == b"frame"
            elapsed = (time.perf_counter() - start) * 1000
            result = {"decoded": decoded}
            lines = process.stdout.readlines()
            result["exit"] = process.wait()
        finally:
            deadline.cancel()
            process.stdout.close()
        if decoded:
            result["first_frame_ms"] = round(elapsed, 2)
            for line in lines:
                result.update(json.loads(line))
        if not decoded or result["exit"]:
            errors.seek(0)
            message = errors.read().decode(errors="replace").strip()
            result["error"] = message[-1000:] or "probe exited without diagnostics"
            if "0xc00d5212" in message:
                result["coverage"] = "unsupported without Store extensions"
        return result


def main():
    binary = Path(sys.argv[1]).resolve()
    out = Path("results")
    out.mkdir(exist_ok=True)
    env = os.environ.copy()
    report = {
        "os": platform.platform(),
        "arch": platform.machine(),
        "backend": binary.stem,
        "probe_bytes": binary.stat().st_size,
        "runtime_bytes": 0,
        "license": "System SDK and OS codecs; no redistributed codec runtime",
        "timing": "Process launch to first BGRA copy; OS file caches not flushed",
        "cpu": "100% = one core, process CPU over 72 paced frames, excluding startup",
        "sync": "PCM timestamps against paced video, simulated audio output, no device latency",
        "clips": {},
    }
    if binary.stem == "gstreamer":
        report["license"] = "GStreamer LGPL-2.1-or-later; review individual plugins and codecs"
    if len(sys.argv) == 3:
        bundle = Path(sys.argv[2]).resolve()
        root = bundle if os.name == "nt" else bundle / "Versions/1.0"
        scanner = next((root / "libexec").rglob("gst-plugin-scanner*"))
        env.update(GST_PLUGIN_SYSTEM_PATH_1_0=str(root / "lib/gstreamer-1.0"),
                   GST_PLUGIN_PATH_1_0="", GST_PLUGIN_SCANNER=str(scanner),
                   GST_REGISTRY=str(Path("registry.bin").resolve()))
        if os.name == "nt":
            env["PATH"] = str(root / "bin") + os.pathsep + env["PATH"]
        else:
            env.update(DYLD_FRAMEWORK_PATH=str(bundle.parent), DYLD_LIBRARY_PATH=str(root / "lib"))
        report.update(runtime_bytes=sum(p.stat().st_size for p in bundle.rglob("*")
                                        if p.is_file() and not p.is_symlink()),
                      runtime="GStreamer 1.26.10 full runtime, excluding SDK")
    report["added_bytes"] = report["runtime_bytes"] + report["probe_bytes"]
    frame = Path("frame.bgra")
    frame.unlink(missing_ok=True)
    plugins = Path("plugins.tsv")
    plugins.unlink(missing_ok=True)
    for filename in ("h264.mp4", "hevc.mp4", "vp9.mp4", "vp9.webm", "av1.mp4", "av1.webm"):
        result = run(binary, filename, env)
        report["clips"][filename] = result
        if plugins.is_file():
            report["registry_licenses"] = dict(sorted(
                line.split("\t", 1) for line in plugins.read_text(encoding="utf-8").splitlines()))
        print(binary.stem, filename, result, flush=True)
        (out / f"{binary.stem}.json").write_text(json.dumps(report, indent=2))
        if filename == "h264.mp4" and frame.is_file():
            screenshot(frame.read_bytes(), out / f"{binary.stem}.png")
    baseline = report["clips"]["h264.mp4"]
    return int(not (baseline["decoded"] and baseline["exit"] == 0
                    and baseline.get("frames") == 72 and "seek_ms" in baseline and frame.is_file()))


if __name__ == "__main__":
    sys.exit(main())
