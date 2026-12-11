# Ready-made skills

Each `.md` file here is a skill that ships with Jatayu. Settings → Skills
lists them under "Ready-made skills", and adding one copies it into an
ordinary skill the person can then edit, switch off or delete. See
`src/agent/skill_library.rs`.

A file is a front matter block with exactly two keys, then the
instructions:

```
---
name: Decision making
description: Use when ... (when to reach for it, under 400 characters)
---

The instructions, in Markdown, under 20,000 bytes.
```

Only the name and description are in every prompt; the body is read when
`read_skill` loads it. So keep credits out of the body -- they go here and
in `THIRD-PARTY-NOTICES.md`. A new file also needs a line in `FILES` in
`skill_library.rs`; a test fails until it has one.

## Where they come from

Each skill is written for Jatayu's own tools and storage, adapting the
process of a published skill. Nothing is copied verbatim.

- **socratic-tutor.md** -- adapted from Jane Street's `socratic-tutor`
  (https://github.com/janestreet/agent_skills, MIT, © 2026 Jane Street
  Group, LLC), with ideas from Matt Pocock's `teach`
  (https://github.com/mattpocock/skills, MIT, © 2026 Matt Pocock).
- **decision-making.md** -- combines Matt Pocock's `grilling`
  (https://github.com/mattpocock/skills, MIT, © 2026 Matt Pocock), Andy
  Bird's `premortem` (https://github.com/b1rdmania/premortem, MIT, © 2026
  Andy Bird), and `make-life-decision` and `run-decision-journal` from
  https://github.com/hermes-hq/hodios-dist (CC0 1.0). Methods: Gary Klein's
  premortem; Annie Duke's decision journal.
- **meal-planning.md** -- adapted from SkillHub's `meal-and-grocery-planner`
  (https://github.com/iflytek/skillhub, Apache-2.0, © 2026 SkillHub
  contributors). Changed from the original: rewritten for Jatayu's
  Library, calendar, Health and notes, with a disordered-eating safeguard
  added.

- **exercise-coaching.md**, **reading-goals.md**, **family-time.md** --
  written for Jatayu from general knowledge of training, reading habits and
  family routines. Nothing is adapted from a published source, so no
  credit is due in this file or in `THIRD-PARTY-NOTICES.md`.
