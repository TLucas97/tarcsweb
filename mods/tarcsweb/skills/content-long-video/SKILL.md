---
name: content-long-video
description: Make a landscape video (16:9, 1920×1080) about an app, such as a YouTube video, a product demo or a feature walkthrough, from real screen recordings, with the title and thumbnail first, an approved outline with chapters, narration, captions, a HyperFrames render and a description, saved as a post folder. Use when the owner asks for a YouTube video, a demo, a walkthrough or anything horizontal over about a minute. A vertical clip goes to content-short-video; an audio-only piece to content-audio; a week of posts to content-strategy.
---

Make one long video the owner approves at the title and thumbnail, the outline, the narration and the cut. The app appears only through real captures and recordings.

The [content reference](../content-reference/REFERENCE.md) holds the preset, the H3 Flex rule, the tool stops, the post folder, the copy rules and the long-video patterns. Cite a pattern with its mark and ids whenever you use it to argue a choice. Load the `hyperframes` skill before step 6.

When `content-strategy` sends you a post brief, skip every question that brief already answers.

## 1. Project

Call `content_project`. Read `brand.md` and `strategy.md` when they exist. Note `savedVoices` and the spend left per provider.

Done when you can name the brand's look and voice, the pillar, the voices on hand and the money left.

## 2. Brief

One `ask_round` with up to five questions, each with your recommended answer:

| Question | Kind |
| --- | --- |
| Goal: explain a feature, launch, tutorial, or build-in-public update | choice |
| Audience and what they already know | text |
| The one message, in one sentence | text, with your suggestion |
| Real recordings and screens | path, or `ask_upload`; for a web app, offer to record flows in the Browser panel |
| Voice: a saved voice, the owner's own narration, or captions only | choice |

Done when the one message is a sentence the owner accepted and you know where every recording comes from.

## 3. Title and thumbnail

Make these before the outline: the first sentence will echo the title and the first shot will echo the thumbnail (converging).

- Write 3 title options with the copy rules. Each promises only what the video shows.
- Build the thumbnail at 1280×720 (convention) from a real capture composed on the brand background, with the title words as real text. A `content_image` or `generate_image` background is fine; generated UI is not.
- Show the options with `show_image` and let the owner pick with `ask_round`.

Done when the owner picked one title and one thumbnail.

## 4. Outline and script

Write the outline as chapters, each with its time, picture, narration and on-screen text:

- The first 30 s: talk in the first second, echo the title, show the payoff early, open a loop the video closes later (converging).
- A demo follows what it does, the problem it solves, how it works, CTA [Y10, single].
- Show what the narration names and change something on screen often (converging); [Y7] puts it at every 10 s.
- Let the content set the length. The reference has no ideal length; say so if the owner asks.
- Every claim traces to the owner's material; a missing fact is a `[NEED: …]` the owner fills.
- List the paid steps and their estimates at the end.

Ask for approval with `content_review`: the outline, the script and the paid steps in `text`, no candidates. The owner approves, or sends a note with changes.

Done when the owner approves the script and the paid steps. No paid job runs before this.

## 5. Narration and picture

**Narration** (skip for captions only or the owner's own voice):

1. A voice from `savedVoices`, or `content_voice_design` or `content_voice_clone` (always waits for Approve). Clone only a voice the owner has the right to use.
2. One `content_voice` job per chapter, so a fix redoes one chapter. Draft with the default model; offer `eleven_multilingual_v2` for the final.
3. `content_review` with `pick: true` when a chapter has takes to compare; apply comments anchored to audio ranges.
4. `content_transcribe` with `words: true` on each final chapter for caption timings.

**Picture**, under the H3 Flex rule:

1. Real recordings carry the demo. Zooms, callouts and highlights are HyperFrames layers over them.
2. Stills are composed into 1920×1080 first, then moved by the camera in HyperFrames.
3. `content_video` only for shots code cannot fake: composed still as `imagePath`, `aspect: "16:9"`, a prompt that moves only the camera and the surroundings. Every video job waits for Approve. Check every UI frame for invented elements and garbled words; either one cuts the shot.

Done when every chapter has its picked narration and picture sources.

## 6. Render

- Build the HyperFrames project at `<post folder>/hf/`, 1920×1080, 30 fps, one sub-composition per chapter. Copy the picked assets into its `assets/`.
- Captions from the word timings as HTML text. Sound effects only on visible actions (`content_sfx`); a music bed (`content_music`, up to 600 s) under the voice. Mix to about -14 LUFS (convention).
- Run the hyperframes check and review loop, open the preview for the owner, and render only after the owner approves it. `content_import` the render and `content_review` it, so notes come back anchored to video times; fold them in and import the next render with the same `assetId`.

Done when the owner approves the rendered `video.mp4` in the post folder.

## 7. Description and save

Write `caption.md` as the video description: a first line that restates the title's promise, the value in plain words, chapters with timestamps from the final render (converging as practice), one CTA. Hashtags at most 3 or none [T2, single]. Save the thumbnail as `thumbnail.png`. Write `post.json` with `preset: "long"`, `platform: "youtube"`, the chosen title as `hook`, the asset ids and a suggested time whose reason is a pattern with ids or "guess". Set `status` to `ready` after the owner approves.

## Checklist

- [ ] Every screen is a real capture or recording of the app; no generated frame shows invented UI or garbled text.
- [ ] The first sentence echoes the title and the first shot echoes the thumbnail.
- [ ] The opening loop closes before the end.
- [ ] Every claim traces to the owner's material; no `[NEED: …]` left.
- [ ] Chapters in the description match the render's real times.
- [ ] No promised views or retention.
- [ ] Every paid job went through its card; nothing slipped around the cap.
- [ ] `post.json` complete.

Done when the post folder holds the approved `video.mp4`, `thumbnail.png`, `caption.md`, `post.json` with `status: "ready"`, and the `hf/` project.
