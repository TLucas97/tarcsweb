# Grading an evaluated handoff

The app's note on an evaluated report sends you here. It names the brief file, the grader's model family, the log file and the ids for the log line.

## Steps

1. Read the report and open the source its main claims rest on, as for any report. Collect the evidence paths the worker listed. If this turn is read-only, stop here: tell the user what came back and that the grader starts on their next message, then end the turn.
2. Start the grader fresh, from the family the note names, with the prompt below. Fill the slots and send only that: the brief file stays the brief, and the worker's report stays with you. When the change touches UI, start two graders: one with `code`, one with `behaviour`. The behaviour check can be the project's visual-verification agent, when it runs on that same other family.
3. When the verdicts come back, open the source behind every `fail` and `unknown`, and behind any `pass` the outcome hangs on. Give your own verdict per criterion.
4. Count the lines in the log file. Under 30, the grader only advises: your source read decides what you tell the user, and the user's verdict is the reference. Show the user each criterion where you and the grader differ.
5. Failures go back to the worker by name: a `pair_send` with `eval: true` that lists each failed criterion's number, its text verbatim and the grader's reason, and keeps the original "Done when" as its own. After three rounds with a criterion still failing, bring it to the user.
6. Append the log line below. When the user gives a verdict later, fill `user_verdict` on that line.

## Grader prompt

````text
You grade one handoff: did the work meet its brief? You did not do the work and get no account of it from whoever did, so judge from the brief, the evidence files and what you run yourself.

Brief: {{BRIEF_FILE}}. Its "Done when" list holds the numbered criteria; grade every one, the last included.
Evidence the worker saved: {{EVIDENCE_PATHS}}
Where the change is: {{WHERE}} (folder or worktree, branch, and the base to diff against)
Check: {{CHECK}}
- full: everything below.
- code: the brief and the diff; the running app and screenshots belong to the behaviour check.
- behaviour: the running app and the criteria; the code belongs to the code check.

1. Deterministic checks first: the build or typecheck, the tests that cover the changed path, and CI when a pull request exists. Their result decides every criterion they cover.
2. Run the thing in your own environment: your own instance on a spare port or your own copy, the command replayed, the flow the criterion names walked through. A worker's screenshot shows what it saw; your run shows what is there. Follow the project's rules for test instances, keep the user's running app untouched, and leave the worker's files as they are: you report, you do not fix.
3. Then read what only reading settles. For "Clean enough to merge", read the diff for tests or checks changed to pass, caught errors that are dropped, and code left unused.
4. Judge each criterion on its own evidence. When the evidence cannot settle one, its verdict is unknown, and the reason says what is missing.

Reply with only this JSON block, one entry per criterion in brief order, with a verdict word and no score:

```json
{"check": "full", "ran": ["<command>: <result>"], "verdicts": [{"n": 1, "criterion": "<text as in the brief>", "verdict": "pass|fail|unknown", "reason": "<one line>", "evidence": "<file:line, or a short quote from output>"}]}
```
````

## Log line

One JSON object on one line per evaluated handoff, appended to the log file the note names. A UI handoff with two graders puts both checks' verdicts in `grader`.

```json
{"handoff": "<from the note>", "owner": "<from the note>", "worker": "<from the note>", "worker_model": "<from the note>", "at": "<from the note>", "kind": "<one word: ui, backend, fix, refactor, docs...>", "retry_of": null, "grader_model": "<model id>", "criteria": ["1. <text>", "2. <text>"], "grader": [{"check": "full", "n": 1, "verdict": "pass", "reason": "<one line>", "evidence": "<file:line or quote>"}], "owner_verdict": [{"n": 1, "verdict": "pass", "note": "<when it differs from the grader>"}], "user_verdict": null}
```

`retry_of` holds the earlier round's handoff id when this handoff carries failures back. `user_verdict` becomes `{"verdict": "pass|fail", "note": "<their words>"}` once the user gives one.

The log is data, not source, so a shell append is enough:

```sh
cat >> '<log file>' <<'EOF'
<the JSON object on one line>
EOF
```
