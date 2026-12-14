import argparse
import base64
import re
from pathlib import Path


BEGIN = re.compile(
    r"=====(SMOKE_JSON|SCREENSHOT_JPEG_BASE64|TOAST_JPEG_BASE64|VIDEO_JSON|FRAME_JPEG_BASE64)_BEGIN"
    r"(?: name=([A-Za-z0-9][A-Za-z0-9_.-]*))?====="
)
SMOKE_FILES = {
    "SMOKE_JSON": "smoke.json",
    "SCREENSHOT_JPEG_BASE64": "screenshot.jpg",
    "TOAST_JPEG_BASE64": "toast.jpg",
}


def extract(log, out_dir):
    blocks = {}
    count = 0
    for line in log:
        fields = line.rstrip("\n").split("\t", 2)
        if len(fields) != 3:
            continue
        job, step, entry = fields
        _, separator, message = entry.partition(" ")
        if not separator:
            continue

        key = job, step
        begin = BEGIN.fullmatch(message)
        if begin:
            kind, name = begin.groups()
            blocks.pop(key, None)
            if kind in SMOKE_FILES:
                name = SMOKE_FILES[kind]
            elif kind == "FRAME_JPEG_BASE64" and name:
                name = Path(name).with_suffix(".jpg").name
            if name:
                blocks[key] = kind, name, []
            continue

        if key not in blocks:
            continue
        kind, name, payload = blocks[key]
        if message != f"====={kind}_END=====":
            payload.append(message)
            continue

        os_name = re.search(r"\b(windows|macos|ubuntu|linux)\b", job.lower())
        prefix = os_name[0] if os_name else re.sub(r"[^a-z0-9]+", "-", job.lower()).strip("-")
        data = (base64.b64decode("".join(payload), validate=True)
                if kind.endswith("_BASE64") else "\n".join(payload).encode("utf-8"))
        (out_dir / f"{prefix}-{name}").write_bytes(data)
        del blocks[key]
        count += 1
    return count


def main():
    parser = argparse.ArgumentParser(description="Extract GPUI diagnostics from a gh run view --log dump.")
    parser.add_argument("log_file", type=Path)
    parser.add_argument("out_dir", type=Path)
    args = parser.parse_args()
    args.out_dir.mkdir(parents=True, exist_ok=True)
    with args.log_file.open(encoding="utf-8") as log:
        if not extract(log, args.out_dir):
            parser.exit(1, "No complete diagnostic blocks found.\n")


if __name__ == "__main__":
    main()
