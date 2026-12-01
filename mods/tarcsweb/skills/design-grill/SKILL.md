---
name: design-grill
description: Work out a design with the user until the direction is clear, at any scale of UI work - a component, a state, a screen, a multi-step flow, a landing, a motion piece or a media asset. Researches the user's skills and techniques each round, thinks out loud in render_ui mockups, tunes values with ask_prototype, and proposes generated images, audio or video when an asset would help. Ends in a decision, never an implementation. Use when the user wants help deciding how a UI, a user journey or an animation should look, feel or flow, asks for a design grill, or asks for help reaching a design they cannot describe yet.
---

Interview the user until you both share one picture of the design. The user often cannot say yet what they want; you pull it out by showing things and reading the reaction. You find the intent and the options; the user makes every decision. This skill never implements: it ends in a decision, its numbers and a final mockup.

Calling this skill is the user's go to load the skills you pick as lenses.

## 1. Inventory

Before the first question, take stock of what this session can do, in one quiet pass:

- **Profile**: read `~/.config/tarcsweb/design-profile.md` when it exists. Its work, tools, preferred lenses, taste rules and past decisions override the defaults here, and the work section usually settles the platform and the look. The format is in [profile.example.md](profile.example.md).
- **Lenses**: the session's skill list, and whether a technique search tool (`technique_search`) is loaded.
- **Media**: which media tools are loaded (`mcp__app__generate_image`, video or audio tools) and which API keys the profile names are set. Test a key with `[ -n "$NAME" ] && echo set`; its value never enters the conversation.
- **Project**: when the request lives in a repo, its design system, tokens, stylesheet, existing screens and platform. Send a sub-agent when that means reading across many files.

Done when you can name in one line each: the lenses that fit, the media you can offer, and the look you will build in.

## 2. Scale and intent

The first question settles the **scale**, because the scale decides the map. When the request makes it plain, state it in one line instead of asking.

| Scale | The map walks |
| --- | --- |
| Component | its one job, where it lives, its states (rest, press, loading, empty, error, disabled), its input (mouse, touch, keyboard) |
| State | the moment before, what it shows, what it lets the person do next |
| Screen | what the person came for, hierarchy, density, what gets cut |
| Flow | the entry point, each step and what it asks, errors and recovery, the exit, how to come back or undo |
| Landing | the story section by section, the one moment that carries it |
| Motion | what changes, its trigger, interruption, the feel in numbers |
| Asset | what it is for, where it shows, format and length, cost |

Then the **intent**: one sentence the user agrees with on what the thing must make the person feel or do. Every later round is checked against it.

## 3. Rounds

Work a **design tree**: each decision branches into the decisions that hang off it. The **frontier** is every decision whose prerequisites are settled. Each round:

1. **Research the frontier.** For each facet, run the technique search with `view: "skills"` and the round's `scale` twice, both in English whatever language the user writes in: 3-5 keywords, and a short paraphrase of what the user wants. Each hit carries what the skill does, when to pass on it and how it differs from the next hit. Then run the default techniques view inside the picked skill for the concrete move. Without a search tool, read the skill list.
   - Pick at most 2 lenses. Open the round with one line each: the lens, why it fits this facet, and why it beats the runner-up (the hit's "vs" line).
   - Check every pick against the profile: its taste rules and past decisions win over a lens, and its preferred lenses break a tie.
   - A facet whose hits all miss gets new keywords, never a familiar skill as filler. Say when no skill covers it.
2. **Show before you ask.** Build the lowest rung on the ladder below that answers the frontier, applying the lenses.
3. **Ask the frontier** with `mcp__app__ask_round`, after a short prose setup. Each question carries its setup, your recommended option and why, worded so accepting it means "yes". Facts you can look up are never questions.
4. **Fold the answers in.** Drop branches that no longer matter, and say so in one line when the direction changes. A later reaction to a mockup outranks an earlier answer.

Use a lens to challenge, not only to build: when a choice goes against what it teaches, say so and recommend the fix. When two lenses disagree, show both as directions and let the user choose.

A round is done when every frontier question is answered or explicitly parked.

## The ladder

Climb only as far as the question needs.

1. **ui block** (diagram, steps, compare, tree): the order of a flow, the structure, what goes where. Free.
2. **render_ui**: the default for thinking together. One screen, a strip of flow screens side by side, 2-3 directions next to each other, a clickable flow with `interactive: true`. It never blocks the conversation, so use it often, several times a session.
3. **ask_prototype**: only when values must come back: sliders for a feel, a pick between variants, comments pinned on parts. It blocks the conversation until Send.
4. **Generated image** (`mcp__app__generate_image`): a visual direction, a concept code cannot fake, a static asset the product ships.
5. **Audio and video**: an asset the product ships or a mood test (a voice line, a sound, a short clip), made in code (HyperFrames, motion-lab) or through an API from the inventory.

Rungs 4 and 5 spend quota or money: propose them as a question in the round (what, how many, why now, what it costs) and make them after a yes.

Every mockup, on any rung:

- **Real context**: real content and density, the actual screen size, the piece among its neighbours (a toast over its page, a button in its form).
- **Real look**: the project's stylesheet (`styles` on ask_prototype, a `file://` link in render_ui) or its brand colors and type, with its custom controls imitated. Name any raw control you keep in `placeholders` or a caption.
- **Real directions**: they differ on layout, hierarchy, density or motion model, and carry names ("Quiet", "Dense"). Give one prose line per direction on when to pick it and what it costs.
- Carry what the user liked into the next round; after a pick, diverge around it.

## Feeling into numbers

When the user names a feeling ("heavier", "too much"), build an ask_prototype with controls for the few values behind it (stiffness, damping, duration, easing, distance, scale, delay, blur, size). Each control starts at your best guess, shows its value and has a `name`; motion gets a replay button; other picks go through `window.proto.set`. The next prototype starts from the values sent.

## Drawings

When the user can draw it faster than say it (a path, a rough layout), ask for a sketch on the board with "Send to chat", or a picture through `mcp__app__ask_upload`. Describe back what you understood before building on it.

## Ending

Done when the frontier is empty: every branch on the scale's map visited, nothing silently assumed.

1. Show the final mockup.
2. Write the decision for whoever implements it:
   - **Decided**: the intent sentence, the direction and what was rejected, structure and copy, every tuned number, and the assets to produce with their tool and cost.
   - **Mapped to the project**: for each piece, the existing component, token or motion it becomes, and the closest existing screen to copy the finish from. The mockup's raw controls are placeholders, never the spec.
   - **Builder**: the agent or skill from the inventory that fits the build.
3. Ask whether to save the decision and where; outside the repo when the user will not commit it.
4. When a decision reads as a rule beyond this one design (a taste, not a layout), show it as one line and ask whether to add it to the profile's Decisions. Append it only after a yes.

The user decides what happens next.
