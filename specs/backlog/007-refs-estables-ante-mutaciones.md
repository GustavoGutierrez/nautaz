# 007 — Refs estables ante mutaciones no relacionadas

> **Estado:** backlog — 2026-11-14 — seguimiento de G1 (spec 003) y E2 (`docs/benchmarks-s2.md`); pendiente de decisión de diseño. No iniciada.

## Objetivo

Hoy cualquier mutación del DOM invalida **todas** las refs F22: el `MutationObserver` del probe vacía el registro y sube `revision`, también sin `revision` en la petición y para nodos que no se tocaron. En páginas con tickers, SPA o marcadores de atributo (MiniWoB `click-checkboxes`: el core escribe `data-tampered` en cada clic) cada acción encadenada paga un `STALE_REFERENCE` y un snapshot extra. El objetivo es que una ref siga siendo válida mientras su elemento siga conectado y no haya cambiado de forma relevante, sin perder la garantía de F22: nunca actuar sobre otro elemento.

## Alcance / no alcance

- Alcance: semántica de invalidación de refs y de `revision` en el probe (frame principal, iframes same-origin, shadow abierto y frames cross-origin `f<n>:r<m>`).
- No alcance: AX nativo, shadow roots cerrados, cambiar el formato `rN`.

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| R1 | Invalidación por elemento | Una mutación que no afecta al elemento referenciado (ni a su subárbol ni a sus ancestros por reemplazo) no invalida su ref; un elemento desconectado o reemplazado da `STALE_REFERENCE` y no recibe input |
| R2 | `revision` explícita | Decidir y documentar si `revision` sigue siendo global (estricta) o pasa a validar solo el elemento; mantener un modo estricto opt-in |
| R3 | Sin regresiones de seguridad | Los gates de `docs/gates-s2.md` (refs obsoletas, overlays `TARGET_OBSCURED`, shadow DOM, frames) siguen en verde |

## TDD

Casos que deben fallar primero:

1. Ticker que reescribe un `<span>` ajeno: el clic por ref en un botón estable acierta 5/5 (hoy 3–5/5).
2. `data-*` escrito en la casilla 1: la ref de la casilla 2 sigue siendo válida (hoy `STALE_REFERENCE`; `bench/repro_findings.py` E2).
3. Elemento reemplazado por otro idéntico: `STALE_REFERENCE`, sin input.

## Evidencia esperada

`cargo test --locked`, `examples/e2e_s2.py`, `examples/gate_s2_dom.py`, `bench/repro_findings.py` (E2 NOT-REPRODUCED) y la tarea MiniWoB `click-checkboxes` del benchmark sin `STALE_REFERENCE` evitables.

## Dependencias y riesgos

- Depende de F22/F24 (spec 003). Riesgo principal: aceptar una ref cuyo elemento cambió de significado (texto/rol) sin reemplazo; requiere decidir qué cuenta como "cambio relevante".
