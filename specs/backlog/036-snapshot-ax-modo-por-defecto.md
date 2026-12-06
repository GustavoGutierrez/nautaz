# 036 — Snapshot AX: modo por defecto, coste fijo y OOPIF anidados

> **Estado:** backlog — 2026-12-06 — creada al cerrar la spec 030
> ([`done/030-snapshot-ax-seguimiento.md`](../done/030-snapshot-ax-seguimiento.md)) con la
> decisión pendiente del usuario (R7 de la 030, P1 de la 024) y lo que quedó por debajo de la
> meta.

## Problema

La 030 bajó la latencia de `snapshot mode:"ax"` un 25–35 %, dejó `interactiveOnly` en 20–45 %
del DOM compacto, trajo el árbol AX real de los iframes cross-origin y verificó
`AX_UNAVAILABLE` con un fallo real. Quedan:

1. **Modo por defecto (P1).** `dom` sigue siendo el modo por defecto. La 030 no lo cambió
   porque R1 no se cumplió del todo y el cambio necesita la aprobación del usuario.
2. **Coste fijo de `ax`.** En páginas pequeñas `ax` sigue por encima de 2× `dom` (SPA: 2,9×
   de motor en release, 14 frente a 5 ms; artículo 2,5×): el árbol (5–8 ms) más la ida y
   vuelta del probe de mapeo.
3. **OOPIF anidados.** Un iframe cross-origin dentro de otro iframe cross-origin sigue con el
   relleno del probe DOM (`derivation:"dom-js"`); solo los alojados por el documento principal
   tienen sesión propia. `scopeRef` sobre una ref `f<n>:r<m>` también usa el probe DOM.
4. **Coste de la sesión por OOPIF.** Adjuntar la sesión del iframe (`Target.getTargets`,
   `Target.attachToTarget`, `DOM.resolveNode` dentro) costó ~20 ms más que el relleno DOM en
   una medición puntual de la 030 (62 frente a 41 ms en total, depuración, un iframe con dos
   controles); no hay bench con varios iframes.

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | Decidir el modo por defecto con el usuario | Con la tabla de `docs/benchmarks-snapshot-ax.md`; si cambia, aviso en la skill (`SKILL.md`, `commands.md`, `mcp.md`) y en `capabilities.snapshot`, y regresiones de todo E2E que lea `derivation` o el orden de nodos |
| R2 | `ax` ≤ 2× `dom` también en páginas pequeñas | Aparcar y mapear en una sola evaluación (sin la ida y vuelta del probe por `console.log`), sin romper el registro de refs de la 007; bench release y depuración |
| R3 | OOPIF anidados con su árbol AX | Sesión hija de la sesión hija (o documentar el límite con evidencia); refs `f<n>:r<m>` intactas; E2E |
| R4 | `scopeRef` en un frame cross-origin con su árbol AX | Mismo camino que `crossOriginFrames`; E2E |
| R5 | Coste de `crossOriginFrames` en `ax` medido | Bench con 1 y 4 iframes cross-origin en release y depuración |

## No objetivos

- Cambiar la semántica de refs (007) o el contrato de `delta`/`moved` (024).
