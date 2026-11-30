#!/usr/bin/env python3
"""Downloads the video engine (AndroidX Media3 ExoPlayer, open source, Apache 2.0) and the small
libraries it needs into android/libs/ for build-apk.sh.

  python3 android/fetch-libs.py          download whatever android/libs.lock lists (checks SHA-256)
  python3 android/fetch-libs.py --resolve   work out the full list again from Maven and rewrite the lock

Only Google's Maven and Maven Central are contacted; nothing about the user is sent.
"""
import hashlib
import os
import sys
import urllib.request
import xml.etree.ElementTree as ET

ROOTS = [
    ("androidx.media3", "media3-exoplayer", "1.5.1"),
    ("androidx.media3", "media3-exoplayer-hls", "1.5.1"),
    ("androidx.media3", "media3-exoplayer-dash", "1.5.1"),
    ("androidx.media3", "media3-exoplayer-rtsp", "1.5.1"),
    ("androidx.media3", "media3-exoplayer-smoothstreaming", "1.5.1"),
    # Software sound decoders (AC3, E-AC3, DTS, TrueHD, MP3, AAC...) for TVs whose chips lack them,
    # like the original's libffmpegJNI.so. Prebuilt by the Jellyfin project (open source).
    ("org.jellyfin.media3", "media3-ffmpeg-decoder", "1.5.0+1"),
]
REPOS = ["https://dl.google.com/android/maven2", "https://repo1.maven.org/maven2"]
HERE = os.path.dirname(os.path.abspath(__file__))
LIBS = os.path.join(HERE, "libs")
LOCK = os.path.join(HERE, "libs.lock")
NS = "{http://maven.apache.org/POM/4.0.0}"


def get(path):
    last = None
    for repo in REPOS:
        try:
            with urllib.request.urlopen(f"{repo}/{path}", timeout=60) as r:
                return r.read(), repo
        except Exception as e:  # try the next repository
            last = e
    raise RuntimeError(f"could not download {path}: {last}")


def gpath(g, a, v, ext):
    return f"{g.replace('.', '/')}/{a}/{v}/{a}-{v}.{ext}"


def vkey(v):
    out = []
    for part in v.replace("-", ".").split("."):
        out.append((0, int(part)) if part.isdigit() else (1, part))
    return out


def deps(g, a, v):
    pom = ET.fromstring(get(gpath(g, a, v, "pom"))[0])
    pack = (pom.findtext(f"{NS}packaging") or "jar").strip()
    found = []
    for d in pom.findall(f"{NS}dependencies/{NS}dependency"):
        scope = (d.findtext(f"{NS}scope") or "compile").strip()
        if scope not in ("compile", "runtime") or (d.findtext(f"{NS}optional") or "").strip() == "true":
            continue
        dv = (d.findtext(f"{NS}version") or "").strip().strip("[]")
        if not dv or "$" in dv:
            continue
        found.append((d.findtext(f"{NS}groupId").strip(), d.findtext(f"{NS}artifactId").strip(), dv))
    return pack, found


def resolve():
    best = {}
    todo = list(ROOTS)
    while todo:
        g, a, v = todo.pop()
        cur = best.get((g, a))
        if cur and vkey(cur[0]) >= vkey(v):
            continue
        pack, ds = deps(g, a, v)
        best[(g, a)] = (v, pack)
        todo.extend(ds)
    lines = []
    for (g, a), (v, pack) in sorted(best.items()):
        ext = "aar" if pack == "aar" else "jar"
        if ext == "jar" and a == "listenablefuture" and v.startswith("9999"):
            continue  # empty placeholder artifact
        data, _ = get(gpath(g, a, v, ext))
        lines.append(f"{g}:{a}:{v}:{ext} {hashlib.sha256(data).hexdigest()}")
    with open(LOCK, "w") as f:
        f.write("# Video engine libraries for build-apk.sh (python3 android/fetch-libs.py --resolve rewrites this)\n")
        f.write("\n".join(lines) + "\n")


def fetch():
    os.makedirs(LIBS, exist_ok=True)
    for line in open(LOCK):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        coord, sha = line.split()
        g, a, v, ext = coord.split(":")
        dest = os.path.join(LIBS, f"{a}-{v}.{ext}")
        if os.path.exists(dest) and hashlib.sha256(open(dest, "rb").read()).hexdigest() == sha:
            continue
        data, _ = get(gpath(g, a, v, ext))
        if hashlib.sha256(data).hexdigest() != sha:
            sys.exit(f"checksum mismatch for {coord}")
        with open(dest, "wb") as f:
            f.write(data)
        print("fetched", coord)


if __name__ == "__main__":
    if "--resolve" in sys.argv:
        resolve()
    fetch()
