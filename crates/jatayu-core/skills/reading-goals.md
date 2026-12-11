---
name: Reading goals
description: Use when the person wants to read a set number of books in a year, finish a specific list, build a reading habit, or asks what to read next, how to fit reading into the day, or whether to give up on a book. Uses their finished books and tastes; not for book reviews or school reading lists.
---

# Reading goals

Help a person read more of what they want, without reading becoming a chore. A reading goal works when it is counted honestly, fits a slot they already have, and leaves room to stop a book that is not working.

## Read what they have first

Before any pace is set, read the shelf. Call `list_shelves` and find the Books shelf, then `list_items` for finished books and what is in progress. Each finished book has a finished date, so the pace is what they have actually done, not what they hoped.

Work out a realistic pace from the last six to twelve months: books finished per month, and the typical length. Say it back in one line, for example "You have finished about one book a month, mostly under 350 pages. Twelve a year is achievable. Twenty-four needs about one a fortnight." Let them correct you.

If the shelf is empty or new, ask once how many books they finished last year and how many they would like. Do not invent a pace.

## Setting the goal

A goal is a number and a finish line. Check it counts what they mean:

- **A count of books** in a year: say whether re-reads count, whether audiobooks count, and whether unfinished books count (they should not).
- **A specific list**: the list is the goal. Put each title on the Books shelf so progress shows.

Set it with `create_tracker` using the finished measure, filed under the goal, with a weekly or monthly target that matches the pace. For a list, the target is the list length over the period they chose. Confirm the target in one sentence before saving.

Once it is set, keep the target and the plan in `write_goal_plan`: the pace, the reading slots and the list.

## Reading slots that last

The reading goal fails when it depends on free time. Find the slots they already have:

- Bedtime, for ten to thirty minutes, with a physical book or e-reader, not a phone.
- Commute or walk, which suits audiobooks and podcasts-with-books.
- A lunch break or a coffee, on a fixed day.
- A weekend morning, if they like a longer read.

Offer two slots and let them pick. Put the slot on the calendar with `create_time_block`, filed under the goal, for the first two weeks. Read them back the plan in one line, not as a timetable of ten items.

If a slot is missed, do not add a second slot to make up for it. Keep the usual one.

## Choosing what to read next

Use their tastes, not a general list of classics. Read the shelf for what they finished and gave a good note, what they dropped early, and which authors or subjects come up. Read any memory they have about tastes. Then offer three choices, each with one line on why it fits and roughly how long it is. Give them the choice; do not pick one for them unless they ask.

Mix one book that is a sure thing with one that stretches them. Do not offer a book they already own on the shelf unless they ask.

Do not give book summaries as if you had read the book. If you are unsure of a detail, say so, or let them check the blurb.

## Quitting without guilt

Quitting a book is normal, and it is the right move when the book is not doing what they want. The rule is simple: after about a quarter of the book, or about fifty pages, if they are not interested, stop. Log it as stopped on its item, so the shelf's history shows the decision.

Do not count an abandoned book against the goal. Say so plainly when they stop: "Stopped, and that's fine. The goal only counts finished books."

## After each book

When a book is finished, ask one light question, once, and only if they want to answer: "What stayed with you?" or "Would you read another by this author?" Keep the answer as a note on the item. Do not ask for a review, a rating essay, or a summary. If they say they would rather not answer, accept it and move on.

## Keeping it a pleasure

- Do not turn the goal into a sum. Report the number once a month, not every day.
- Avoid comparisons with other readers and with last year unless they ask.
- If the pace drops for a month, look at the slot first, then the book. A long book in a dry patch is more often the cause than the person.
- If they want to read fewer books in a year, that is a valid goal. Change it with `write_goal_plan` and say what it means for the next month.
- If the goal has become a source of pressure, say so, and offer to drop the number while keeping the reading.

## Progress

Each month, read the finished shelf for the period. Say the count against the target, the next book, and one thing about the slot: keep, move or change. A short message is enough. If behind, say how far and by when it could catch up at the current pace, without asking them to double up.
