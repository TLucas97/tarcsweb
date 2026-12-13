# Content reference

Shared reference for the `content-*` skills. Labels like [T2] identify the same source across patterns. They are internal cross-references, not public citations.

## Marks

Every pattern carries one mark. Pass the mark along when you cite a pattern to the owner.

| Mark | Meaning |
| --- | --- |
| converging | 3 or more independent creators say it. Still a claim. |
| single | 1 or 2 sources say it. |
| numbers | what collected post data shows. Never proof of cause. |
| convention | not from the research; a working default of this app |
| guess | no evidence at all; say "guess" to the owner |

## Claims vs numbers

A claim is what a creator says works. Numbers are what posts show. Keep them apart in every brief, outline, caption plan and strategy note.

- Write "creators say X [ids], converging" or "posts in the sample show Y [ids]". Write "X works" only when the owner's own results show it.
- Numbers from a winners sample (most liked) say nothing about a typical post. The round-1 TikTok pulls were winners only; [TS1] and [TS2] are recent posts sorted by date.
- No sample was randomized. Treat every median as a hint.

## What the evidence does not support

Use this list to turn down promises, including ones the owner asks for.

- **Expected views.** Recent app-marketing TikTok posts: median 842 views, 12 of 20 under 1,000 [TS2, numbers]. Recent hook-tip posts: median 25,423, with winners about 28 times higher [TS1, numbers]. Indie accounts have outliers at 10-30 times their median [T20, T21, numbers]. Tell the owner most posts land near the account's median and about one in ten breaks out. Never set a winner's views as a target.
- **Ideal length** for any format: no controlled test (see Pacing and length).
- **Slide count causing reach**: the slide-count numbers are confounded by account size and bait [IS1].
- **Saves, shares, retention, click-through**: not in the data.
- **Best post time**: one creator says it matters little [T2, single]. Any day or time you suggest is a guess.
- **Hashtags**: one creator says 2-3 niche tags and that they matter little [T2, single].
- **No evidence**: cover frames, trending audio (one caption [T25]), audiograms, music beds, voiceover ads, jingles, meme, before/after and listicle formats, X threads, Reddit.

## Engagement bait

Many "how to go viral" posts ask viewers to copy the link, save, comment 5+ words or comment a keyword [T13, T14, T15, T16], and about a third of the Instagram carousels and reels in the sample did the same. Their comment counts are inflated by the bait: 3,736 comments on 2,270 likes [I5]; 25,157 comments on 20,900 likes [I9]. The numbers show the bait works on the bait post. They do not show it improves reach.

- Write CTAs that ask for one honest action (save, share, try the app). A comment-keyword or DM funnel ("comment APP and I'll send it") is written only when the owner asks for one, and you tell them its numbers are bait-inflated.
- Leave bait posts' comment counts out of every argument.

## Format presets

| Preset | Canvas and file | For | Source |
| --- | --- | --- | --- |
| `carousel` | 1080×1350 (4:5), one PNG per slide | Instagram carousel, TikTok photo mode | single [X8, I4]; I4 is an AI summary, unverified |
| `short` | 1080×1920 (9:16), MP4, 30 fps | Reels, Shorts, TikTok | single [X7] |
| `long` | 1920×1080 (16:9), MP4, 30 fps | YouTube, product demos | convention (HyperFrames default) |
| `audio` | see Audio below | voiceover, podcast clip, audiogram, jingle, SFX | see Audio |

**Safe zones.** `short`: nothing in the top 168 px, every word and the product inside 168-1330 px, only texture below 1330 px, no text under the right-hand button rail (convention, from HyperFrames `references/types/vertical.md`, which holds the detail). `carousel` and `long`: key text inside the center 80% (title-safe), everything inside 90% (action-safe) (convention, from HyperFrames).

**Audio.**

| Item | Value | Source |
| --- | --- | --- |
| Tool output (voice, SFX, music, voice previews) | MP3, 44.1 kHz, 128 kbps | observed: the tools request `mp3_44100_128` |
| Edit master | WAV, 48 kHz, 24-bit | convention (video delivery norm) |
| Loudness for video and social | -14 LUFS integrated, true peak -1 dBTP or lower | convention: HyperFrames sound guide (-16 to -14 LUFS) |
| Loudness for a podcast clip or audio-only file | -16 LUFS integrated | convention: media-use podcast target |
| Music under a voice | about 0.14 volume in HyperFrames, the voice stays clear | convention: HyperFrames sound guide |

## The H3 Flex rule: app UI on screen

Generated video can distort text or invent interface elements when the aspect ratio changes. For app UI, follow these steps.

1. **Compose first.** Place the real capture (bare, or in a phone or desktop frame) on the brand background at the preset's final size, before any animation.
2. **Animate the camera and the surroundings only.** In HyperFrames: push-in, pan, parallax of background layers. With `content_video`: pass the composed still as `imagePath` with the preset's aspect, and a prompt that moves only the camera and the surroundings ("slow push-in, the screen stays static, no new elements").
3. **Real text on top.** Titles, captions, labels and numbers are HTML text laid on in HyperFrames or in the slide, never pixels from a generated frame.

Prefer HyperFrames camera moves on the real capture: exact and free. Spend on `content_video` only for what code cannot fake, such as a hand holding the phone or a real-looking scene around the screen. Check every generated frame that shows UI; an invented element or garbled word cuts the shot (convention).

Screens come from the app: files the owner gives (`ask_upload`), or captures you take in the Browser panel when the app runs on the web. A screen the app does not have, or a feature it lacks, stays out of the piece.

## Tools, cost and approval stops

`content_project` returns `root`, `brand` (brand.md), `strategy` (strategy.md), `voices` and `savedVoices`, `batches`, `assets`, and `providers` with this month's spend and reserve against each cap.

Generation tools return a job id at once and open a job card. The saved paths arrive later in a task-notification: keep working on other steps meanwhile and never poll. Pass `assetId` to save an output as a new revision of an existing asset.

Prices from the tool code on 2026-12-13. The job card shows the real estimate.

| Tool | Limits | Price | Stop |
| --- | --- | --- | --- |
| `content_video` | default Pika H3 Flex 768p, 3-15 whole seconds; other models up to 30 s | H3 Flex US$0.02/s; others US$0.08-0.23/s | every video job waits for Approve; Pika has no free generation tier, so every take costs |
| `content_image` | 1-12 images, up to 12 refs, `aspect` like `4:5` | Ideogram US$0.054, Recraft US$0.042 per image; GPT Image 2 (default) metered by tokens | runs straight under US$0.50 |
| `content_voice` | needs a `voiceId`; flash v2.5 by default | about US$0.04 per 1,000 characters; `eleven_multilingual_v2` about US$0.08 | runs straight under US$0.50 |
| `content_sfx` | 0.5-30 s | US$0.12 per minute | runs straight |
| `content_music` | 3-600 s | US$0.15 per minute | runs straight under US$0.50 (about 200 s) |
| `content_transcribe` | `words: true` gives word timings for captions; output `.json` or `.srt` | US$0.20 per hour | runs straight |
| `content_voice_clone` | samples of a voice | read its tool description | always waits for Approve |
| `content_voice_design` | a new voice from a description; saves audio previews | read its tool description | paid; waits at US$0.50 or more |
| `content_import` | a local image, video or audio (a HyperFrames render, a composed slide, the owner's recording); `assetId` adds a revision | free | runs straight |
| `content_review` | project assets, generated or imported (two revisions of one asset can be compared); `pick: true` for best of N; `text` for the words approved with them, or alone for a text approval | free | blocks until the owner sends; after Stop the card stays open and a later answer arrives as a message; a closed tab cancels it |

- Any job estimated at US$0.50 or more waits for Approve.
- The monthly cap always stops a job and asks the owner to allow going over. Splitting a job or switching provider to slip under the cap needs the owner's say.
- A denied or cancelled job ends that step. Ask what to change before submitting again.
- `content_review` returns the pick and comments anchored to a video time, an image point or an audio range. Act on each anchor. Bring a HyperFrames render or an assembled slide in with `content_import` first, so it gets a revision, shows in the Assets tab and can be reviewed with anchors; after a fix, import the new file with the same `assetId`. `show_image` stays for a quick look (several paths make a gallery; it plays MP3 and WAV too).
- An approval card carries what it approves: a script, outline, caption or batch plan goes in `content_review`'s `text`, never only in a chat message before the card. Choosing a candidate is the approval; comments are optional.
- Other app tools: `ask_round` (briefs and questions), `ask_upload` (screens from the owner), `render_ui` (storyboards, slide outlines), `generate_image` (Codex images, outside the project spend; save the result into the post folder yourself).

## Post folder

Every finished piece lives in a post folder, so a one-off piece is a batch of one dated today (convention).

```
<root>/batches/<YYYY-MM-DD>/<nn-slug>/
  slide-01.png ... | video.mp4 | audio.mp3   final files
  caption.md
  post.json
  hf/                                       HyperFrames project, for video
```

`post.json`:

```json
{
  "platform": "instagram",
  "preset": "carousel",
  "title": "Three ways to log a meal in 5 seconds",
  "pillar": "how-to",
  "hook": "You log meals wrong if it takes more than 5 seconds",
  "files": ["slide-01.png", "slide-02.png"],
  "assets": [{ "assetId": "…", "revision": 2 }],
  "suggested": { "day": "2026-12-16", "time": "18:00", "reason": "guess: no time evidence; one creator says time matters little [T2]" },
  "hashtags": [],
  "status": "draft"
}
```

- `status`: `draft` while you work, `ready` after the owner approves the final, `posted` only when the owner says so.
- `hashtags`: at most 3 niche tags [T2, single], or an empty list.
- `suggested.reason`: one line, either a reference pattern with its ids or the word "guess".
- `caption.md`: the caption exactly as it will be pasted, then a `---` line, then notes: the hook used, where each claim comes from in the owner's material, alt text for each image (convention).

## Copy: captions, on-screen text, CTA

- **Facts first.** Claims come only from the owner's material: brand.md, the app itself, numbers the owner gave. A missing fact becomes `[NEED: …]` in the draft and a question to the owner. An invented stat, user count, rating, quote or testimonial never ships.
- **Three-question gate** for every hook and headline: can the reader picture it, can it be proven true or false, could a competitor post this exact sentence? A line that fails two gets rewritten from the facts.
- **One CTA**: a verb plus what they get ("Save this for your next launch"). "Free", "new" or a platform name only when true.
- **Plain voice**: sentence case, the owner's language, the words their customers use, one or two punchy lines per piece at most.
- **AI tells to remove** before you show any draft: "it's not X, it's Y" reveals, "no X, no Y, no Z" lists, self-answered questions ("The result? …"), stock openers ("In today's fast-paced world", "Say goodbye to", "Unlock"), em dashes, exclamation marks, hype words (seamless, powerful, game-changing, revolutionary).

## Patterns by topic

These hold across formats. Format-specific patterns follow in the next section.

### Hooks

- Get to the point in the first 1-3 s; start talking in the first second. converging [T2, X5, X6, X7, T9, Y7]
- A visual or physical pattern interrupt opens well. converging [T8, T10, T11, T1]. Numbers: 911,534 views [T8]; 174,095 views on a 1,690-follower account [T11] (winners).
- On-screen text can carry the hook. single [T9]
- Interactive or open-question hooks that invite an opinion. single [T5]
- Opener templates ("No one told you about this", "You are doing this wrong", "Watch this before you X"). single [T7]. Borrow the shape, write the words from the owner's facts.
- Copy the structure of a post 5x bigger than your usual, never its words. single [I19]
- Test hooks and formats, then repeat what wins. converging [X3, X2, I19, X13]

HyperFrames covers frame 0 and the first 2 seconds of a video (`references/types/vertical.md`).

### Formats

- Hook list or "save this" list. converging [T6, T7, T9, T10, T11]. Numbers: saves per view 5.1-10.4%, median 6.1%, against 1.3% for [T2, T17] (winners sample).
- Talking head with cutaways, zooms and captions. converging [T3, T4, X6]. Numbers: saves per view 7.6% [T3], 7.1% [T4].
- Screen recording with narration and callouts, 30-60 s, hook in 2 s. single [X7]
- App demo, "I found this app". single [T19, T24]. Numbers: 444k views on a 154-follower account [T19]; a launch update at about 10x that account's usual post [T24].
- Indie founder diary, build in public. converging [T20, T21, I22, T23]. Numbers: median 2,866 views over 30 posts [T20]. Posts that teach beat diary posts on saves: a "$0.30 cost per install" guide had 12,951 views and 736 saves, a day-in-my-life post 997 views and 1 save [T20].
- UGC and creator programs. converging, self-reports [X2, X3, X4, X14, X16, T23]. The numbers inside are company self-reports; [T23] claims 10M views while its own post had 4,519.

### Pacing and length

- Cut dead space, then cut 20% more. converging [T4, X6, T2]
- Fast cuts at the start, clips of 0.4-0.7 s. single [T3]
- Length has no clear winner. Claims: 30-60 s [X7], 90 s or less [X6]. Numbers: 59 Reels by length, up to 15 s median 1.25M plays, 15-35 s 443k, 35-60 s 286k, over 60 s 623k [IS1]; not monotonic, and the shortest bucket is skewed by one copied template [I17, I18]. A 7.6M-follower creator posts 20-35 s [T22]; an indie app account posts 60-100 s at a 2.9k median [T20]. Most big posts in both samples run under 35 s, with no controlled test.

### Captions and CTA

- Burn in captions; many people watch the first seconds muted. converging [T2, X6, Y1]
- A save CTA on list content. converging (see the hook list under Formats)
- A comment-keyword CTA is common on Reels and carousels; its comment counts are bait-inflated. numbers [I5, I24]. See Engagement bait.

### Frequency

- Consistency over volume. converging, claims [T12, X9, X11, I1]. Claimed cadences: once a week [X9], 3 a week with one pillar per day [T12], 2-3 carousels a week [I1].
- Numbers: two small app accounts post 3-4 a week at a 1k-3k median [T20, T21]; a 7.6M-follower creator posts about 4 a day [T22]. No cause shown.
- Start with 3-5 pillars, run a one-month control month, then rank the pillars. single [T12]
- Post the video that feels too low quality. single [T2]

### Common mistakes

- Dead space and repeated points. converging [T4, X6, T2]
- An intro that does not match the title and thumbnail. converging [Y1, Y6, Y7]
- Slide 1 without a hook; slides crowded with text. converging [I8, I11, I12]
- Editing with no purpose. single [T4]
- Comparing hits and flops across formats. Compare within one format: hits at 3x the account median or more, flops at 0.5x or less. single [X13]
- Realistic AI footage without Instagram's AI label; such posts may stop being recommended. single, unverified [X12]
- "New accounts stuck at 200-300 views": conflicting advice [T13, T18 vs T2]; T13 is bait.

## Patterns by format

### Carousel

- Slide 1 carries the whole hook with a specific promise or curiosity; slide 2 proves slide 1 was not a lie. converging [I8, I10, I11, I12, X8]. No numbers measure slide 1.
- One idea per slide, big text, clear hierarchy, at most 30 words a slide; each middle slide makes sense screenshotted alone. converging [I11, I4 unverified, X8, I10]
- The last slide asks for one action: save, share or comment. converging [I12, X8, I10, I4 unverified]. No saves data.
- Slide count: 7-10 claimed [I4 unverified], 8 in a brief [X8]. Numbers: 32 recent carousels ran 4-13 slides, median 9; with visible likes, 7 or fewer had a median of 80 likes (n=7), 8-10 had 2,145 (n=13), 11-13 had 2,653 (n=7) [IS1]. Bigger accounts and bait cluster in 8+, so this shows what popular carousels use, not what causes likes. Default 8 (convention).
- Story or build-up order with a delayed payoff, interactive and seamless slide-to-slide carousels. single each [I13, I6, I9, I14]
- Post 2-3 carousels a week. single [I1]

### Short video

- Reels seem to reward repeating a proven template: the same "set this up for more reach" reel ran on 4 accounts at 3.9M-58.4M plays. single observation [I17, I18]
- Trending audio with niche value. single, caption only [T25]
- Settings and non-follower reach dominate Reels advice: a popular topic, not tested advice [I20].
- Cover frame: no evidence.

### Long video

- The first 30 s decide retention: front-load the hook, start talking in the first second, skip over-explaining. converging [Y1, Y2, Y3, Y4, Y6, Y7, Y13]. No retention data.
- Make the title and thumbnail first; the first sentence echoes the title and the first shot echoes the thumbnail. converging [Y1, Y6, Y7, Y8]
- Open loops and curiosity gaps. converging [Y1, Y6, Y7, Y4]
- Show what you talk about and change something on screen often, every 10 s [Y7]. converging [Y1, Y7, Y4, Y6]. "Top creators change the visual every 1.4-1.6 s in intros" is a claim [Y1], not measured.
- Intro of 10-45 s, 25 s or less for the most popular. single [Y1]
- Show effort early. single [Y1]
- Chapters in the description. converging as practice [Y2, Y5, Y7, Y13, Y10]; no numbers on their effect.
- Demo plan: what it does, the problem it solves, how it works, CTA; record the screen; add annotations and captions. single, a vendor tutorial [Y10]. Explainer order: intro, problem, use case, CTA. single [I23]. Numbers: a 22 s polished SaaS demo had 54,181 views [Y11]; most recent "AI-made demo" tutorials had under 1,000.
- Length: advice videos in one search ran 184-870 s, median about 6 min. Not a measure of ideal length.

### Audio

Evidence is thin.

- A clip of about 15 s worked in one reported case: one 15 s Short got 2.5M views. single, vendor self-report [Y12]
- Hook the first 30 s of a video podcast, lead with the point, feature the guest, state the value. single [Y13]
- Captions help. converging from short-video advice [T2, X6]; nothing audiogram-specific.
- Clip-editing tutorials draw views [Y14]: that shows demand, not what works.
- No evidence on audiograms, music beds, voiceover ads, jingles or sound design.
