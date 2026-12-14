---
name: content-audio
description: Make an audio piece for an app, such as a voiceover, a podcast clip, an audiogram (audio with waveform and captions as a video), a jingle or a set of sound effects, with saved or designed voices, an approved script, takes picked side by side and a mix at a set loudness, saved as a post folder. Use when the owner asks for narration, a voice line, a podcast clip, an audiogram, a jingle, a sound or a voice for the brand. Narration inside a video is made by content-short-video or content-long-video; a week of posts by content-strategy.
---

Make one audio piece the owner approves at the script and at the takes. Say plainly what is known: the research has almost no evidence on audio. Give the owner the few single reports in the reference, call everything else a convention or a guess, and never claim a sound, length or voice "performs".

The [content reference](../content-reference/REFERENCE.md) holds the audio formats and loudness targets, the tool stops, the post folder, the copy rules and the audio patterns with their marks.

When `content-strategy` sends you a post brief, skip every question that brief already answers.

## 1. Project

Call `content_project`. Read `brand.md` for the brand's voice and sound, and note `savedVoices` and the spend left per provider.

Done when you can name the voices on hand, any sound the brand already uses, and the money left.

## 2. Brief

One `ask_round` with up to four questions, each with your recommended answer:

| Question | Kind |
| --- | --- |
| Piece: voiceover, podcast clip, audiogram, jingle, or sound effects | choice |
| Where it plays: inside a video, a feed post, a podcast, the app itself | choice |
| The one message, in one sentence (skip for pure sound) | text, with your suggestion |
| Source: a saved voice, a new voice, the owner's recording, or no voice | choice, or `ask_upload` for a recording |

Done when the piece, its place and its source are settled.

## 3. Voice

Settle the voice before writing for it.

- **Saved voice**: pick from `savedVoices`.
- **New voice from a description**: `content_voice_design`. Read its tool description for inputs and cost, treat it as paid, and let the owner pick among the previews.
- **The owner's own voice**: `content_voice_clone` with clean samples the owner gives. It always waits for Approve.
- Clone only a voice the owner has the right to use. A generated voice never says words a real person did not say, and a guest's clip is never re-voiced.

Done when one voice id is chosen, or the piece needs none.

## 4. Script

Write what will be heard before any paid job:

- **Voiceover**: the lines, with a pause mark where the picture needs time. Read it aloud for length; about 150 words a minute is a convention for pacing estimates.
- **Podcast clip**: from the owner's recording, `content_transcribe` with `words: true` (cheap, runs straight), then propose 2-3 cuts with start and end times. Lead with the point and name the guest [Y13, single]; about 15 s worked in one vendor-reported case [Y12, single]. Say how thin that is.
- **Audiogram**: a podcast clip plus its picture plan: waveform, burned-in captions (converging from short-video advice [T2, X6]), the show's art. Canvas from the `short` preset (convention).
- **Jingle or sound effects**: a prompt per sound with its length and mood, and where each one plays.
- Every claim in spoken copy traces to the owner's material; a missing fact is a `[NEED: …]` the owner fills.
- List the paid steps and their estimates at the end.

Ask for approval with `content_review`: the script and the paid steps in `text`, no candidates. The owner approves, or sends a note with changes.

Done when the owner approves the script and the paid steps. No paid job runs before this.

## 5. Takes

- Voice: `content_voice` with the approved lines; draft with the default model, offer `eleven_multilingual_v2` (twice the price per character) for the final.
- Sound effects: `content_sfx`, 0.5-30 s each. Music or a jingle: `content_music`, 3-600 s; a job over about 200 s waits for Approve.
- Make 2-3 takes when the choice matters, then `content_review` with `pick: true`. Comments come back anchored to audio ranges: redo that range, not the whole piece, and pass `assetId` to save the redo as a revision.

Done when the owner picked every take the piece needs.

## 6. Mix and export

- **Audio only**: mix with ffmpeg when it is installed; master as WAV 48 kHz 24-bit, deliver MP3. Loudness -16 LUFS for a podcast clip or audio-only file, -14 LUFS for social, true peak -1 dBTP or lower (all conventions, from the reference). Measure the loudness and report the measured value, not a heard judgment.
- **Audiogram**: build it in HyperFrames at `<post folder>/hf/` (load the `hyperframes` skill), captions from the word timings as HTML text, then render. Show the preview before the render.
- **For a video**: hand the picked files to the video skill's step that uses them and stop here.
- `content_import` the mixed master and `content_review` it, so notes come back anchored to audio ranges; fold them in and import the fix with the same `assetId`.

Done when the owner approves the final file in the post folder.

## 7. Caption and save

For a post (a clip, an audiogram), write `caption.md` with the copy rules and one CTA. Write `post.json` with `preset: "audio"` (or `short` for an audiogram), the platform, the asset ids and a suggested time whose reason is "guess" unless the reference holds a pattern. Set `status` to `ready` after the owner approves. A voiceover or sound kit for another piece only needs the files and a short `caption.md` note on what each file is.

## Checklist

- [ ] Every voice is a saved voice, a designed voice, or a clone of a voice the owner has the right to use.
- [ ] No real person says words they did not say.
- [ ] Every spoken claim traces to the owner's material; no `[NEED: …]` left.
- [ ] Loudness measured and inside the target; no clipping.
- [ ] Every audio choice you argued carries its mark; nothing called proven.
- [ ] Every paid job went through its card; nothing slipped around the cap.
- [ ] `post.json` complete when the piece is a post.

Done when the post folder holds the approved audio (or audiogram video), `caption.md` and, for a post, `post.json` with `status: "ready"`.
