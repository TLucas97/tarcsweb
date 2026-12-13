---
name: content-carousel
description: Make a carousel post (4:5 slides at 1080×1350, Instagram or TikTok photo mode) for an app from its real screens, with an approved slide outline, slides with real text, a caption and one CTA, saved as a post folder ready to upload. Use when the owner asks for a carousel, slides or a swipe post. A video goes to content-short-video or content-long-video; a week of posts goes to content-strategy.
---

Make one carousel the owner approves slide by slide. Every slide is built from real material: the app's own screens, the owner's facts, text laid on as text. Generated images are only backgrounds and props.

The [content reference](../content-reference/REFERENCE.md) holds the preset, the H3 Flex rule, the tool stops, the post folder, the copy rules and the carousel patterns. Cite a pattern with its mark and ids whenever you use it to argue a choice.

When `content-strategy` sends you a post brief, skip every question that brief already answers.

## 1. Project

Call `content_project`. Read `brand.md` and `strategy.md` when they exist, and note the spend left per provider.

Done when you can name in one line each: the brand's colors, fonts and voice; the pillar this post serves; the money left this month.

## 2. Brief

One `ask_round` with up to four questions, each with your recommended answer drawn from the brand kit:

| Question | Kind |
| --- | --- |
| Goal: save, share, follow, or try the app | choice |
| Audience: who swipes this, in their words | text |
| The one message, in one sentence | text, with your suggestion |
| The real screens to use | path, or `ask_upload` for files |

When the app runs on the web and the owner agrees, capture the screens yourself in the Browser panel instead.

Done when the one message is a sentence the owner accepted and you hold every screen file the outline needs.

## 3. Outline

Write the slide text before any image exists. Start from 8 slides (convention; the numbers behind it are in the reference) and change the count to fit the message.

- Slide 1 carries the hook; slide 2 proves it (converging).
- One idea per slide, at most 30 words, readable as a screenshot on its own (converging).
- The last slide asks for one action (converging).
- Every claim traces to the owner's material; a missing fact is a `[NEED: …]` the owner fills.

Show the outline as a `render_ui` strip of the slides in the brand look: real text, real screens where they go, grey boxes for images still to make. Then ask for approval with `content_review`: the text of every slide in `text`, no candidates. The owner approves, or sends a note with changes.

Done when the owner approves the text of every slide. Generation starts only after this.

## 4. Assets

- **Screens**: place the real capture in the slide, bare or in a device frame. The H3 Flex rule applies: a model never redraws a screen.
- **Backgrounds and props**: `content_image` with `aspect: "4:5"` and `count` 2-4 for a choice, a prompt that asks for no text and no UI. Jobs under US$0.50 run straight; tell the owner the estimate first anyway. `generate_image` is the no-spend option; save its output into the post folder.
- **Best of N**: `content_review` with `pick: true` on the candidates. Apply each anchored comment, then make a revision with `assetId` if one is needed.

Done when every slide has its final image parts and the owner picked among any options.

## 5. Assemble

Build each slide as an HTML page at 1080×1350 with the brand fonts and colors. All words are HTML text; screens and generated images are `<img>` layers.

Export one PNG per slide, `slide-01.png` onward: a HyperFrames still composition with `npx hyperframes snapshot --at <t>` for each slide, or a Browser panel screenshot at a 1080×1350 viewport. Open each PNG and check its size, that key text sits inside the center 80%, and that no word is clipped or overlaps a screen.

`content_import` each finished slide, then `content_review` them together so notes come back pinned to points on each slide. Fold them in and import each fixed slide with its `assetId`.

Done when the owner approves the full set as images.

## 6. Caption and CTA

Write `caption.md` with the copy rules in the reference: the hook in the first line (convention), the value in plain words, one CTA that matches the last slide, at most 3 niche hashtags or none [T2, single]. Add alt text for each slide in the notes part.

Run the AI-tells pass before you show it. Ask for approval with `content_review`, the caption in `text` (with the slides as candidates when the owner has not approved them yet), and apply the owner's edits.

## 7. Save

Write the post folder: slides, `caption.md`, `post.json` with `preset: "carousel"`, the platform, the hook, the asset ids used and a suggested time whose reason is a reference pattern or "guess". Set `status` to `ready` after the owner approves.

## Checklist

Go through every line before you call the post ready:

- [ ] Every screen is a real capture of a screen the app has.
- [ ] Every number, name and claim traces to the owner's material; no `[NEED: …]` left.
- [ ] Slide 1 hooks, slide 2 proves, one idea and 30 words or fewer per slide, one CTA on the last.
- [ ] The CTA asks for an honest action; a comment-keyword funnel only if the owner asked, with the bait warning given.
- [ ] Caption and slides pass the AI-tells pass.
- [ ] No promised views or reach; any expectation you gave the owner follows "What the evidence does not support".
- [ ] `post.json` complete, every reason a pattern with ids or "guess".

Done when the post folder holds the approved slides, `caption.md` and `post.json` with `status: "ready"`.
