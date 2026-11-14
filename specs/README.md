# Specs — Nautaz Browser

Índice del ciclo de vida de las specs. Este archivo **no es una spec**; las reglas completas viven en [`.agents/skills/nautaz-specs/SKILL.md`](../.agents/skills/nautaz-specs/SKILL.md).

## Reglas rápidas

- Numeración de tres dígitos: `001`, `002`, `003`…; el ID no cambia al mover la spec de carpeta.
- `specs/` — spec en progreso de ejecución o en ejecución estable.
- `specs/backlog/` — no iniciada, pendiente de revisión/decisión, bloqueada antes de empezar o solo una idea.
- `specs/done/` — completada y verificada. No se reabre en el sitio: un cambio de alcance crea una spec nueva.
- **TDD solo para lógica crítica** (contrato/validación del protocolo, seguridad, políticas, refs); el resto se valida con E2E real por feature; suite completa solo al cerrar una spec. Sin tests y evidencia no se mueve a `done/`.

## En progreso / ejecución estable

| ID | Spec | Estado | Evidencia |
| --- | --- | --- | --- |
| 003 | [S2 — control, E2E y observabilidad](003-control-e2e-observabilidad.md) | in-progress | Slices A-Y verificados (incluye W grabación, X transporte compile-only, Y touch OSR): teclado, F50/F49, F21/F25/F54, F22/F23/F51/F52, F53 perfiles, F16/F20/F18 daemon/leases/skill, F19 planes, F17 MCP stdio, F30 capturas, F26/F27/F28 recursos/consola/assets, F29 emulación, F55 consentimiento, F33 métricas locales, F34 CrUX de campo, F37 cancelación real, F32 runner Gherkin, F54 `act` por ref, F24 iframes same-origin/shadow abierto/cross-origin OOPIF, F36 dialogs/popups, F35 descargas/uploads, F38 replay de evidencia; `e2e_s2.py` 171/171 + profiles 21/21 + cli 30/30 + plan 12/12 + mcp 33/33 + capture 13/13 + observability 16/16 + emulation 17/17 + consent 12/12 + metrics 21/21 + crux 15/15 + cancel 13/13 + gherkin 14/14 + dialogs 26/26 + files 25/25 + frames 25/25 + evidence 21/21 |

## Done

Solo specs y ADRs cerrados. La documentación operativa y los registros de evidencia van a `docs/`, no aquí.

| ID | Spec | Tipo | Evidencia |
| --- | --- | --- | --- |
| 001 | [Arquitectura y ADR](done/001-arquitectura.md) | Arquitectura/ADR | Decisiones base aplicadas en S1 |
| 002 | [S1 — base ejecutable](done/002-base-ejecutable.md) | Spec | Gate S1 cerrado; `examples/e2e_s1.py` 26/26 |
| 005 | [Brechas de control](done/005-brechas-de-control.md) | Auditoría | B01–B17 resueltas o fuera de alcance justificado; `networkQuiet`, scroll-into-view, E1/E3/E4; `e2e_s2_gaps005.py` 29/29, 174 tests, gates 189/0/1 |
| 006 | [Arquitectura modular y workspace](done/006-arquitectura-workspace.md) | Arquitectura/refactor | Etapas 0–7; 8 crates; 103 tests; `StatusView` + `runtime::spaces`; `tests/architecture.rs`; `smoke.py` PASS y `e2e_s1.py` 26/26 |

> La documentación operativa vive en [Operación y evidencia](../docs/operacion-y-evidencia.md) y no consume ID de spec.

## Backlog

| ID | Spec | Motivo |
| --- | --- | --- |
| 004 | [S3 — plataformas, rendimiento y release](backlog/004-plataformas-rendimiento-release.md) | Pendiente de decisión de plataformas/headless/release |
| 007 | [Refs estables ante mutaciones](backlog/007-refs-estables-ante-mutaciones.md) | Seguimiento de G1/E2; pendiente de diseño |

Siguiente ID libre: **008**.
