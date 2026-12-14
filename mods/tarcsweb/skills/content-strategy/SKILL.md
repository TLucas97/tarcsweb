---
name: content-strategy
description: Build or revise an app's content strategy (pillars, cadence, hook bank, formats) saved in the brand kit, and produce the week's batch of posts, from a question round to an approved plan to one ready-to-upload folder per post, each made by the matching format skill. Use when the owner asks for a content plan, a posting strategy, pillars, "this week's posts", a batch or a few days of content. A single carousel, video or audio piece goes straight to content-carousel, content-short-video, content-long-video or content-audio.
---

Two jobs: keep `strategy.md` true to what the owner can sustain and what the evidence holds, and turn it into a week of posts. tarcsweb has no calendar and no analytics: a batch is a folder the owner uploads to their own scheduler, and results come from the owner.

The [content reference](../content-reference/REFERENCE.md) holds the frequency and format patterns with their marks, what the evidence does not support, the tool stops and the post folder. Every pattern you put in `strategy.md` or a plan carries its mark and ids.

## 1. Project

Call `content_project`. Read `brand.md`, `strategy.md`, and the `post.json` files of past batches under `batches/` (what was planned, what reached `ready` or `posted`). Note the spend left per provider.

Done when you know whether a strategy exists, when it was last revised, what the last batch held, and the money left this month.

## 2. Strategy

Run this step when `strategy.md` is missing, when the owner asks to revise it, or when a month has passed since its last revision (convention).

Ask one question per `ask_round`, each with its setup and your recommended answer, and let each answer shape the next question. Skip what `brand.md` already settles.

1. The app, its audience, and the one change the owner wants in the next month (users, launch, feedback).
2. The pillars: 3-5 themes the owner can talk about for months [T12, single]. Propose them from the app and the audience.
3. Platforms and formats in rotation, with each format's mark from the reference.
4. Cadence the owner can sustain. Show the claimed range (once a week [X9], 3 a week [T12], 2-3 carousels a week [I1]) and that the numbers show no cause [T20, T21, T22]. Consistency over volume is converging [T12, X9, X11, I1].
5. On a revision: results since the last one. Ask the owner for views and saves per post; compare within one format, hits at 3x the account median or more and flops at 0.5x or less [X13, single].

Write the draft and show it before saving:

```markdown
# Strategy (revised YYYY-MM-DD)
## Audience
## Goal this month
## Pillars        name, why, formats, example hooks
## Cadence        posts per week per platform, and why the owner can keep it
## Hook bank      tested (with the owner's numbers) / untested
## Formats        in rotation, each with its mark
## Expectations   from "What the evidence does not support"
## Results log    date, post, format, views, saves (owner's numbers)
## Revisions      date, what changed, why
```

Repeat what won: a hook or structure that beat the account median by 3x goes to "tested" and gets reused with new words (converging [X3, X2, I19, X13]). A pillar keeps its place for a full control month before you rank it [T12, single].

Done when the owner approves the draft and you saved it to `strategy.md`.

## 3. Week grill

Ask one question per `ask_round`, like a design grill: setup, your recommended answer, then the next question built on the answer. Skip whatever `strategy.md` answers.

1. The dates and the number of posts, recommended from the cadence.
2. What is new or worth pushing this week in the app.
3. The real material on hand: screens, recordings, the owner's voice, numbers the owner can stand behind.
4. The budget for the week, with the spend left per provider shown.
5. Anything off limits this week.

Done when you can fill every column of the plan below without guessing.

## 4. Proposed batch

Show the plan with `show_table`, one row per post:

| # | Slug | Pillar | Format and platform | Hook | The one message | Real material | Paid steps and estimate | Suggested day and time, with reason |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |

- Spread the pillars across the week and use the strategy's tested hooks first.
- Each time reason is a pattern with ids or "guess". Post time has no evidence beyond one creator saying it matters little [T2, single].
- Under the table: the total estimate against the spend left, and the expectation line from the reference (most posts land near the account's median).

Ask for approval with `content_review`: the batch plan in `text`, one post per line, no candidates. The owner approves, or sends a note with changes. Revise and ask again until the owner approves.

Done when the owner approves the batch. Nothing is generated before this.

## 5. Produce

Create `batches/<YYYY-MM-DD>/` (the week's first day) and one `<nn-slug>/` folder per post. Write each `post.json` as a `draft` with the plan's fields.

Then produce the posts one at a time, in the plan's order. For each, load the matching format skill and follow it with the post's row as its brief:

| Format | Skill |
| --- | --- |
| carousel | `content-carousel` |
| short video | `content-short-video` |
| long video | `content-long-video` |
| audio, audiogram | `content-audio` |

The format skill keeps its own script approval and paid stops. To save the owner rounds, you may show every post's outline or script together for one approval before starting the first post's assets.

Done when every post folder holds its approved files, `caption.md` and `post.json` with `status: "ready"`, or the owner dropped the post.

## 6. Close

- Show the batch as a table: folder, format, platform, suggested time, status, spend.
- Add one line per post to the Results log in `strategy.md` with empty numbers, so the next revision can ask for them.
- Tell the owner the batch folder path to upload from.

## Checklist

- [ ] `strategy.md` patterns all carry a mark and ids; nothing promises views.
- [ ] The batch was approved before any generation.
- [ ] Every post has a real-material source; no fake UI, invented stats or testimonials.
- [ ] No engagement-bait CTA unless the owner asked, with the warning given.
- [ ] Hashtags only as the reference allows; every time reason a pattern or "guess".
- [ ] Every paid job went through its card; nothing slipped around the cap.

Done when the batch folder is complete and `strategy.md` logs the week.
