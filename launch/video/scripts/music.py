#!/usr/bin/env python3
"""Score for the launch film: ElevenLabs Music with a composition plan whose
sections land on the film's cut points (src/timeline.ts). Writes candidates to
~/.cache/jatayu-launch/music/ and the pick to public/audio/music/<cut>.wav.

  python3 scripts/music.py film [variants]
  python3 scripts/music.py social [variants]
The key is read from ~/.cache/jatayu-launch/eleven.key and never printed."""
import json, os, subprocess, sys, urllib.request, urllib.error

KEY = open(os.path.expanduser('~/.cache/jatayu-launch/eleven.key')).read().strip()
CACHE = os.path.expanduser('~/.cache/jatayu-launch/music')
OUT = os.path.join(os.path.dirname(__file__), '..', 'public', 'audio', 'music')

GLOBAL_POS = ['cinematic minimal', 'warm felt piano', 'soft analog synth pads', 'gentle pulse',
              'Apple product film', 'modern ambient', 'hopeful', 'intimate', 'polished mix', 'instrumental']
GLOBAL_NEG = ['vocals', 'choir', 'aggressive drums', 'EDM drop', 'dubstep', 'distorted guitar',
              'busy melody', 'cheesy', 'corporate ukulele', 'whistling']

def sec(name, ms, pos, neg=()):
    return {'section_name': name, 'positive_local_styles': list(pos), 'negative_local_styles': list(neg),
            'duration_ms': int(ms), 'lines': []}

PLANS = {
  # film (paced cut, Dec 5): open 0, roll 8.67, turn 24.73, sunday 31.57, monday 50.90,
  # tuesday 81.23, thursday 89.40, friday 110.73, private 138.73, close 147.90, end 157.90 s
  'film': [
    sec('Dawn', 8670, ['solo felt piano', 'sparse', 'soft warm pad', 'very quiet', 'morning light'], ['percussion']),
    sec('Roll call', 16060, ['soft muted plucked arpeggio enters', 'light brushed percussion', '109 BPM', 'gently propulsive', 'building', 'rhythmic and crisp', 'continuous']),
    sec('The turn', 6840, ['strings swell into an open major chord', 'percussion drops out', 'suspended breath', 'shimmer']),
    # one long section dropped out mid-way in every take; two shorter ones don't
    sec('Week one', 19330, ['understated warm groove', 'low steady pulse', 'soft piano chords', 'no lead melody', 'continuous', 'never silent'], ['loud', 'busy', 'silence', 'break']),
    sec('Week two', 30330, ['warm groove continues', 'gentle pulse', 'soft piano and pads', 'subtle evolving textures', 'continuous', 'never silent'], ['loud', 'busy', 'silence', 'break']),
    sec('Midweek', 29500, ['slightly brighter', 'light plucks join', 'gentle forward motion', 'continuous'], ['loud', 'silence']),
    sec('Out on a walk', 28000, ['open air lift', 'a touch more momentum', 'warm bass', 'airy pads', 'restrained optimism', 'continuous'], ['loud', 'silence']),
    sec('Yours alone', 9170, ['strip back to solo piano and pad', 'intimate', 'quiet', 'tender', 'continuous'], ['percussion', 'silence']),
    sec('Close', 10000, ['resolving final cadence', 'warm full chord swell', 'gentle ring out', 'ends on a sustained chord'], ['abrupt ending']),
  ],
  # social (paced cut): open 0, roll 7.33, turn 15.20, monday 18.87, tuesday 36.20,
  # thursday 42.03, friday 48.87, close 68.53, end 76.03 s
  'social': [
    sec('Dawn', 7330, ['solo felt piano', 'soft warm pad', 'quiet'], ['percussion']),
    sec('Roll call', 7870, ['bright plucked arpeggio', 'light percussion', '109 BPM', 'crisp and rhythmic', 'energetic but soft', 'continuous']),
    sec('The turn', 3670, ['swell into open chord', 'shimmer', 'breath']),
    sec('Conversation', 17330, ['warm understated groove', 'low steady pulse', 'soft piano chords', 'continuous', 'never silent'], ['loud', 'busy', 'silence', 'break']),
    sec('Moments', 12670, ['gentle forward motion', 'light plucks', 'brighter', 'continuous'], ['loud', 'silence']),
    sec('The call', 19660, ['open air lift', 'warm bass', 'airy pads', 'restrained optimism', 'continuous'], ['loud', 'silence']),
    sec('Close', 7500, ['resolving final cadence', 'warm chord swell', 'gentle ring out'], ['abrupt ending']),
  ],
}

def post(path, body, raw=False):
    req = urllib.request.Request('https://api.elevenlabs.io' + path, data=json.dumps(body).encode(),
                                 headers={'xi-api-key': KEY, 'content-type': 'application/json'}, method='POST')
    try:
        with urllib.request.urlopen(req, timeout=600) as r:
            return r.read() if raw else json.loads(r.read())
    except urllib.error.HTTPError as e:
        sys.exit(f'HTTP {e.code}: {e.read()[:500]!r}')

def main():
    cut = sys.argv[1]
    n = int(sys.argv[2]) if len(sys.argv) > 2 else 2
    plan = {'positive_global_styles': GLOBAL_POS, 'negative_global_styles': GLOBAL_NEG, 'sections': PLANS[cut]}
    total = sum(s['duration_ms'] for s in PLANS[cut])
    print(cut, 'total', total / 1000, 's')
    os.makedirs(CACHE, exist_ok=True)
    for v in range(n):
        mp3 = os.path.join(CACHE, f'{cut}-final2-v{v}.mp3')
        if not os.path.exists(mp3):
            audio = post('/v1/music?output_format=mp3_44100_192',
                         {'composition_plan': plan, 'model_id': 'music_v1', 'respect_sections_durations': True}, raw=True)
            open(mp3, 'wb').write(audio)
        d = subprocess.run(['ffprobe', '-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', mp3],
                           capture_output=True, text=True).stdout.strip()
        print(' ', mp3, d, 's')

if __name__ == '__main__':
    main()
