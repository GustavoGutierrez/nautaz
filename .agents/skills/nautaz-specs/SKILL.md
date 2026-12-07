---
name: nautaz-specs
description: "Trigger: specs, spec workflow, backlog, done, numbering, spec status, plan de ejecución, TDD, test-first, mover specs. Organize Nautaz specs with three-digit IDs, status folders and TDD for critical logic."
license: PolyForm-Strict-1.0.0
metadata:
  author: Nautaz
  # Project-internal: hidden from `npx skills add` (skills.sh).
  internal: true
  version: "1.0"
---

# Nautaz spec workflow

Rules for creating, moving and closing specs in this repository. The index is
`specs/README.md`; this skill is the contract.

## Folder contract

- `specs/` — **active specs**: currently in progress or in stable execution. This is the only place for work being done now.
- `specs/backlog/` — **not started**: pending review, pending a decision, blocked before start, or just an idea. No implementation work here.
- `specs/done/` — **completed and verified specs and ADRs only**. Closed artifacts are immutable except for status/link corrections. Never park runbooks or evidence records here.
- `specs/README.md` — index, not a spec. It lists active, done and backlog specs and the next free ID.
- `docs/` — manuals, runbooks, operation/evidence records and reference material (for example `docs/manual-marca/`, `docs/operacion-y-evidencia.md`). Documentation without a spec/ADR lifecycle belongs here, not in `specs/done/`.
- A completed evidence record is **documentation, not a done spec**. Put it in `docs/`. Documentation does not consume a spec ID; a number used by a doc that moves out can be assigned to a real spec.

An empty active `specs/` is valid: it means nothing is being executed right now.
Do not use the active folder as an archive or as a todo list.

## Numbering and names

- Three digits, zero-padded: `001`, `002`, ... `999`.
- File name: `NNN-kebab-case.md`. One spec per file.
- Assign the next free number when the spec is created. Never reuse, renumber or reorder.
- The ID is immutable across `backlog -> active -> done` moves.
- The title must include the ID: `# NNN — Título`.
- New IDs continue after the highest existing ID; current next free ID is in `specs/README.md`.

## Status banner

Every spec starts with an explicit status banner:

```markdown
> **Estado:** backlog | in-progress | done — YYYY-MM-DD — evidence or blocker.
```

Transitions:

1. Idea, open question or decision pending -> `specs/backlog/`.
2. Ready to execute and dependencies satisfied -> move to `specs/` and set `in-progress`.
3. All acceptance criteria and tests/evidence pass -> move to `specs/done/` and set `done`.
4. Blocked mid-execution -> keep it in `specs/` with the blocker, or return it to `backlog/` if work stops. Never mark it done with open blockers.
5. A completed spec is not reopened in place. A new scope gets a new ID; the old spec stays in `done/`.
6. **Audit `specs/` whenever specs are touched** (and when asked): `specs/` holds only work really in progress. For each spec there, close it if every acceptance criterion has evidence, **even if its banner still says `in-progress`** — the banner is not the source of truth, the evidence is. If the only thing left is a manual check by the user (real profile, mouse/keyboard review, real MCP host, watching a video), ask the user whether it was done: on a yes, record "verificado manualmente por el usuario (YYYY-MM-DD)" in the banner/evidence and move it to `done/`; on a no, keep it with that blocker named. If the remaining work is a separate platform or scope (e.g. Windows/macOS), split it into a new spec in `backlog/` and close the verified part, instead of leaving the whole spec open indefinitely.

## Definition of Ready

A spec can leave `backlog/` only when it has:

- Problem and expected outcome.
- Scope and non-goals.
- Dependencies and assumptions.
- Functional requirements with IDs.
- Acceptance criteria that can be checked.
- TDD cases: the tests that must fail first.
- Evidence expected for done.
- Risks and open decisions.

If one of these is missing, it stays in `backlog/`.

## TDD for critical logic

TDD solo para lógica crítica (contrato/validación del protocolo, seguridad, políticas, refs); el resto se valida con E2E real por feature; suite completa solo al cerrar una spec. Critical logic follows strict TDD:

1. **Red:** write or update the failing test first. Use the spec's requirement/acceptance ID in the test name when possible.
2. **Verify red:** run the test and confirm it fails for the expected reason, not because of a typo or missing setup.
3. **Green:** implement the minimum needed to pass.
4. **Refactor:** clean up with the tests green.
5. Repeat per work unit; do not batch implementation and backfill tests later.

Commands for this project:

- Core: `cargo test --locked`.
- Types/UI: `cargo check --locked --features cef-check,desktop`.
- Real CEF: `cargo build --locked --features cef-engine` and `python3 examples/smoke.py ...`.
- E2E/UI: `python3 examples/e2e_s1.py ...` and the Xephyr procedure in `docs/operacion-y-evidencia.md`.

Hard rules:

- Do not move a spec to `done/` if the new tests are missing or failing.
- For critical logic, do not write implementation first and add tests afterwards.
- A bug fix starts with a regression test.
- A docs-only or brand-only spec cannot claim code TDD; it needs structural readback, link checks and the relevant visual/contrast evidence.
- Record the exact commands and results in the spec or its evidence section.
- If a test cannot be automated, record the manual procedure and why; never invent a passing result.

## Definition of Done

A spec is done only when:

- Every acceptance criterion is checked.
- New/updated tests exist and pass; E2E/visual evidence exists where unit tests cannot cover it.
- `cargo test --locked` is green; `cargo check --locked --features cef-check,desktop` passes when types or UI changed.
- `README.md`, `AGENTS.md` and `specs/README.md` are updated when behavior, commands or status changed.
- The status banner is updated and the file is moved to `specs/done/`.
- Limitation and follow-up work are recorded; no known blocker is hidden.
- Relevant cross-links still resolve after the move.

## Workflow

1. **Capture:** create the spec in `specs/backlog/` with the next ID and the status banner.
2. **Refine:** complete Definition of Ready; keep it in backlog until the decision to start.
3. **Start:** move it to `specs/`, set `in-progress` and write the TDD cases first.
4. **Execute:** implement in work units; update `specs/README.md` if the active set changes.
5. **Verify:** run unit, type, smoke and E2E checks required by the spec.
6. **Close:** update the banner, move to `specs/done/`, update the index and evidence.
7. **Reference check:** after any move, search for the old path and `docs/0X` references.

## New spec template

```markdown
# 007 — Título

> **Estado:** backlog — 2026-10-21 — pendiente de decisión.

## Objetivo

## Alcance / no alcance

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |

## TDD

Casos que deben fallar primero:

1. ...

## Evidencia esperada

## Dependencias y riesgos
```

## Boundaries

- Brand/UI rules come from `nautaz-brand`; this skill only governs spec lifecycle and TDD.
- Do not invent a done state, a test result or a passing E2E run.
- Do not move a spec just to keep the folder tidy; move it only when its state is true.
- Documentation is Spanish; code identifiers and comments are English.
