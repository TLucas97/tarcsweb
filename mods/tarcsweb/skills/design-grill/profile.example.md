# Design profile

Copy this file to `~/.config/tarcsweb/design-profile.md` and fill in what is yours. The design-grill skill reads it at the start of a session; every section is optional. Name API keys by their environment variable only, never their value.

## Work

What you build, so the grill knows the platform and the look before asking.

- <project>: <platform and stack>. Look: <colors, type, mascot, motion language>.

## Tools

One line per media tool: what it makes, how the agent reaches it, and what it costs.

- Images: `mcp__app__generate_image` (Codex image quota)
- Voice: <provider>, key in `$VOICE_API_KEY`, <plan and limits>
- Video: <provider or "code only">

## Lenses by scale

The skills to reach for first at each scale; they break ties in the skills ranking. Leave out a scale to let the agent choose.

- Component: <skill>, <skill>
- Flow: <skill>
- Motion: <skill>

## Taste

Rules every mockup and decision follows.

- <e.g. mouse-first: every flow works by click; shortcuts are extra>
- <e.g. copy in pt-BR, informal>

## Decisions

Rules from past grills, added after you approve each one. One line each: the rule, then the grill and date.
