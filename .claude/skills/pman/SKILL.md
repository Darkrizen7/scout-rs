---
name: pman
description: Start a pman ticket in this session (`/pman APP-31`, or `/pman` to choose among the ready ones). Run when the user types /pman or asks to handle a ticket.
---

# /pman: start a ticket

Argument: a ticket (`APP-31`), a project (`APP`) or nothing. The repository's `CLAUDE.md` gives the workspace and
project keys.

1. No ticket given: `pman ticket list --project APP --status todo` for the project (or each one of `CLAUDE.md`),
   then `AskUserQuestion` with those tickets (label: key and short title). The user chooses; none chosen: stop.
2. `pman start KEY`, then do what the block it prints says: it holds the spec, the worktree to work in and the
   next step. Implement it yourself.

`pman start` replaces the repository's `## Delivery` rule for that ticket: after `pman handoff`, the runner reviews,
asks the user to validate and merges. Errors carry a `hint`: follow it.
Installed and updated by `pman init`: do not edit it here (an edited copy is no longer updated).
<!-- pman init: c39a124157fb5533 -->
