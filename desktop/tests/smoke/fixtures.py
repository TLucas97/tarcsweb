import argparse
import json
import subprocess
import sys
from pathlib import Path


def make_pdf(path):
    content = (
        b"0.14 0.30 0.66 rg 0 285 360 95 re f\n"
        b"1 1 1 rg BT /F1 25 Tf 32 325 Td (PDFium smoke) Tj ET\n"
        b"0.16 0.20 0.28 rg BT /F1 14 Tf 32 240 Td (Native PDF rendering) Tj ET\n"
        b"0.32 0.57 0.87 rg 32 160 72 52 re f\n"
        b"0.31 0.68 0.54 rg 120 160 72 52 re f\n"
    )
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 360 380] "
        b"/Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        f"<< /Length {len(content)} >>\nstream\n".encode() + content + b"endstream",
    ]
    pdf = bytearray(b"%PDF-1.4\n")
    offsets = []
    for index, obj in enumerate(objects, 1):
        offsets.append(len(pdf))
        pdf.extend(f"{index} 0 obj\n".encode() + obj + b"\nendobj\n")
    xref = len(pdf)
    pdf.extend(f"xref\n0 {len(objects) + 1}\n0000000000 65535 f \n".encode())
    for offset in offsets:
        pdf.extend(f"{offset:010} 00000 n \n".encode())
    pdf.extend(f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode())
    path.write_bytes(pdf)


def validate(directory):
    report = json.loads((directory / "smoke.json").read_text())
    for key in ("pdf_pages_rendered", "video_frames_presented"):
        if type(report[key]) is not int or report[key] < 1:
            raise SystemExit(f"{key} failed: {report[key]}")
    if report["window_opened"] is not True or report["video_backend"] in ("", "none"):
        raise SystemExit(f"Window or video backend failed: {report}")
    for key in ("tray", "hotkeys", "notifications", "single_instance"):
        if report.get(key) != {"Ok": None}:
            raise SystemExit(f"{key} failed: {report.get(key)}")
    if (directory / "screenshot.png").stat().st_size == 0:
        raise SystemExit("Empty screenshot")
    toast = directory / "toast.jpg"
    if sys.platform == "win32" and toast.exists() and toast.stat().st_size == 0:
        raise SystemExit("Empty toast screenshot")
    print(json.dumps(report))


parser = argparse.ArgumentParser()
parser.add_argument("directory", type=Path)
parser.add_argument("--check", action="store_true")
args = parser.parse_args()
if args.check:
    validate(args.directory)
else:
    args.directory.mkdir(parents=True, exist_ok=True)
    make_pdf(args.directory / "sample.pdf")
    subprocess.run(
        [
            "ffmpeg", "-v", "error", "-y", "-f", "lavfi",
            "-i", "testsrc2=size=480x270:rate=24", "-an", "-t", "6",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart",
            str(args.directory / "sample.mp4"),
        ],
        check=True,
    )
