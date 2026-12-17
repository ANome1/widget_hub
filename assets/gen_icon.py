"""Icône de widget-hub : la liste du hub, trois lignes de widget. Chaque ligne a sa
case de statut, comme les cases des widgets ; celle du haut est corail : une mise à
jour attend.

    python assets/gen_icon.py assets/icon.ico
"""
import struct
import sys
from pathlib import Path

VIOLET = (123, 108, 246)
CORAL = (255, 122, 122)
# (case de statut, barre de texte) par ligne : (couleur, opacité de la case, longueur de la barre)
ROWS = [(CORAL, 1.0, 13.0), (VIOLET, 1.0, 10.0), (VIOLET, 0.45, 12.0)]
CELL, GAP, BAR_H, BAR_GAP = 8.0, 2.5, 4.0, 2.5
START_X = (32 - (CELL + BAR_GAP + 13.0)) / 2
START_Y = (32 - (3 * CELL + 2 * GAP)) / 2


def coverage(px, py, x0, y0, x1, y1, r):
    cx = min(max(px, x0 + r), x1 - r)
    cy = min(max(py, y0 + r), y1 - r)
    d = ((px - cx) ** 2 + (py - cy) ** 2) ** 0.5
    return max(0.0, min(1.0, r - d + 0.5))


def render(size):
    s = size / 32.0
    pixels = []
    for y in range(size):
        row = []
        for x in range(size):
            px, py = x + 0.5, y + 0.5
            color, alpha = (0, 0, 0), 0.0
            for i, (cell_color, cell_alpha, bar) in enumerate(ROWS):
                y0 = START_Y + i * (CELL + GAP)
                c = coverage(px, py, START_X * s, y0 * s, (START_X + CELL) * s, (y0 + CELL) * s, 2.2 * s)
                if c > 0:
                    color, alpha = cell_color, c * cell_alpha
                bx = START_X + CELL + BAR_GAP
                by = y0 + (CELL - BAR_H) / 2
                c = coverage(px, py, bx * s, by * s, (bx + bar) * s, (by + BAR_H) * s, 1.6 * s)
                if c > 0:
                    color, alpha = VIOLET, c * 0.7 * cell_alpha
            r, g, b = color
            row.append((b, g, r, round(alpha * 255)))
        pixels.append(row)
    return pixels


def bmp_entry(size):
    pixels = render(size)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, 0, 0, 0, 0, 0)
    xor = b"".join(bytes(p) for row in reversed(pixels) for p in row)
    mask_row = ((size + 31) // 32) * 4
    return header + xor + bytes(mask_row * size)


def main(out):
    sizes = [16, 24, 32, 48, 64, 256]
    images = [bmp_entry(s) for s in sizes]
    data = struct.pack("<HHH", 0, 1, len(sizes))
    offset = 6 + 16 * len(sizes)
    for s, img in zip(sizes, images):
        dim = 0 if s == 256 else s
        data += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(img), offset)
        offset += len(img)
    data += b"".join(images)
    Path(out).write_bytes(data)


if __name__ == "__main__":
    main(sys.argv[1] if len(sys.argv) > 1 else "icon.ico")
