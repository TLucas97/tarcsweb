"""Stage a private GStreamer runtime and build the standalone appsink probe on disposable CI hosts."""

import hashlib
import os
import shutil
import subprocess
import sys
from pathlib import Path

VERSION = "1.26.10"
source = Path(__file__).resolve().parents[1] / "src/media/video/probe/gstreamer.cpp"


def package(name, digest):
    file = Path(name).name
    subprocess.run(["curl", "-fSL", "--retry", "3", "-o", file,
                    "https://gstreamer.freedesktop.org/data/pkg/" + name], check=True)
    with open(file, "rb") as data:
        if hashlib.file_digest(data, "sha256").hexdigest() != digest:
            raise ValueError("unexpected SHA-256 for " + file)
    return str(Path(file).resolve())


def windows():
    def extract(kind, digest):
        path = f"windows/{VERSION}/msvc/gstreamer-1.0-{kind}msvc-x86_64-{VERSION}.msi"
        dest = Path("extract-" + kind).resolve()
        subprocess.run(["msiexec", "/a", package(path, digest), "/qn", "TARGETDIR=" + str(dest)],
                       check=True)
        return dest

    runtime = extract("", "a863bf3faa49e9f33bd3cc42967b473482d4dc98655ed95cba1ac59f26fb0cfb")
    devel = extract("devel-", "8487a115fea3b0b0b4c55a9a413ad1adab0fe78f6681feedc60858a48613a121")
    prefix = next(runtime.rglob("gstreamer-1.0-0.dll")).parent.parent
    for directory in ["bin", "lib", "libexec", "share"]:
        if (prefix / directory).exists():
            shutil.copytree(prefix / directory, Path("runtime") / directory)
    lib = next(devel.rglob("gstapp-1.0.lib")).parent
    include = lib.parent / "include"
    subprocess.run(["cl", "/std:c++17", "/EHsc", "/O2", str(source), "/Fe:gstreamer.exe",
                    "/I" + str(include / "gstreamer-1.0"), "/I" + str(include / "glib-2.0"),
                    "/I" + str(lib / "glib-2.0/include"), "/link", "/LIBPATH:" + str(lib),
                    "gstapp-1.0.lib", "gstreamer-1.0.lib", "gobject-2.0.lib", "glib-2.0.lib"],
                   check=True)


def macos():
    def install(kind, digest):
        path = f"osx/{VERSION}/gstreamer-1.0-{kind}{VERSION}-universal.pkg"
        subprocess.run(["sudo", "installer", "-pkg", package(path, digest), "-target", "/"],
                       check=True)

    framework = Path("/Library/Frameworks/GStreamer.framework")
    if framework.exists():
        raise RuntimeError("requires a clean runner without system GStreamer.framework")
    install("", "48898f1969dc79f8d0523a717215e30d7fd5cb58640a810a824410c684353abc")
    subprocess.run(["ditto", str(framework), "GStreamer.framework"], check=True)
    install("devel-", "fee92b27b495b74117a215067cb4df8520fefd016acecaba305b548720f0837d")
    root = framework / "Versions/1.0"
    subprocess.run(["clang++", "-std=c++17", "-O2", str(source), "-o", "gstreamer",
                    "-I" + str(root / "include/gstreamer-1.0"), "-I" + str(root / "include/glib-2.0"),
                    "-I" + str(root / "lib/glib-2.0/include"), "-L" + str(root / "lib"),
                    "-lgstapp-1.0", "-lgstreamer-1.0", "-lgobject-2.0", "-lglib-2.0"], check=True)
    # An accidental link back to the build SDK must fail on the runner.
    subprocess.run(["sudo", "mv", str(framework), "build-sdk"], check=True)


if __name__ == "__main__":
    if not os.environ.get("GITHUB_ACTIONS"):
        sys.exit("Use a disposable Actions runner")
    if sys.platform == "win32":
        windows()
    elif sys.platform == "darwin":
        macos()
