"""Make the font of a drawing's text that names none, assets/fonts/*, from Google's Arimo.

ChemDraw's font is Arial, which cannot be shipped. Arimo has its metrics: a text in it is as wide
as in Arial, and as high. The library carries it so that a drawing is laid out alike where the
system has no such font, and so that its exported picture is the same on every OS.

This takes the official variable fonts (pinned by commit and checksum), makes the regular and the
bold face of each, upright and italic, and leaves out the characters of scripts other than Latin,
Greek and Cyrillic.

    python scripts/drawing-fonts.py        # needs fonttools (made with 4.60 or later)
"""

import hashlib
import sys
import urllib.request
from io import BytesIO
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

OUT = Path(__file__).resolve().parent.parent / "assets" / "fonts"
ARIMO = "https://raw.githubusercontent.com/google/fonts/903d46673260c1f4c7f7ef67f5190fb03eab5042/ofl/arimo"

# Source, its SHA-256, and the files made of it with their weight.
FONTS = [
    (
        "Arimo%5Bwght%5D.ttf",
        "e43898b143ec826ac8cb4034816458a7047fbe0836558de2a1f8c6223ae3e0ca",
        [("Arimo-Regular.ttf", 400), ("Arimo-Bold.ttf", 700)],
    ),
    (
        "Arimo-Italic%5Bwght%5D.ttf",
        "a80fc54fd0233c1dfe298577c4d00f5ae81d5bb83510975e473c47e699b7f4ed",
        [("Arimo-Italic.ttf", 400), ("Arimo-BoldItalic.ttf", 700)],
    ),
]


def kept(c: int) -> bool:
    """Latin, combining marks, Greek and Cyrillic; punctuation, arrows, operators and shapes."""
    return c < 0x530 or 0x1E00 <= c < 0x2C00 or c in range(0xFB00, 0xFB07)


def make(source: bytes, weight: int) -> bytes:
    font = instancer.instantiateVariableFont(
        TTFont(BytesIO(source), recalcTimestamp=False), {"wght": weight}, updateFontNames=True
    )
    options = subset.Options()
    options.layout_features = ["kern", "mark", "mkmk", "ccmp"]
    options.notdef_outline = True
    options.recalc_timestamp = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=[c for c in font.getBestCmap() if kept(c)])
    subsetter.subset(font)
    out = BytesIO()
    font.save(out)
    return out.getvalue()


def main() -> None:
    OUT.mkdir(parents=True, exist_ok=True)
    for name, sha256, faces in FONTS:
        with urllib.request.urlopen(f"{ARIMO}/{name}") as response:
            source = response.read()
        if hashlib.sha256(source).hexdigest() != sha256:
            sys.exit(f"{name} is not the file expected")
        for file, weight in faces:
            made = make(source, weight)
            (OUT / file).write_bytes(made)
            print(f"{file}: {len(made) / 1e3:.0f} kB")


if __name__ == "__main__":
    main()
