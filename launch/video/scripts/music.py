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
  # film: open 0, roll 7.67, turn 20.73, sunday 24.8, monday 41.97, tuesday 69.3,
  # thursday 75.97, friday 90.63, private 113.8, close 120.97, end 126.97 s
  'film': [
    sec('Dawn', 7670, ['solo felt piano', 'sparse', 'soft warm pad', 'very quiet', 'morning light'], ['percussion']),
    sec('Roll call', 13060, ['soft muted plucked arpeggio enters', 'light brushed percussion', '100 BPM', 'gently propulsive', 'building', 'rhythmic and crisp']),
    sec('The turn', 4070, ['strings swell into an open major chord', 'percussion drops out', 'suspended breath', 'shimmer']),
    sec('The week', 44500, ['understated warm groove', 'low steady pulse', 'soft piano chords', 'leaves room for dialogue', 'no lead melody', 'subtle evolving textures'], ['loud', 'busy']),
    sec('Midweek', 21330, ['slightly brighter', 'light plucks join', 'gentle forward motion', 'still under dialogue'], ['loud']),
    sec('Out on a walk', 23170, ['open air lift', 'a touch more momentum', 'warm bass', 'airy pads', 'restrained optimism'], ['loud']),
    sec('Yours alone', 7170, ['strip back to solo piano and pad', 'intimate', 'quiet', 'tender'], ['percussion']),
    sec('Close', 6000, ['resolving final cadence', 'warm full chord swell', 'gentle ring out', 'ends on a sustained chord'], ['abrupt ending']),
  ],
  # social: open 0, roll 6.17, turn 12.43, monday 15.30, tuesday 31.30, thursday 36.47, friday 42.80, close 58.47, end 63.47
  'social': [
    sec('Dawn', 6170, ['solo felt piano', 'soft warm pad', 'quiet'], ['percussion']),
    sec('Roll call', 6260, ['bright plucked arpeggio', 'light percussion', '110 BPM', 'crisp and rhythmic', 'energetic but soft']),
    sec('The turn', 3000, ['swell into open chord', 'shimmer', 'breath']),
    sec('Conversation', 16000, ['warm understated groove', 'low steady pulse', 'soft piano chords', 'continuous', 'never silent'], ['loud', 'busy', 'silence', 'break']),
    sec('Moments', 11500, ['gentle forward motion', 'light plucks', 'brighter', 'continuous'], ['loud', 'silence']),
    sec('The call', 15670, ['open air lift', 'warm bass', 'airy pads', 'restrained optimism'], ['loud']),
    sec('Close', 5000, ['resolving final cadence', 'warm chord swell', 'gentle ring out'], ['abrupt ending']),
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
        mp3 = os.path.join(CACHE, f'{cut}-v{v}.mp3')
        if not os.path.exists(mp3):
            audio = post('/v1/music?output_format=mp3_44100_192',
                         {'composition_plan': plan, 'model_id': 'music_v1', 'respect_sections_durations': True}, raw=True)
            open(mp3, 'wb').write(audio)
        d = subprocess.run(['ffprobe', '-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', mp3],
                           capture_output=True, text=True).stdout.strip()
        print(' ', mp3, d, 's')

if __name__ == '__main__':
    main()
