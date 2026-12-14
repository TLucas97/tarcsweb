---
name: content-short-video
description: Make a short vertical video (9:16, 1080×1920, for Reels, Shorts or TikTok) about an app from its real screens, with an approved shot list, optional voice, captions, sound, a HyperFrames render, a caption and one CTA, saved as a post folder. Use when the owner asks for a reel, a short, a TikTok or a vertical clip. A YouTube or demo video in 16:9 goes to content-long-video; a still swipe post to content-carousel; a week of posts to content-strategy.
---

Make one short video the owner approves at the script, the takes and the cut. The app appears only through real captures; generated video adds camera motion and surroundings, never UI.

The [content reference](../content-reference/REFERENCE.md) holds the preset and safe zones, the H3 Flex rule, the tool stops, the post folder, the copy rules and the hook, format and pacing patterns. Cite a pattern with its mark and ids whenever you use it to argue a choice. Load the `hyperframes` skill before step 6; it covers frame 0, the first 2 seconds, captions, sound and the render loop, so this skill does not repeat them.

When `content-strategy` sends you a post brief, skip every question that brief already answers.

## 1. Project

Call `content_project`. Read `brand.md` and `strategy.md` when they exist. Note `savedVoices` and the spend left per provider.

Done when you can name the brand's look and voice, the pillar, the voices on hand and the money left.

## 2. Brief

One `ask_round` with up to five questions, each with your recommended answer:

| Question | Kind |
| --- | --- |
| Goal: save, share, follow, or try the app | choice |
| The one message, in one sentence | text, with your suggestion |
| Format: screen demo with voice, list with on-screen text, founder talking head, or app demo | choice; the reference gives each one's mark |
| The real screens or screen recordings | path, or `ask_upload` |
| Voice: a saved voice, the owner's own recording, or text only | choice |

Done when the one message is a sentence the owner accepted and you hold every capture the script needs.

## 3. Script

Write a shot list before any paid step:

| Time | Picture | On-screen text | Voice line | Sound |
| --- | --- | --- | --- | --- |

- The point lands in the first 1-3 s (converging). The picture carries the hook with the sound off (captions converging).
- Cut dead space, then cut 20% more (converging).
- Propose a length from the message; most big posts in the samples ran under 35 s, with no controlled test behind it. Say that when you propose.
- Every claim traces to the owner's material; a missing fact is a `[NEED: …]` the owner fills.
- List the paid steps and their estimates under the table.

Optionally show key frames as a `render_ui` strip at 1080×1920. Ask for approval with `content_review`: the script and the paid steps in `text`, no candidates. The owner approves, or sends a note with changes.

Done when the owner approves the script and the paid steps. No paid job runs before this.

## 4. Voice

Skip when the piece is text only or uses the owner's own recording.

1. Pick a voice from `savedVoices`. With none, offer `content_voice_design` (a voice from a description) or `content_voice_clone` (always waits for Approve). Clone only a voice the owner has the right to use, and never make a real person say words they did not say.
2. `content_voice` with the approved lines. Draft with the default model; offer `eleven_multilingual_v2` (twice the price per character) for the final take.
3. With two or more takes, `content_review` with `pick: true`; apply comments anchored to audio ranges.
4. `content_transcribe` on the chosen take (or the owner's recording) with `words: true`: the word timings drive the captions.

Done when one voice file and its word timings exist and the owner picked the take.

## 5. Picture

Follow the H3 Flex rule for every shot that shows the app:

1. Compose each real capture into a 1080×1920 frame on the brand background, with the words and the product inside the safe band.
2. Move the camera in HyperFrames first. That is exact and free.
3. Use `content_video` only for a shot code cannot fake: pass the composed still as `imagePath`, `aspect: "9:16"`, whole seconds from 3 to 15, and a prompt that moves only the camera and the surroundings. Every video job waits for Approve; give the owner the estimate before you submit.
4. Check every generated frame that shows UI. An invented element or a garbled word cuts the shot.
5. With two or more clips for one shot, `content_review` with `pick: true`; apply comments anchored to video times.

Done when every shot in the script has its picked source.

## 6. Sound and render

- Sound effects only on visible actions (`content_sfx`, 0.5-30 s), a music bed with `content_music` when the piece wants one. The reference has no evidence on music or sound for app clips; say so if the owner asks what works.
- Build the HyperFrames project at `<post folder>/hf/` at 1080×1920, 30 fps. Copy the picked assets into its `assets/`. Captions come from the word timings as HTML text inside the safe band. Mix to about -14 LUFS (convention).
- Run the hyperframes check and review loop, open the preview for the owner, and render only after the owner approves the preview.
- `content_import` the render, then `content_review` it so notes come back anchored to video times. Fold them in, render again and import with the same `assetId`.

Done when the owner approves the rendered `video.mp4` in the post folder.

## 7. Caption and save

Write `caption.md` with the copy rules: the hook in the first line (convention), one CTA, at most 3 niche hashtags or none [T2, single]. When the video has realistic generated footage, tell the owner to set Instagram's AI label [X12, single, unverified]. Write `post.json` with `preset: "short"`, the platform, the hook, the asset ids and a suggested time whose reason is a pattern with ids or "guess". Set `status` to `ready` after the owner approves.

## Checklist

- [ ] Every screen in the video is a real capture of a screen the app has; no generated frame shows invented UI or garbled text.
- [ ] All on-screen words are HTML text from the approved script.
- [ ] The point lands in the first 1-3 s, captions are burned in, dead space is cut.
- [ ] Every claim traces to the owner's material; no `[NEED: …]` left.
- [ ] The CTA asks for an honest action; bait only if the owner asked, with the warning given.
- [ ] No promised views; expectations follow "What the evidence does not support".
- [ ] Every paid job went through its card; nothing slipped around the cap.
- [ ] `post.json` complete.

Done when the post folder holds the approved `video.mp4`, `caption.md`, `post.json` with `status: "ready"`, and the `hf/` project.
