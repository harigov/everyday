# Understanding the person, and driving their goals

> Agreed with the owner on 11 December 2026, and built from this document.

## What was wrong

1. **Dreaming collected facts and never thought about them.** Two films liked stayed two lines in a list of sixty; nothing said "likes science fiction that asks what is real". The prompts forbade it: "patterns, never verdicts", "remember nothing that is not plainly shown".
2. **Memory was a flat list**, every line of it read into every prompt, capped at a few dozen. The cap punished knowing more.
3. **The assistant could not own a goal.** "A marathon in six months: you drive it" had nowhere to live, so it could coach a chat but never run the plan between chats.
4. **It asked before moving anything**, including a task from Tuesday to Wednesday.

## What was decided

- The assistant **may judge**. Every judgment shows its evidence, predicts something, can be struck out, and is said to the person before it is relied on. No clinical words, no verdict on their worth, no judgment of other people in their life. What they *value* comes only from their own words.
- **Memory is organised like a mind**: topics in a small tree, each with a gist (its summary) and its details. Consolidating it is part of dreaming.
- **Memory lives in its own records**, and the person can see, correct, move and undo all of it. Their own words always win.
- **Journals are opened one by one**, off until opened, with one switch that closes them all. What is learned from a page names the journal and the day, and is never quoted back.
- **Any goal can be driven**, not only exercise.
- The assistant **moves their own tasks and time blocks without asking**, with a reason, undone in one tap. An event with other people, a deletion, or a change to what a task says is always asked first.

## The data

- `Memory` gains `kind` (`fact`, `instruction`, `pattern`, `taste`, `value`, `judgment`), `topicId`, `evidence`, `prediction`, `tests`, `fromJournal`, `raisedOn`. All optional, so an older record reads as a fact in the inbox.
- `MemoryTopic`: `name`, `parentId` (three levels at most), `summary` (1,200 characters), `pinned` (the owner wrote the summary).
- `Change`: what the assistant changed on its own, with before-images, what it created and each record's stamp after. Kept 30 days. Undo is all or nothing and refused when anything it touched has changed since.
- `Goal.drive`: `stage` (kickoff, under way, paused, finished), `why`, `rhythm`, `skillId`, `planNoteId`, `push`, `reviews` (each with an honest `forecast`).
- `Tracker.source` gains `workouts` (sessions, minutes or kilometres, of one activity or all) and `tasksDone`; `Tracker.question` is what the assistant asks to take a reading nothing else measures.
- `Journal.assistantLearns` and `AgentSettings.learnFromJournals`.
- Schema version 2, with a step from 1: two new tables, `memory_topics` and `assistant_changes`.

### What a prompt reads

Instructions, wherever filed; everything in the inbox; and each topic's summary, which is the gist. The memories filed under a topic, with their evidence, are one `read_memory_topic` away. So the caps that kept the flat list small now apply to what a prompt carries, not to what is known.

### Whose words win

A memory is **protected** when the owner pinned it, told it or confirmed it. A protected memory can be filed (that changes where it is kept, not what it says) but never merged, reworded or retired by the assistant. A topic whose summary the owner wrote is pinned: memories are filed under it, its summary is left alone.

## How it thinks

- **Nightly**: confirm what yesterday bears out, test predictions, remember what it was told, file the inbox, put a driven goal's sessions on the calendar, carry a missed one to the next free stretch, plan the day.
- **Weekly**: generalize (fact, pattern, taste, value), ask why up to five times about the one or two things that matter most, test and retire judgments, consolidate the topics that changed and rewrite their gists, review each driven goal with an honest forecast, replan.
- **Monthly**: reshape the tree, rewrite "In a nutshell" (who they are, in a paragraph), judge the long arcs.

Every generalization or judgment carries evidence and a prediction. The prediction is what keeps it honest: one that fails twice is narrowed or retired, one that holds three times is worth saying out loud.

## Driving a goal

The method is the same for a marathon, thirty books or two evenings a week with the family: a kickoff conversation (why, where they are, what the weeks have room for, what got in the way before, how hard to push), a measure that suits it (what Health records, time, tasks or books finished, or a question asked on the day), a plan note worked back from the date, sessions on the calendar, a check-in right after each, a weekly review with a forecast, and replanning instead of repeating. A skill for the subject is followed inside this method.

## What it may change on its own

| Directly, logged with a reason, undone in one tap | Always asked first |
|---|---|
| When its owner's own task is due, starts or reminds | What a task says, its project, done or not |
| Creating and moving the owner's own planned time blocks | Anything on a calendar with other people |
| Its memory and topics | Deleting anything of theirs |
| A driven goal's plan note and weekly review | Starting or stopping driving a goal, its push |

At most a dozen schedule changes a run, so a night can never reshuffle a week. What the owner put back is in the next digest, and the rules say not to do it again.

## Not done

- Moving a solo calendar event: events have no draft form yet, so they stay asked-for in chat.
- Location-based check-ins.
