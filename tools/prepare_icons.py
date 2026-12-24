from pathlib import Path
from PIL import Image, ImageDraw

assets = Path(__file__).resolve().parents[1] / "assets"
with Image.open(assets / "source.png") as source:
    image = source.convert("RGBA")
image.resize((256, 256), Image.Resampling.LANCZOS).save(assets / "icon.png")
large = image.resize((1024, 1024), Image.Resampling.LANCZOS)
mask = Image.new("L", large.size)
ImageDraw.Draw(mask).ellipse((0, 0, 1023, 1023), fill=255)
large.putalpha(mask)
large.resize((256, 256), Image.Resampling.LANCZOS).save(assets / "icon-round.png")
