# Jatayu launch film: storyboard v2 (checked against the code, Dec 5 2026)

Calm, cinematic, Apple-style, and snappy. Real app screens from the mock build
in the **Dusk** theme (indigo glass, gold accent: on brand), fictional persona
**Sam Weatherby** (they/them, freelance illustrator, Lisbon; daughter Vera).
2:42 main cut (16:9) and an 81 s social cut (9:16), paced for reading: voice
lines at natural speed, unhurried transitions (16-frame crossfades between
scenes, nothing under ~0.6 s inside them), each screen established wide before
any push-in, and whatever the assistant is asked about kept on screen beside
the conversation. Some screens are shown on a phone (the phone apps are remote
clients of your computer; not released yet). The code check behind every change
from v1 is in `~/.cache/jatayu-launch/check/*.md`.

Page headline: **A private assistant for everything you do.** (the film's
opening line; until Dec 8 2026 the page led with the closing one, "The
assistant who knows you, always beside you.")
Page subline (made literally true): Your mail, calendar, meetings, notes,
books, podcasts and health, all in one quiet place, and yours alone. It runs on
your computer, keeps your vault sealed with your key, and speaks up on your
terms.

Cast: Jatayu (the assistant, voice "J"), Sam (voice "S"), Ana Ferreira
<ana@ferreira.studio> (Sam's collaborator; Thursday 11:00 "Studio plans"),
Clara Mendes, host of the fictional podcast **Lantern** ("Old ideas for
modern lives"), episode "Seneca and the shortness of life".

Film week: Sat 5 Dec (opening), Sun 6, Mon 7, Tue 8, (Wed 9), Thu 10, Fri 11.

---

## 1. Open: "Introducing Jatayu", then the morning brief, Saturday
- An intro card: "Introducing" / the gold wing and **Jatayu** / "A private
  assistant for everything you do." Held, then a slow dissolve.
- Overview → Home rises in, seen whole first, the Today's brief card playing;
  J: "Good morning, Sam. Your morning's clear until one -- a good time to
  finish the chapter four sketches." The camera settles on the headline.
(True: the morning brief points a due task with no time set aside at a free
stretch; brief.rs. The digest is injected at capture.)

## 2. Roll call: real apps you use yourself (~7-27 s)
One caption per app, each over one real human action:
- "Read and write your mail." -- inbox scrolls, a thread opens
- "Plan your days on a real calendar." -- an own event / time block is dragged
- "Notes from every meeting, written for you." -- a meeting note fills in
- "Keep your files, and search inside every one." -- a folder opens
- "Listen to podcasts." -- on a phone: the Lantern episode plays, a finger
  drags the scrubber
- "Read books and newsletters." -- the reader scrolls (no page curl: it is a
  scrolling column), a newsletter opens in Feed
- "Track your health, your money, your screen time." -- Health on the phone,
  Money and Screen time on the desktop
No real third-party brands on screen (inject fictional senders/merchants).

## 3. The turn (~27-33 s)
The apps' windows slide together into one. Pause.
"Everything you do, in one place." / "And one assistant who knows it all."

## 4. A week with Jatayu (~33-95 s). Small day eyebrow per beat.

**Sunday -- the weekly brief.** Brief page, weekly brief.
J: "Four meetings this week -- Thursday's the big one, with Ana at eleven.
Wednesday evening is free: a good time for bike practice with Vera. And your
car insurance is due on Thursday."
S: "Keep Wednesday evening for Vera."
→ "Bike practice with Vera" lands on Wednesday 17:30-19:00 in Calendar.
(True: the meeting count is in the digest; the weekly guidance asks for "time
to block for something with none", and the brief sees active goals ("Vera
rides without stabilisers", Family) and a task with no time set aside; keeping
the evening is an offer, and the block is made after Sam says yes --
create_time_block. The insurance line needs Money linked and the person's
brief paragraph asking for renewals. Replaced Dec 5: a screen-time suggestion
was not what people care about.)

**Monday -- a podcast conversation (voice).** Opens on Lantern playing in Feed
(no standalone artwork card: we're not selling Lantern); the episode stays in
frame beside the conversation.
Podcast (Clara): "...people love to say the Stoics were all about control --
what you can change, what you can't. But I think that's only half the story--"
Voice mode starts; the episode pauses (real: voice.start pauses the player).
S: "She says the Stoics were mostly about control. Is that fair?"
J: "Mostly. Though Seneca leans more on time than control. You wrote about
Seneca and time in your journal last month."
(flash: the journal entry, 9 Nov, "Seneca on time")
S: "Hm. Bring that up with Ana on Thursday."
J: "Added. It'll be on your brief for Thursday."
(True: the assistant is told the playing episode + position, what_was_said
reads the transcript; journal full-text search; add_talking_point → "To raise"
on the next meeting with Ana. Don't show a what_was_said tool card: its label
reads "Whatted was said".)

**Tuesday -- a novel, in chat.** The Hound of the Baskervilles in the reader,
shown first and kept in frame, the Jatayu rail beside it. Typed: "Remind me who Mortimer is."
Reply streams: "Dr James Mortimer -- the country doctor from Devonshire who
brings Holmes the old Baskerville legend, and asks him to look into Sir
Charles's death."
(True: the reader tells the assistant the page and block; search_document.
NOT claimed: spoiler safety -- it does not exist.)

**Thursday -- before the meeting.** The meeting card (panel), "Meeting · in 1
min", Ana Ferreira, Studio plans. **To raise:** "Seneca: time, not control --
from Monday". **Worth covering:** "Ana is waiting on your reply about the
spring schedule". Caption: "It knows what's worth raising."
(True: panel brief 15 min ahead; raise_with tasks; open loops.)

**Thursday -- after.** The notes card: "Meeting notes", Action items (all
Sam's own), click ✓ ✓ ✗, "All sorted · 2 added to your tasks".

**Thursday -- the email.** Ana: "Lovely chat today! When can we pick this up
next week -- and what was that Seneca thing?" Sam types in the rail beside the
thread: "Draft a reply: two times next week, the Seneca point, and a link to
the letter." The draft appears under the thread, marked "Drafted by the
assistant -- review before sending": two free times from the calendar, the
point in a sentence, a link to Seneca's Letter 1, "On saving time".
(True via the assistant: memories, talking points, calendar, web, draft_reply.)

**Friday -- out on a walk.** Before leaving, typed in the rail: "At three,
read the three proposals in my files, check them against our budget and my
calendar, and call me with what you find." Reply: "I'll call you at three."
(create_routine, call_me). Later, on the walk, the phone rings (a Matrix call:
generic phone UI, caller "Jatayu"). J: "I've read all three. The second fits
the budget, but its timeline clashes with your trip in March. Want me to ask
them for April, and copy Ana?" S: "Yes, do that." J: "Drafted. You'll need to
approve that in our chat." → the chat on the phone: "This reaches someone
outside your vault." + draft + Yes → tap → Sent.
Caption: **"Nothing is sent without your yes."**
(True: routine "Call me with it" rings over Matrix with the run's result;
routine runs get Files; on a call sending is approved in the chat by one tap.
NOT claimed: a background job reading Files, or voice approval of a send.)

## 5. Private (~95-103 s)
Click Lock → the lock screen (frosted, Jatayu mark) → the password typed →
Unlock. Captions:
"Your vault lives on your computer, sealed with your key."
"No account. No telemetry. No Jatayu cloud."
"Bring your own AI -- or run every model on your own machine."

## 6. Close
**The assistant who knows you, always beside you.** Then the end card: the
Jatayu icon and wordmark; three pillars -- **Private and encrypted** ("Your
vault, sealed with your key"), **Free and open source** ("MIT licence"),
**Fully local** ("Run every model on your own machine": the AI *can* be fully
local; it isn't by default) -- the platforms as icons (macOS, Windows, Linux,
and iOS and Android tagged "soon": the phone apps aren't released), and the
link.

## Social cut (81 s, burned-in subtitles)
Opening brief, roll call (fast), the turn, podcast, Mortimer, meeting card
with approvals, Friday call + "Nothing is sent without your yes.", close.
