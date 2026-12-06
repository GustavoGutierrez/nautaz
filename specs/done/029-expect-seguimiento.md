# 029 — Seguimiento de `expect`: iframes cross-origin, máscaras animadas y referencias

> **Estado:** backlog — 2026-12-06 — creada al cerrar la spec 023
> ([`done/023-expect-aserciones-deterministas.md`](../done/023-expect-aserciones-deterministas.md))
> con lo que quedó sin cubrir y las preguntas abiertas P6 y P7. No bloquea la 025 (Gherkin).

## Problema

La spec 023 se cerró con R1–R17 verificados por pruebas unitarias y E2E reales
(`e2e_s3_expect.py` 77/0/0), pero dejó tres huecos de cobertura y dos decisiones de diseño
aplazadas:

1. Las aserciones de estado, valor, atributo y conteo solo recorren el documento principal,
   el shadow DOM abierto y los iframes same-origin. En un iframe cross-origin (OOPIF, F24) el
   probe de `expect` solo entra si el localizador es un `ref` `f<n>:r<m>`; un localizador por
   `role`+`name`, `text` o `selector` no ve esos elementos.
2. Las máscaras de la diferencia visual se probaron con un bloque estático, no con contenido que
   cambia entre capturas (un reloj o una animación), que es su caso de uso real.
3. `expect` por MCP se comprobó en `e2e_s3_expect.py`, pero `e2e_s2_mcp.py` (la batería del MCP)
   no tiene casos de `expect`.

## Objetivos

- Localizadores de `expect` dentro de iframes cross-origin, con la misma semántica que en el
  documento principal.
- Evidencia de que una máscara aísla contenido animado.
- Cobertura de `expect` en la batería del MCP.
- Decidir P6 y P7 de la 023.

## No objetivos

- Cambiar el contrato de `expect` de la 023 (códigos, campos de resultado, reintento).
- Aserciones sobre el árbol de accesibilidad nativo: dependen de la spec 024.

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | `expect` con `crossOriginFrames:true` (opt-in, como `snapshot` F24) resuelve localizadores `role`+`name`, `text` y `selector` también dentro de los iframes cross-origin, ejecutando el probe en cada frame; candidatos de `ambiguous`/`noMatch` indican el `frameId` | E2E con un iframe de otro origen: `state`, `value`, `attribute` y `count` pasan y fallan como en el documento principal; sin la opción, el comportamiento de la 023 no cambia |
| R2 | Máscara sobre contenido animado | E2E: página con un reloj que cambia cada 100 ms; la comparación pasa con la máscara sobre el reloj y falla sin ella |
| R3 | `e2e_s2_mcp.py` cubre `observe` `expect` | Casos: aserción que pasa, que falla con `details` agrupados (`isError:true`) y paso `expect` dentro de `run`; en las dos eras MCP (2025-11-25 y 2026-07-28) |
| R4 | Decisión P6 (algoritmo) | Si se adopta detección de antialias: TDD en `nautaz-protocol` y `capabilities.expect.visual.antialiasDetection:true`; si no, se documenta el motivo y se cierra la pregunta |
| R5 | Decisión P7 (carpeta de referencias) | Si se adopta una carpeta `baselines` propia: flag/env/guardada como las demás de `artifacts` (spec 019) y migración documentada; si no, se documenta el motivo |
| R6 | Limpieza de `<screenshots>/diffs/` | Decidir si la retención F47 poda los diffs (no las referencias, que se versionan con el proyecto); hoy no entra en subcarpetas y se acumulan |

## Preguntas abiertas

- P6 (heredada): ¿detección de antialias tipo *pixelmatch* o SSIM? v1 usa solo distancia YIQ
  por píxel con `threshold`.
- P7 (heredada): ¿carpeta `baselines` configurable aparte para guardarla en el repositorio del
  usuario?
- ¿Coste de ejecutar el probe en todos los frames cross-origin en cada reintento? Medir con
  varios iframes antes de fijar límites (F24 usa `MAX_PROBED_FRAMES`).

## Evidencia esperada

`cargo test --locked` en verde (TDD de R4 si aplica), `e2e_s3_expect.py` ampliado (R1, R2,
R6), `e2e_s2_mcp.py --headless` ampliado (R3) y regresiones `e2e_s2_frames.py` y
`e2e_s2.py --headless`.
