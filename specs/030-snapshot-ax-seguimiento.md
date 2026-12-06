# 030 — Seguimiento del snapshot AX: latencia, OOPIF, `interactiveOnly` y modo por defecto

> **Estado:** in-progress — 2026-12-06 — en ejecución. Creada al cerrar la spec 024
> ([`done/024-snapshot-ax-find-y-delta.md`](done/024-snapshot-ax-find-y-delta.md)) con lo que
> quedó por debajo de la meta, lo no cubierto por E2E y sus preguntas abiertas P1–P3, P5 y P6.
> La unificación de `FindLocator` (024) y `Locator` (023) no está aquí: la hace la spec 025.

## Problema

La 024 se cerró con R1–R14 verificados (`e2e_s3_snapshot_ax.py` 84/0/0, regresiones en verde,
`docs/benchmarks-snapshot-ax.md`), pero dejó:

1. **Latencia por encima de la hipótesis.** `snapshot mode:"ax"` tarda 2,3× lo que `dom` con
   100 nodos (46 ms frente a 20 ms, build debug); la spec suponía ≤ 2×.
2. **`interactiveOnly` poco eficaz en formularios.** Respecto del snapshot DOM compacto queda en
   36 % (artículo) y 46 % (SPA), pero 61 % (catálogo) y 96 % (formulario).
3. **R12 sin E2E.** `AX_UNAVAILABLE` solo se prueba con el mapeo del error (`s024_r12_*`); no se
   fuerza un fallo real de DevTools.
4. **OOPIF sin árbol AX real.** Los iframes cross-origin caen al probe DOM, marcados por nodo
   (P3 de la 024).
5. **Dos `find`.** Canopy `find` (herramienta de diseño: inyecta el runtime, subcadena, nombres
   cortados a 80) convive con el `find` nuevo (P5 de la 024).

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | Latencia de `ax` ≤ 2× `dom` | Bench `bench/snapshot_modes.py` en build release y debug sobre las páginas fixture; perfilar el mapeo nodo AX → ref (`DOM.resolveNode` + `Runtime.callFunctionOn` en tubería) y el probe; documentar la cifra |
| R2 | `interactiveOnly` útil en formularios y catálogos | Decidir P6 (orden por documento o por pintado/caja como browser-use) y qué contenedores/etiquetas se conservan; meta: ≤ 60 % del DOM compacto en las cuatro páginas del bench, sin perder controles accionables (E2E: todo control con ref sigue accionable) |
| R3 | E2E de `AX_UNAVAILABLE` | Forzar un fallo de DevTools (p. ej. dominio `Accessibility` deshabilitado o sesión cerrada en un modo de prueba) y comprobar el error explícito sin caída silenciosa al modo DOM |
| R4 | Árbol AX real en iframes cross-origin (P3) | Adjuntar sesiones por objetivo (OOPIF) si CEF 154 lo permite; si no, documentar el límite con evidencia y cerrar la pregunta; refs `f<n>:r<m>` intactas |
| R5 | Un solo `find` (P5) | Canopy `find` delega en el `find` del núcleo y se queda con el resaltado, o se documenta por qué siguen separados; `e2e_s3_canopy.py` sin regresiones |
| R6 | Líneas base del delta (P2) | Decidir si bastan dos por espacio y si `act` con `include.snapshot` devuelve `snapshotId` para encadenar deltas |
| R7 | Modo por defecto (P1) | Con R1 y R2 cumplidos y la tabla del bench, decidir si `ax` pasa a ser el modo por defecto; nunca sin aviso en la skill y en `capabilities` |

## No objetivos

- Cambiar la semántica de refs de la spec 007 o el contrato de `delta`/`moved` de la 024.
- Unificar localizadores (spec 025).

## Evidencia esperada

`cargo test --locked` en verde (TDD para la lógica pura que cambie: filtrado de
`interactiveOnly`, orden), bench actualizado en `docs/benchmarks-snapshot-ax.md`,
`e2e_s3_snapshot_ax.py` ampliado (R2, R3, R4) y regresiones `e2e_s2_refs007.py`,
`e2e_s2_frames.py`, `e2e_s3_canopy.py`, `e2e_s2_mcp.py --headless`.
