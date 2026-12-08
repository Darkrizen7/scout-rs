---
name: pman-assist
description: Plan and manage pman tickets and batches (create, split, edit, link, compose a batch) and explain why a ticket or batch is stuck. Run when the user types /pman-assist or asks to plan work or why a batch stopped.
---

# /pman-assist: planning and help

The repository's `CLAUDE.md` gives the workspace and project keys. `pman <command> --help` details every option.

| Need | Command |
| --- | --- |
| Read | `pman ticket list --project APP`, `pman ticket show APP-1` |
| Write | `pman ticket create --project APP --title "…" --description-file -`, `pman ticket edit APP-1 …`, `pman ticket move APP-1 todo` |
| Order | `pman ticket link APP-1 --blocks APP-2` |
| Remove | `pman ticket delete APP-1` (trash), `pman ticket restore APP-1` |
| Batch | `pman batch new <slug> APP-1 APP-2 [--mode parallel] [--start]`, `pman batch status <slug>`, `pause <slug>`, `retry <slug> APP-1 [--model opus]`, `skip <slug> APP-1`, `cancel <slug>` |
| Explain | `pman why APP-1`, `pman why batch/<slug>` |

## Planning

Done when each ticket can be executed as is by its model, with nobody rereading it.

1. Read the code concerned and `docs/CODE.md` (if present); copy into a ticket the rule that applies to it.
2. Each ticket: context, what to change, acceptance criteria that can be checked.
3. Set on each: `--field "AI Model=haiku|sonnet|opus"` and `--field "AI Category=1|2|3"` (1 mechanical, 2 medium
   feature, 3 architecture: adds a review). Unknown field: `pman project setup-agent APP`.
4. Record every dependency with `--blocks`: the batch order follows them.
5. Label `Validation` the tickets a human must try.

## Rules

- Ask the user before `delete`, `cancel`, `skip` and before starting a batch. A started batch is cancelled only with
  `--confirm`, after their yes.
- A ticket in an active batch has its status set by the runner: act on the batch.
- To explain a state, run `pman why` first and quote its cause. Errors carry a `hint`: follow it.

Installed and updated by `pman init`: do not edit it here (an edited copy is no longer updated).
<!-- pman init: 97e3470cb72e5ea3 -->
