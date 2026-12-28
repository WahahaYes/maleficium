#!/usr/bin/env python3
"""Regenerate the poster fixtures of the interactive papers.

Run from the repo root: python3 e2e/fixtures/gen-media.py

Provenance: every file is generated here, into interactive/figures/, with no
third-party asset, and is dedicated to the public domain under CC0 1.0.
  still.pdf  one hand-written page of flat shapes: a vector poster.
  still.png, still.webp  the frame 1 s into a 160x90 H.264 clip of ffmpeg's
             built-in `testsrc2` pattern: the same poster in a format XeTeX
             takes and in one it does not (needs ffmpeg with libx264 and
             libwebp).
Never write these through a text tool: the bytes are binary.
"""
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
FIGURES = HERE / "interactive" / "figures"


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


def frame(clip: Path, to: Path) -> None:
    """The frame 1 s into `clip` as the picture `to` names."""
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-ss", "1", "-i", str(clip), "-frames:v", "1",
         "-vf", "scale=160:90:flags=lanczos", "-fflags", "+bitexact", "-flags:v", "+bitexact", str(to)],
        check=True,
    )


def main() -> None:
    (FIGURES / "still.pdf").write_bytes(still_pdf())
    with tempfile.TemporaryDirectory() as scratch:
        clip = Path(scratch) / "clip.mp4"
        subprocess.run(
            ["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=10:duration=2",
             "-c:v", "libx264", "-preset", "veryslow", "-crf", "34", "-pix_fmt", "yuv420p",
             "-movflags", "+faststart", "-map_metadata", "-1", "-fflags", "+bitexact", "-flags:v", "+bitexact", str(clip)],
            check=True,
        )
        for name in ["still.png", "still.webp"]:
            frame(clip, FIGURES / name)


if __name__ == "__main__":
    main()
