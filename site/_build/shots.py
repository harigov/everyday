"""Turn the stills from shots.mjs into the site's 1600px WebP slots (quality 82),
and compose the meeting card over a dimmed desktop. Needs Pillow.

Superseded: the slots now hold the launch film's stills (film-shots.py). This
makes the older mock-backend placeholders and overwrites assets/shots/ unless
given another folder as its argument."""
import sys
from PIL import Image, ImageEnhance, ImageFilter
import os, tempfile
here = os.path.dirname(os.path.abspath(__file__))
src = os.environ.get('OUT', os.path.join(tempfile.gettempdir(), 'jatayu-site-shots'))
dst = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, '..', 'assets', 'shots')
W = 1600
def save(img, name):
    img = img.convert('RGB')
    h = round(img.height * W / img.width)
    img = img.resize((W, h), Image.LANCZOS)
    img.save(f'{dst}/{name}.webp', 'WEBP', quality=82, method=6)
    print(name, img.size)
for n in ['home', 'mail', 'calendar', 'podcast', 'reader']:
    save(Image.open(f'{src}/{n}.png'), n)
# Meeting card: the panel card in the corner of the desktop, over the calendar.
bg = Image.open(f'{src}/meeting-bg.png').convert('RGBA')
card = Image.open(f'{src}/meeting-card-raw.png').convert('RGBA')
# region of the window (DPR 2 px): right-hand 1040x650 CSS
rw, rh = 2080, 1300
region = bg.crop((bg.width - rw, 0, bg.width, rh))
region = ImageEnhance.Brightness(region).enhance(0.62).filter(ImageFilter.GaussianBlur(1.2))
c = card.crop((40, 0, card.width, 1290))  # card + its own shadow
region.alpha_composite(c, (rw - c.width - 8, 24))
save(region, 'meeting-card')
