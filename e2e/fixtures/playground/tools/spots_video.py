"""Make examples/widgets/video/spots.mp4 and spots.jpg, a still from 5 s in.

Run from the repo root: python3 e2e/fixtures/playground/tools/spots_video.py
Needs NumPy, Pillow and ffmpeg.

A Gray-Scott reaction-diffusion simulation, in which spots grow and divide until
they fill the plane. Made here with no third-party asset, and dedicated to the
public domain under CC0 1.0.
"""

import subprocess
from pathlib import Path

import numpy as np
from PIL import Image

OUT = Path(__file__).resolve().parents[4] / "examples/widgets/video"
WIDTH, HEIGHT, SCALE = 320, 180, 3
FPS, FRAMES, STEPS_PER_FRAME = 25, 225, 50
FEED, KILL, DIFFUSE_U, DIFFUSE_V = 0.0367, 0.0649, 0.16, 0.08
SEEDS = [(52.3, 47.6), (127.7, 131.2), (150.4, 39.3), (214.2, 96.7), (267.6, 38.2), (283.8, 139.6), (44.6, 135.7)]
# The colours V goes through, from none to the most.
RAMP = np.array([[16, 24, 48], [32, 84, 140], [92, 178, 190], [246, 238, 210]], dtype=np.float32)


def laplacian(a: np.ndarray) -> np.ndarray:
    return np.roll(a, 1, 0) + np.roll(a, -1, 0) + np.roll(a, 1, 1) + np.roll(a, -1, 1) - 4 * a


def picture(v: np.ndarray) -> Image.Image:
    at = np.clip(v / 0.36, 0, 1) * (len(RAMP) - 1)
    low = np.minimum(at.astype(int), len(RAMP) - 2)
    part = (at - low)[..., None]
    pixels = RAMP[low] * (1 - part) + RAMP[low + 1] * part
    small = Image.fromarray(pixels.astype(np.uint8))
    return small.resize((WIDTH * SCALE, HEIGHT * SCALE), Image.Resampling.BICUBIC)


u = np.ones((HEIGHT, WIDTH), dtype=np.float32)
v = np.zeros_like(u)
rows, columns = np.mgrid[:HEIGHT, :WIDTH]
for x, y in SEEDS:
    seed = (columns - x) ** 2 + (rows - y) ** 2 < 20
    u[seed], v[seed] = 0.5, 0.25

ffmpeg = subprocess.Popen(
    ["ffmpeg", "-loglevel", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgb24"]
    + ["-s", f"{WIDTH * SCALE}x{HEIGHT * SCALE}", "-r", str(FPS), "-i", "-"]
    + ["-c:v", "libx264", "-preset", "veryslow", "-crf", "30", "-g", str(FPS)]
    + ["-pix_fmt", "yuv420p", "-movflags", "+faststart", str(OUT / "spots.mp4")],
    stdin=subprocess.PIPE,
)
for frame in range(FRAMES):
    image = picture(v)
    ffmpeg.stdin.write(image.tobytes())
    if frame == 125:
        image.save(OUT / "spots.jpg", quality=85)
    for _ in range(STEPS_PER_FRAME):
        reaction = u * v * v
        u += DIFFUSE_U * laplacian(u) - reaction + FEED * (1 - u)
        v += DIFFUSE_V * laplacian(v) + reaction - (FEED + KILL) * v
ffmpeg.stdin.close()
if ffmpeg.wait():
    raise SystemExit("ffmpeg failed")
