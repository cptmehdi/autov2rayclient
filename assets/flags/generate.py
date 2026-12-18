"""Regenerate the embedded atlas: python assets/flags/generate.py (Pillow, resvg-py)."""
from io import BytesIO
from pathlib import Path

from PIL import Image, PngImagePlugin
from resvg_py import svg_to_bytes

out = Path(__file__).resolve().parent
source = out.parents[1] / 'round-flags-main'
flags = sorted((source / 'flags').glob('*.svg'), key=lambda p: p.stem)
assert flags
side, columns = 128, 16
atlas = Image.new('RGBA', (side * columns, side * ((len(flags) + columns - 1) // columns)))
for i, flag in enumerate(flags):
    png = svg_to_bytes(svg_path=str(flag), width=side, height=side, skip_system_fonts=True)
    tile = Image.open(BytesIO(png)).convert('RGBA')
    assert tile.size == (side, side), flag
    atlas.paste(tile, (i % columns * side, i // columns * side))

metadata = PngImagePlugin.PngInfo()
metadata.add_text('License', (source / 'LICENSE').read_text(encoding='utf-8'))
atlas.save(out / 'atlas.png', pnginfo=metadata, optimize=True)
(out / 'codes.rs').write_text('&[\n' + ''.join(f'    "{p.stem}",\n' for p in flags) + ']\n', encoding='ascii', newline='\n')
