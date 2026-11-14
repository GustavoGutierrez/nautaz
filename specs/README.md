# Specs — Nautaz Browser

Índice del ciclo de vida de las specs. Este archivo **no es una spec**; las reglas completas viven en [`.agents/skills/nautaz-specs/SKILL.md`](../.agents/skills/nautaz-specs/SKILL.md).

## Reglas rápidas

- Numeración de tres dígitos: `001`, `002`, `003`…; el ID no cambia al mover la spec de carpeta.
- `specs/` — spec en progreso de ejecución o en ejecución estable.
- `specs/backlog/` — no iniciada, pendiente de revisión/decisión, bloqueada antes de empezar o solo una idea.
- `specs/done/` — completada y verificada. No se reabre en el sitio: un cambio de alcance crea una spec nueva.
- **TDD solo para lógica crítica** (contrato/validación del protocolo, seguridad, políticas, refs); el resto se valida con E2E real por feature; suite completa solo al cerrar una spec. Sin tests y evidencia no se mueve a `done/`.

## En progreso / ejecución estable

| ID | Spec | Estado |
| --- | --- | --- |
| 004 | [S3 — plataformas, rendimiento y release](004-plataformas-rendimiento-release.md) | in-progress: parte A Linux verificada (F43 headless nativo, F42 servicio, F44 recuperación, F47 retención, F48 perf parcial; `e2e_s3_linux.py` 46/0/1, `e2e_s2.py --headless` 171/171); parte B Windows/macOS/release pendiente de máquinas/CI |

## Done

Solo specs y ADRs cerrados. La documentación operativa y los registros de evidencia van a `docs/`, no aquí.

| ID | Spec | Tipo | Evidencia |
| --- | --- | --- | --- |
| 001 | [Arquitectura y ADR](done/001-arquitectura.md) | Arquitectura/ADR | Decisiones base aplicadas en S1 |
| 002 | [S1 — base ejecutable](done/002-base-ejecutable.md) | Spec | Gate S1 cerrado; `examples/e2e_s1.py` 26/26 |
| 003 | [S2 — control, E2E y observabilidad](done/003-control-e2e-observabilidad.md) | Spec | F16–F38 y F49–F55; suite completa en `b8fb2a5` (CEF 154.5.0): 174 tests, `e2e_s2*.py` 21 scripts en verde, `e2e_s1.py` 25/26 (puntero físico, documentado), gates 189/0/1 ×3; pendientes a 004 y 007 |
| 005 | [Brechas de control](done/005-brechas-de-control.md) | Auditoría | B01–B17 resueltas o fuera de alcance justificado; `networkQuiet`, scroll-into-view, E1/E3/E4; `e2e_s2_gaps005.py` 29/29, 174 tests, gates 189/0/1 |
| 006 | [Arquitectura modular y workspace](done/006-arquitectura-workspace.md) | Arquitectura/refactor | Etapas 0–7; 8 crates; 103 tests; `StatusView` + `runtime::spaces`; `tests/architecture.rs`; `smoke.py` PASS y `e2e_s1.py` 26/26 |
| 007 | [Refs estables ante mutaciones](done/007-refs-estables-ante-mutaciones.md) | Spec | Refs ligadas al elemento, `revision` estricta opt-in; 193 tests, `e2e_s2_refs007.py` 78/78, gates 190/0/0, E2 NOT-REPRODUCED, MiniWoB sin `STALE_REFERENCE` |

> La documentación operativa vive en [Operación y evidencia](../docs/operacion-y-evidencia.md) y no consume ID de spec.

## Backlog

| ID | Spec | Motivo |
| --- | --- | --- |
| — | (vacío) | — |

Siguiente ID libre: **008**.
