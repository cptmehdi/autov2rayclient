"""Build the round Iran tile painted by the UI.

The third-party round-flags pack ships the post-1979 Iranian flag, so Iran's
tile is rendered here from the public-domain Lion and Sun flag
(File:State flag of Iran (1964-1980).svg on Wikimedia Commons): its emblem is
lifted out of the white band and composed into the same circular crop the
atlas uses, at the pack's 1:1 tile proportions.

    python assets/flags/make_iran.py

Needs Pillow. The source render is downloaded on each run.
"""
import io
import urllib.request
from pathlib import Path

from PIL import Image, ImageDraw

SOURCE = (
    "https://thumb.wikimedia.org/wikipedia/commons/thumb/f/fd/"
    "State_flag_of_Iran_%281964%E2%80%931980%29.svg/"
    "3840px-State_flag_of_Iran_%281964%E2%80%931980%29.svg.png"
)
SIDE = 128       # final tile size, twice the atlas tile so 64px badges stay crisp
SUPERSAMPLE = 8  # the tile is composed big and scaled down for clean edges
INSET = 3        # ignore the band boundary when locating the emblem

out = Path(__file__).resolve().parent


def download() -> Image.Image:
    request = urllib.request.Request(
        SOURCE, headers={"User-Agent": "auto-v2ray-client/1.0 (asset build)"}
    )
    with urllib.request.urlopen(request, timeout=60) as response:
        return Image.open(io.BytesIO(response.read())).convert("RGB")


def is_ink(pixel) -> bool:
    return min(pixel) < 235


def emblem(source: Image.Image):
    """Crop the emblem with the white band still behind it."""
    width, height = source.size
    band = height // 3
    top, bottom = band, 2 * band
    pixels = source.load()
    left, right, high = width, 0, bottom
    for y in range(top + INSET, bottom):
        for x in range(width):
            if is_ink(pixels[x, y]):
                left = min(left, x)
                right = max(right, x)
                high = min(high, y)
    assert right > left, "no emblem found in the white band"
    # The pedestal rests on the white/red boundary, so the crop ends there.
    return source.crop((left, high, right + 1, bottom))


def tile(source: Image.Image, emblem: Image.Image) -> Image.Image:
    size = SIDE * SUPERSAMPLE
    band = size // 3
    canvas = Image.new("RGB", (size, size))
    draw = ImageDraw.Draw(canvas)
    draw.rectangle((0, 0, size, band), fill=source.getpixel((10, 10)))
    draw.rectangle((0, band, size, 2 * band), fill=(255, 255, 255))
    draw.rectangle((0, 2 * band, size, size), fill=source.getpixel((10, source.size[1] - 10)))
    # Uniform scale, not a squash: the flag is 7:4 and the tile is square, so
    # only the band heights are stretched.
    height = int(band * 0.97)
    width = round(emblem.width * height / emblem.height)
    scaled = emblem.resize((width, height), Image.LANCZOS)
    canvas.paste(scaled, ((size - width) // 2, 2 * band - height))
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).ellipse((0, 0, size - 1, size - 1), fill=255)
    rounded = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    rounded.paste(canvas, (0, 0), mask)
    return rounded.resize((SIDE, SIDE), Image.LANCZOS)


def main() -> None:
    source = download()
    tile(source, emblem(source)).save(out / "iran.png", optimize=True)
    print(f"wrote {out / 'iran.png'}")


if __name__ == "__main__":
    main()
