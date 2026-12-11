#!/usr/bin/env python3
"""Contact sheet of every preview scene: python3 sheet.py <out-dir> <sheet.png>

Each scene is one interaction checked against the Oriel study (hover peeks,
click cards, right-click menus, settings, search, Alt+Tab, start-up). Frames
named warm-* are throwaway frames that start animations and are skipped.
"""
import os
import sys

from PIL import Image, ImageDraw

src, dst = sys.argv[1], sys.argv[2]
names = sorted(f for f in os.listdir(src) if f.endswith(".png") and "warm-" not in f)
thumbs = []
for n in names:
    im = Image.open(os.path.join(src, n)).convert("RGB")
    im.thumbnail((640, 400))
    thumbs.append((n[:-4], im))
cols = 3
w, h = 640, 420
sheet = Image.new("RGB", (cols * w, ((len(thumbs) + cols - 1) // cols) * h), (18, 18, 22))
d = ImageDraw.Draw(sheet)
for i, (n, im) in enumerate(thumbs):
    x, y = (i % cols) * w, (i // cols) * h
    sheet.paste(im, (x, y + 20))
    d.text((x + 6, y + 4), n, fill=(255, 220, 120))
sheet.save(dst)
print(f"{len(thumbs)} scenes -> {dst}")
