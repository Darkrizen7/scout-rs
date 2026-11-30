---
name: pman
description: Handle the repository's pman tickets with the `pman` CLI - pick, claim, specify, delegate to Sonnet or Haiku subagents, review, deliver, record tokens, request human validations. Workspace, projects and repository rules are in its CLAUDE.md. Run when the user types /pman (e.g. `/pman`, `/pman APP`, `/pman APP-31`) or asks to handle a ticket.
---

# /pman: handle tickets

Argument: a ticket (`APP-31`), a project (`APP`) or nothing (all the repository's projects). This is the only
situation where Claude launches subagents without an explicit request.

**Nothing repository-specific in this skill.** Read the repository's `CLAUDE.md` first: workspace and project keys
("Tickets (pman)" block written by `pman init`), delivery rule (`## Delivery`), prohibitions; checks are in
`.pman/checks.toml`. Its rules take precedence. **No default delivery**: if `## Delivery` is missing, empty or
`TODO`, stop before claiming anything, ask the user (`AskUserQuestion`: commit and push to the main branch / branch
+ pull request / changes left uncommitted for the human), then offer to write the answer into that section.
Installed and updated by `pman init`: do not edit it here (an edited copy is no longer updated).

## The CLI (`pman --help`; `--json` to parse)
- Workspace from `PMAN_WORKSPACE` (`.claude/settings.json`); if missing, prefix `PMAN_WORKSPACE=<slug>`.
- Identity: bot **claude** (token in the keyring: never read, display or forward it); the reference human is
  `human` in `~/.config/pman/config.toml`.
- Errors are JSON on stderr with a `kind` and a `hint`: follow the hint. Exit code 6 = workflow refusal.
- Read: `task show KEY`, `task list --project APP --status todo`, `agent mine`, `agent next [--project APP]`.
  After a cut or a compaction: `agent resume [KEY]` gives the state and the next step; do not re-derive it.
- Cycle: `agent claim KEY` (returns the whole context: do not re-read the ticket) → `agent start KEY [--branch]`
  (note `started_at`) → `agent check KEY` → `agent finish KEY [--review] --file - --usage-since <started_at>` or
  `agent request-validation KEY --title … --file - [--screenshot img.png]… --usage-since <started_at>`.
  `agent release KEY --reason …` gives a ticket back.
- Create: `task create --project APP --label Feature|Fix --title … --description-file -`;
  link: `task relate KEY --blocks|--blocked-by|--relates KEY2`.

## 1. Choosing the ticket (always by the user)
- Argument = a ticket: `agent claim` it (refused if not eligible).
- Otherwise `agent next` (each project of CLAUDE.md), then a single `AskUserQuestion` (`multiSelect: true`) with
  the eligible ones in order; label = key + short title, description = priority · planned category (e.g. "High ·
  Haiku, direct instruction"); at most 4 options × 4 questions, name the others in the text. None ticked: stop.
- To classify, read the description and a few targeted `grep -n`; heavy exploration goes to the subagent.

## 2. Classification
| Category | When | Examples |
|---|---|---|
| **Haiku, direct instruction** | mechanical, well-delimited change | remove a field from a form |
| **Sonnet, writes its own spec** | medium feature, a single module, follows an existing pattern | new filter modelled on an existing filter |
| **Claude writes the spec, Sonnet codes** | architecture, several modules or crates, contract between components | cache, new exchange format |
| **No delegation** | decision that belongs to the user | ask the question (comment + AskUserQuestion) |
A tiny ticket: doing it yourself often costs less than a subagent (which re-reads `CLAUDE.md`).

## 3. Spec (categories 2 and 3)
About fifteen lines in the scratchpad (never in the repository): goal, files concerned, constraints, acceptance
criteria, **Expected tests** (which test, which file, what it asserts), what must not be touched. In category 2
the subagent writes it first and recalls it in its report. Check commands are **copied from the repository's
CLAUDE.md**, never assumed (a `cargo fmt` on an unformatted repository rewrites dozens of files out of scope).
Name code by symbol (`workflow::finish`, `AgentCmd`), never by line number.

## 4. Delegation (sequential, one ticket at a time)
1. `agent claim KEY`, then `agent start KEY`, with `--branch` from the up-to-date main branch when the delivery
   rule asks for a branch (even for a tiny ticket you do yourself). Never change code on the main branch then.
2. `dev` agent (`.claude/agents/dev.md`, `model: haiku` or `sonnet`) with only: instruction or spec, ticket key,
   repository, known files and symbols, acceptance criteria. Never the roadmap nor the history. Several small
   Haiku tickets can share one agent (SendMessage after each branch change).

## 5. Review (Opus: stay sober)
- Category 3: `reviewer` agent (`.claude/agents/reviewer.md`, read-only) with only the spec path, the ticket key
  and the repository. Blocking findings go back to the **same** dev agent (SendMessage), or justify rejecting
  them in the report. Categories 1-2: you review.
- `git diff --stat`, then the targeted diff, compared with the spec. No full-file review.
- Then `pman agent check KEY` yourself (never trust the subagent's report); rerun after any change. If it warns
  that no test changed, add the expected tests or justify it in the report.
- `git status --short` lists only files within the scope; otherwise understand why before delivering.
- Problem: remark back to the **same** agent. Haiku stuck twice: switch to Sonnet.

## 6. End of ticket
- Deliver exactly as `## Delivery` says. Commits by Claude: subject `APP-31: …`, body = why, attribution. With a
  pull request: `git push -u origin <branch>`, `gh pr create` (body: summary, how to test,
  `pman: APP-31 (<ticket link>)`), review traced as `gh pr comment`; merge only if the rule entrusts it to Claude.
  Never `--force`, never `--no-verify` (fix the code instead). No commit by the subagent.
- Rule forbids commits by Claude: leave the changes uncommitted, summarize them, `agent finish KEY --review`.
- `agent finish` report text: what was done, how to test, limits, PR link (the CLI adds tokens and quota). Fix
  after review: an extra `agent report KEY …`. `--skip-checks "<reason>"` only when the repository has no checks.
- Human validation needed (UI, rendering, real usage, decision): first prepare the test environment (build,
  server restarted, per CLAUDE.md), then `agent request-validation` with precise steps, environment and expected
  result (never "check that everything works"). For a UI ticket, capture the screens with Playwright (the
  repository's e2e setup, otherwise `npx playwright screenshot <url> <file.png>`), files in the scratchpad,
  passed with `--screenshot`. The human accepts by moving it to **Done**, refuses by putting it back in **Todo**
  with a remark (resume it then). Once Done: `agent deliver KEY`, commit per the delivery rule, then
  `git branch -D` the ticket's branch. **Also say it in the conversation**: why, what to check, how, expected
  result, ticket link.
- Start again from the up-to-date main branch; other tickets can progress during a validation.
- Work discovered along the way: `task create` (+ `task relate`), no widening of the scope.
- Blocker or ambiguity: `task comment KEY --file -` with the precise question, `agent release`, next ticket.

## 7. Summary for the user
Per ticket: branch, PR link (or uncommitted files), what is done, validations requested (key + link),
corrections after review.

## Limits
The saving comes from the explore / modify / compile loop on a cheaper model. The quota (5 h / 7 d) is
account-wide: the per-ticket gap is approximate. Nobody sees the rendering: human validation of the UI remains
essential.
<!-- pman init: 3477feafcc0f164c -->
