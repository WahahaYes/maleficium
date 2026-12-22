#!/usr/bin/env python3
"""Regenerate the model, video and poster fixtures of the interactive and playground papers.

Run from the repo root: python3 e2e/fixtures/gen-media.py

Provenance: every file is generated here, with no third-party asset, and is
dedicated to the public domain under CC0 1.0.
  models/mesh.glb  a 24-vertex colored cube as binary glTF 2.0 (about 2 KB),
                   written with the standard library only.
  media/clip.mp4   a 2 s, 160x90 H.264 test pattern from ffmpeg's built-in
                   `testsrc2` generator (needs ffmpeg with libx264).
  playground/figures/clip.png  frame 1 s into clip.mp4, scaled to 640x360: the
                   video's poster, a picture of the real clip.
  interactive/figures/still.pdf   one hand-written page of flat shapes: a
                   vector poster.
  interactive/figures/still.png, still.webp  frame 1 s into clip.mp4, 160x90:
                   the same poster in a format XeTeX takes and in one it does
                   not (needs ffmpeg with libwebp).
Never write these through a text tool: the bytes are binary.
"""
import json
import struct
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
TARGETS = [HERE / "interactive", HERE / "playground"]

# One quad per face: (outward normal, color); the quad's corners follow from the normal.
FACES = [
    ((1, 0, 0), (0.85, 0.25, 0.25)),
    ((-1, 0, 0), (0.25, 0.65, 0.85)),
    ((0, 1, 0), (0.30, 0.75, 0.35)),
    ((0, -1, 0), (0.90, 0.75, 0.25)),
    ((0, 0, 1), (0.60, 0.35, 0.85)),
    ((0, 0, -1), (0.95, 0.55, 0.20)),
]


def cube() -> bytes:
    pos, nor, col, idx = [], [], [], []
    for n, c in FACES:
        axis = [i for i in range(3) if n[i] != 0][0]
        u, v = [i for i in range(3) if i != axis]
        base = len(pos) // 3
        for du, dv in ((-1, -1), (1, -1), (1, 1), (-1, 1)):
            p = [0.0, 0.0, 0.0]
            p[axis] = 0.5 * n[axis]
            p[u] = 0.5 * du
            p[v] = 0.5 * dv
            pos += p
            nor += [float(x) for x in n]
            col += list(c)
        # Counter-clockwise seen from outside: flip the winding on negative faces.
        order = (0, 1, 2, 0, 2, 3)
        if (n[axis] > 0) != (axis != 1):
            order = (0, 2, 1, 0, 3, 2)
        idx += [base + i for i in order]
    pb = struct.pack(f"<{len(pos)}f", *pos)
    nb = struct.pack(f"<{len(nor)}f", *nor)
    cb = struct.pack(f"<{len(col)}f", *col)
    ib = struct.pack(f"<{len(idx)}H", *idx)
    blob = pb + nb + cb + ib
    n = len(pos) // 3
    doc = {
        "asset": {"version": "2.0", "generator": "maleficium e2e gen-media.py"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "COLOR_0": 2}, "indices": 3, "material": 0}]}],
        "materials": [{"pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.8}}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": n, "type": "VEC3", "min": [-0.5] * 3, "max": [0.5] * 3},
            {"bufferView": 1, "componentType": 5126, "count": n, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5126, "count": n, "type": "VEC3"},
            {"bufferView": 3, "componentType": 5123, "count": len(idx), "type": "SCALAR"},
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": len(pb), "target": 34962},
            {"buffer": 0, "byteOffset": len(pb), "byteLength": len(nb), "target": 34962},
            {"buffer": 0, "byteOffset": len(pb) + len(nb), "byteLength": len(cb), "target": 34962},
            {"buffer": 0, "byteOffset": len(pb) + len(nb) + len(cb), "byteLength": len(ib), "target": 34963},
        ],
        "buffers": [{"byteLength": len(blob)}],
    }
    js = json.dumps(doc, separators=(",", ":")).encode()
    js += b" " * (-len(js) % 4)
    blob += b"\x00" * (-len(blob) % 4)
    total = 12 + 8 + len(js) + 8 + len(blob)
    return (
        struct.pack("<4sII", b"glTF", 2, total)
        + struct.pack("<I4s", len(js), b"JSON")
        + js
        + struct.pack("<I4s", len(blob), b"BIN\x00")
        + blob
    )


def still_pdf() -> bytes:
    page = b"0.94 0.93 0.91 rg 0 0 160 90 re f 0.36 0.16 0.53 rg 20 20 30 50 re f 0.17 0.47 0.84 rg 90 15 m 140 15 l 115 75 l h f"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 160 90] /Contents 4 0 R /Resources << >> >>",
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(page), page),
    ]
    out, offsets = b"%PDF-1.4\n", []
    for i, o in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (i, o)
    size = len(objects) + 1
    table = b"".join(b"%010d 00000 n \n" % o for o in offsets)
    return out + b"xref\n0 %d\n0000000000 65535 f \n%strailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (
        size, table, size, len(out))


def frame(clip: Path, width: int, height: int, to: Path) -> None:
    """The frame 1 s into `clip`, scaled, as the picture `to` names."""
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-ss", "1", "-i", str(clip), "-frames:v", "1",
         "-vf", f"scale={width}:{height}:flags=lanczos", "-fflags", "+bitexact", "-flags:v", "+bitexact", str(to)],
        check=True,
    )


def main() -> None:
    glb = cube()
    for t in TARGETS:
        (t / "models").mkdir(exist_ok=True)
        (t / "models" / "mesh.glb").write_bytes(glb)
    clip = TARGETS[0] / "media" / "clip.mp4"
    clip.parent.mkdir(exist_ok=True)
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=10:duration=2",
         "-c:v", "libx264", "-preset", "veryslow", "-crf", "34", "-pix_fmt", "yuv420p",
         "-movflags", "+faststart", "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", str(clip)],
        check=True,
    )
    figures = TARGETS[0] / "figures"
    (figures / "still.pdf").write_bytes(still_pdf())
    for name in ["still.png", "still.webp"]:
        frame(clip, 160, 90, figures / name)
    for t in TARGETS[1:]:
        (t / "media").mkdir(exist_ok=True)
        (t / "media" / "clip.mp4").write_bytes(clip.read_bytes())
        (t / "figures").mkdir(exist_ok=True)
        frame(clip, 640, 360, t / "figures" / "clip.png")


if __name__ == "__main__":
    main()
