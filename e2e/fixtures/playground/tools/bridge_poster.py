"""Draw figures/bridge-poster.png, the bridge widget's poster: its title and swatches.

Run from the repo root: python3 e2e/fixtures/playground/tools/bridge_poster.py

Drawn here with Pillow, with no third-party asset, and dedicated to the public
domain under CC0 1.0.
"""

from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

POSTER = Path(__file__).resolve().parent.parent / "figures/bridge-poster.png"
# The page's light colours, reader.css over the house theme: background, surface,
# text, then accent, link, muted, warning, error.
BACKGROUND = "#FAF3E8"
SURFACE = "#F1EFE9"
TEXT = "#1E1B24"
SWATCHES = ["#7A4A1E", "#5B2A86", "#6B6676", "#8A5A00", "#B3261E"]

image = Image.new("RGB", (672, 200), BACKGROUND)
draw = ImageDraw.Draw(image)
draw.rectangle([16, 16, 655, 71], fill=SURFACE)
draw.text((28, 44), "The page's colours", fill=TEXT, font=ImageFont.load_default(20), anchor="lm")
for i, color in enumerate(SWATCHES):
    draw.rectangle([16 + i * 130, 88, 135 + i * 130, 151], fill=color)
draw.text((16, 172), "accent, link, muted, warning, error", fill=TEXT, font=ImageFont.load_default(14), anchor="lm")
image.save(POSTER)
