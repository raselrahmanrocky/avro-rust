import base64
import glob
import io
import os
import xml.etree.ElementTree as ET

from PIL import Image

SHOT = os.path.join(os.environ["TEMP"], "avro-full.png")
SKINS = r"C:\Users\rasel\AppData\Local\Temp\avro-ref\Avro-Keyboard\assets\skins"


def skin_image(path, node):
    raw = open(path, "rb").read()
    try:
        text = raw.decode("utf-8-sig")
    except UnicodeDecodeError:
        text = raw.decode("utf-16-le", errors="ignore")
    text = text[text.find("<") :]
    root = ET.fromstring(text)
    value = root.findtext(node)
    if not value:
        return None
    return Image.open(io.BytesIO(base64.b64decode(value.strip()))).convert("RGB")


shot = Image.open(SHOT).convert("RGB")
real = shot.crop((855, 0, 855 + 285, 30))
real_px = list(real.getdata())

for path in sorted(glob.glob(os.path.join(SKINS, "*.avroskin"))):
    name = os.path.basename(path)
    img = skin_image(path, "TopBarMain")
    if img is None or img.size != real.size:
        print(name, "skip", None if img is None else img.size)
        continue
    skin_px = list(img.getdata())
    diff = sum(
        abs(a[0] - b[0]) + abs(a[1] - b[1]) + abs(a[2] - b[2])
        for a, b in zip(real_px, skin_px)
    ) / (len(real_px) * 3)
    print(f"{name:32s} mean-diff {diff:6.1f}")
