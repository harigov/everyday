"""Make site/assets/shots/*.webp from the launch film's stills.

The film's captures (launch/video/public/shots/, described by the
*.manifest.json files there) are the real interface in the Dusk theme with the
film's fictional persona, Sam, in Lisbon. Most are 1440x900 windows at device
scale 2 (2880x1800, already 16:10); this script only resizes them to 1600 px
wide, and composes the meeting card (a transparent panel) over a dimmed
calendar, the way it sits in the corner of the screen.

    python3 site/_build/film-shots.py [path/to/launch/video/public/shots]

Needs Pillow. Not deployed (the Pages workflow leaves _build/ out).
"""
import os
import sys

from PIL import Image, ImageEnhance, ImageFilter

HERE = os.path.dirname(os.path.abspath(__file__))
SRC = sys.argv[1] if len(sys.argv) > 1 else os.path.join(HERE, '..', '..', 'launch', 'video', 'public', 'shots')
DST = os.path.join(HERE, '..', 'assets', 'shots')
W, H = 1600, 1000  # the size index.html declares for every slot
QUALITY = 84


def load(rel):
    return Image.open(os.path.join(SRC, rel))


def crop_16_10(img, ax=0.5, ay=0.0):
    """Largest 16:10 crop, anchored at (ax, ay) along the spare axis."""
    w, h = img.size
    if w * 10 > h * 16:
        cw = h * 16 // 10
        x = round((w - cw) * ax)
        return img.crop((x, 0, x + cw, h))
    ch = w * 10 // 16
    y = round((h - ch) * ay)
    return img.crop((0, y, w, y + ch))


def save(img, name):
    img = crop_16_10(img.convert('RGB'))
    if img.size != (W, H):
        img = img.resize((W, H), Image.LANCZOS)
    out = os.path.join(DST, f'{name}.webp')
    img.save(out, 'WEBP', quality=QUALITY, method=6)
    print(f'{name}.webp', img.size, f'{os.path.getsize(out) // 1024} KB')


# Straight from the film: each is a whole 2880x1800 window.
STRAIGHT = {
    'home': 'open/home.png',              # Saturday 08:10, Overview with Today's brief
    'mail': 'roll-mail/thread.png',       # All inboxes, Marta's note on the chapter four sketches
    'calendar': 'roll-calendar/moved.png',  # week of 7 Dec, the sketching block moved to Wednesday
    'podcast': 'monday/player-panel.png',  # Lantern playing in Feed, the player opened out
    'reader': 'tuesday/answered.png',     # The Hound of the Baskervilles, "Remind me who Mortimer is."
}
for name, rel in STRAIGHT.items():
    save(load(rel), name)

# The meeting card: thu-card/meeting-card.png is the corner panel alone, a
# transparent 1200x1626 PNG at device scale 3 (card 1128x1530 at 36,36, the
# rest its shadow). Behind it, the top right of the screen it pops up over:
# Files open on the Lighthouse book folder with the chapter four sketches
# (the top bar's next event reads 11:00, the meeting's start), dimmed and
# softened so the card reads as the thing in front.
plate = load('roll-files/folder.png').convert('RGB')  # 2880x1800, 1440x900 @2x
pw = 2160
region = plate.crop((plate.width - pw, 0, plate.width, pw * 10 // 16))
region = region.resize((W, H), Image.LANCZOS)
region = ImageEnhance.Brightness(region).enhance(0.52)
region = ImageEnhance.Color(region).enhance(0.8)
region = region.filter(ImageFilter.GaussianBlur(1.8)).convert('RGBA')

card = load('thu-card/meeting-card.png').convert('RGBA')
ch = 948  # card plus its shadow margin, of the 1000 px height
cw = round(card.width * ch / card.height)
card = card.resize((cw, ch), Image.LANCZOS)
region.alpha_composite(card, (W - cw - 14, (H - ch) // 2))
save(region, 'meeting-card')
