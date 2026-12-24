import unittest
from pathlib import Path
from PIL import Image

ASSETS = Path(__file__).resolve().parents[1] / "assets"

class IconTests(unittest.TestCase):
    def test_sizes_and_format(self):
        for name in ("icon.png", "icon-round.png"):
            with Image.open(ASSETS / name) as image:
                self.assertEqual(image.format, "PNG")
                self.assertEqual(image.size, (256, 256))

    def test_round_transparency(self):
        with Image.open(ASSETS / "icon-round.png") as image:
            self.assertEqual(image.mode, "RGBA")
            self.assertEqual(image.getpixel((0, 0))[3], 0)
            self.assertEqual(image.getpixel((128, 128))[3], 255)
