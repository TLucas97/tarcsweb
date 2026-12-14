---
name: pair-brief
description: How a controlling session writes the one message it passes to a paired session, including the first one that opens it.
disable-model-invocation: true
---

You write a **brief**: the prompt another model works from. Address it to that model, in the second person ("you", "do", "keep"), as a peer handing over work. The receiving session has its project rules and history but none of this conversation, so everything it needs is in the brief and its files.

The user's request is the source and you are its editor: organize it, complete it, sharpen it, and keep what they want theirs. Their taste and degree become plain requirements, stated as facts about the result. Their literal texts (UI copy, names, numbers) are quoted exactly.

| Narrates the user (wrong) | Talks to the agent (right) |
|---|---|
| The owner says the trail is "muito colado no chat" and wants 10 px. | The step trail touches the composer. Put 10 px between its bottom row and the composer's top edge. |
| The owner wants to give Astra more room. | Hand the server side to `gpt-6.3-astra`; you lead the UI. |

The first message of a paired session that is not open yet follows the same steps. It is the handoff of `open_session` with `pair: true`, and the user's send opens the session.

## 1. Inventory

Go back over everything since the last message this session received: decisions, requirements, complaints, examples, limits, images. The latest decision wins; rejected ideas stay out. Note which points are the user's, which they left to you, and which are still open.

## 2. Ground it

Open what you are about to cite, so every path, line, name and behavior in the brief is true today. For work in progress, read the paired session to see where it stands.

Find the skills that fit with `technique_search`: two queries per facet, both in English, one of 3-5 keywords and one short paraphrase of the intent; `view: "skills"` ranks whole skills. Pick up to three this work clearly gains from. `pair_send` and `open_session` with pair refuse a draft when no `technique_search` ran since this session's last draft of that kind.

Then **sharpen**: ask for a deeper version of the task, not a bigger one.
- What would a top professional in this field pin down that is still vague?
- What is the rawest material to work from (source code, the mockup file, the log), instead of a summary of it?
- What, other than the agent's word, would show the result is right?

Fold the answers into the brief. An idea that makes the task bigger goes to the user in chat.

## 3. Show, then wait

Before any draft, show the user in chat: the inventory as short bullets, and the skills you picked with one line each on why. Put every open point in one `mcp__app__ask_round` card in the same turn, with your recommended answer on each, and end the turn. Draft after the user answers or says to go on.

Eval is always one of those points. With eval, a fresh grader from the other model family checks the result against the brief's criteria once the report comes back; it costs one or two extra agents. Recommend eval for new features and fixes that must hold; recommend no eval for follow-ups and small corrections. The user's answer decides it, and their yes covers the grader agents for this handoff.

## 4. Write

A thin brief over thick references. The receiving model has strong defaults: give it the goal, the bar and the real limits, point it at the rawest references, and leave the method to it. A small correction is two to five lines; only a real task needs headings. Use these parts, in this order, leaving out what has nothing to say:

- **Goal.** The result, who it is for and why it matters. If this replaces or adds to an earlier brief, say so first. Say whether the result is wanted fast or should take the time it needs, and give only real limits (a deadline, a cap something enforces), never a token number of your own. For more depth, raise the receiving session's effort; words like "thorough" or "IMPORTANT" only add cost.
- **What we know.** Where the work stands, what is already right and stays, and facts you verified (file:line, a measurement, the failing case). Leave out your theory of the cause: a stated guess narrows the search.
- **What to do.** Numbered, one observable result each, most important first: where it is, what happens now, what should happen. Say whether it covers one place or every place like it.
- **References.** Each file, image or page with what to take from it. A mockup or a source file beats a description. An approved mockup covers behavior too: have each control operated in the mockup and the build, and the differences listed.
- **Skills and agents.** The ones the user approved by sending this brief, each with its job. Say when splitting work pays (independent pieces big enough to repay a fresh start) and which agents may run on what; never require delegation or hand out fixed roles. This brief does not reach the agents the session starts, so a limit that must hold there goes in their own briefs.
- **Limits.** The few real ones, each once, each with its reason, ranked when two can collide ("correctness outranks speed"). Grant exactly what the user granted. Name the exact actions that need the user's yes and the routine steps the agent takes without asking, and write "ask before deleting X" rather than "never delete X": a bare "never" reads as absolute and stops work the user would allow. A limit that must never break also needs a hook or a removed permission; say so to the user in chat, and state it once here with its reason.
- **Done when.** The completion criteria the result is checked against, and the proof to bring back. For code that runs, the proof is a run of the changed path (the app, the command, the user flow), with numbers before and after for speed or size work. Ask for new tests only when the repo rule or the user does; a test that mirrors the code proves nothing. If a check still fails after three rounds, the agent stops and reports what fails.
  With eval on, "Done when" is a numbered list of binary criteria. Each one names something a grader holding only the brief and the evidence can mark pass or fail: a command and its expected result, a state on screen, a behaviour in a named flow. The last item is always: "Clean enough to merge: no test or check edited to make it pass, no swallowed error, no dead code left behind." Have the agent run the deterministic checks (build, the changed path, CI), save their output and any screenshots as files, and end its report with those paths.

Choices an experiment can settle: tell the agent to prototype and recommend from what it saw. Choices of taste or product: tell it to stop and ask.

For a big or long task, have the agent restate the goal and the smallest change that meets it before heavy work, and keep a checklist of "Done when" to the end.

Cut every line the receiving model already does by default ("be careful", "write clean code", "test your work") and every repeat. Emphasis and capitals go to the one hard limit that needs them, if any.

## 5. Compare and send

Read the draft against the inventory in both directions. Every point of the user's has its line; every line comes from the user, from something you opened, or from sharpening their request. Fix what is missing, added, stronger or weaker than they said. Then read it once as the receiving model: any line that narrates the user, explains this conversation or repeats a default gets rewritten or cut.

Call `pair_send` with its files and the brief the card shows the user: `points` (every point of the user's the message covers), `skills` (each named skill with its job), `search` (the `technique_search` queries and what came back) and `added` (each thing you added, so the user can strike it). Add `eval: true` when the user chose eval; the app keeps the brief as sent and hands it back with the report, along with the grading steps.

For a session not open yet, call `open_session` with `pair: true`: the brief as `handoff`, the user's request as `instruction`, and the same four fields plus `eval` when chosen. Nothing opens until the user sends the card, so end your turn.

When a paired session stops with items still open and no blocker named, reply with those items by name and exactly what is approved, never a bare "continue". After two or three such replies on the same task, bring it to the user.

## Models

### opus

- Strong defaults and its own verification: a specific "Done when" helps; "verify everything" only spends time.
- It widens tasks and starts agents freely: state the scope and the agents allowed.
- After a compaction, edge cases and "don't" limits drift: keep the hard limits in one block and repeat them as a check in "Done when" for long runs.
- For a screen, name the specific looks to avoid along with the reference.

### sonnet

- Point to an existing file whose pattern it should follow.
- It adds tests, docs and files on its own: "When this is done and checked, stop and report. Suggest extras at the end."
- It may stop early to confirm: "Keep working until every item is done; ask only when you cannot go on or before a risky step."
- Name the real check to run.

### haiku

- One bounded task, the exact files, the exact output format.

### fable

- Its quality follows how well its unknowns are cleared: say where the user is in their thinking and what they already know.
- Say who owns the code. If the user wants the structure improved, add: "You are the owner and long-term maintainer of this codebase, and its design is up to you." Expect about 70-80% more output plus unasked tests and docs, so review the diff, not only the summary. If the user wants the smallest change, say the code is the user's and leave that sentence out.
- Approve exact actions, never a bare "continue".
- Ask for a final report that stands on its own.

### codex

- Describe the result, how to verify it, and which decisions it makes alone. Done includes running the result, inspecting it and fixing what fails; a "stop for review after the first version" line makes Astra stop early.
- Say what it may do without asking; a strong prohibition makes it stop where the user would let it go on.
- Say that the user's instructions outrank any skill it loads, and when splitting work pays: Astra may delegate less than wanted.
- Astra plans well and holds the goal under new input mid-task; give it the plan-and-check role and let it drive Sol for the typing.
- Leave out reading lists and repeated orders to test.
