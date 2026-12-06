# 036 — Snapshot AX: modo por defecto, coste fijo y OOPIF anidados

> **Estado:** backlog — 2026-12-06 — R2–R5 hechos con evidencia (ver «Estado de la
> implementación»; R2 con un resto documentado en el artículo); **R1 pendiente de la decisión
> del usuario** con la tabla de
> [`docs/benchmarks-snapshot-ax.md`](../../docs/benchmarks-snapshot-ax.md) («Tabla para decidir
> el modo por defecto»). `dom` sigue por defecto. Creada al cerrar la spec 030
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

## Decisiones

- **R2 (coste fijo).** El probe de mapeo de siempre (plantilla, registro de refs de la 007,
  suelo de refs, redacción) es ahora el cuerpo del único `Runtime.callFunctionOn` que antes
  solo aparcaba los elementos: los elementos del documento principal van como argumentos, los
  de iframes same-process se aparcan antes uno a uno (viven en otro contexto) y la carga vuelve
  por valor (`returnByValue`, prefijo `DIRECT_PROBE_PREFIX`, `direct_probe_payload` puro con
  TDD). Sin la ida y vuelta por `execute_java_script` + `console.log`. Si la llamada falla, se
  vuelve al camino de la 030 (aparcar uno a uno y probe por consola): nunca se pierde un nodo.
  Mismas refs que `dom` (E2E). Perfil: lo que queda por encima de 2× en el artículo es el árbol
  de Chromium (`getFullAXTree`, 6,8 ms en release) y `DOM.resolveNode` (2,3 ms); dejar
  `Accessibility` habilitado entre llamadas no lo abarata (medido), así que el cierre sigue
  apagándolo.
- **R3 (OOPIF anidados).** CEF 154 lo permite: `frame_session_chain` (puro, TDD) da la cadena
  de frames cross-origin desde el documento principal; cada `<iframe>` anfitrión se resuelve en
  la sesión del frame que lo aloja (su `frameId` es el `targetId` del hijo) y cada sesión se
  adjunta desde la de la página (`Target.attachToTarget {flatten:true}`); las intermedias se
  separan en cuanto existe la siguiente. Profundidad máxima 8 (`MAX_FRAME_SESSION_DEPTH`; los
  frames ya se limitan a 4 niveles cross-origin con `UNSUPPORTED_FRAME`). Si una sesión falla,
  ese frame conserva el relleno DOM (`derivation:"dom-js"`).
- **R4 (`scopeRef` en un frame cross-origin).** Mismo camino: sesión del frame (anidado o no),
  su árbol AX filtrado por el elemento de la ref (resuelta en esa sesión con su comprobación:
  identidad o estricta), paginado como un `ax` de primer nivel y cualificado como el camino DOM
  (ref, `frameId`, rect de primer nivel, `crossOrigin`). `STALE_REFERENCE` se propaga; solo un
  `AX_UNAVAILABLE` de la sesión cae al probe DOM (`derivation:"dom-js"`).
- **R5.** El bench mide 1 y 4 OOPIF: ~20–25 ms por iframe con sesión propia frente a 2–3 ms del
  relleno DOM, lineal; mismos bytes y tokens.
- **Capacidades.** `capabilities.snapshot` añade `axNestedCrossOriginFrames:true` y
  `axFrameScopeRef:"frame-session"` (`ax::with_capabilities`); `defaultMode` sigue `"dom"`.
- **R1.** Sin cambio: decide el usuario con la tabla del bench.

## Estado de la implementación

| ID | Estado | Evidencia |
| --- | --- | --- |
| R1 | **Pendiente de la decisión del usuario** | Tabla `dom`/`ax`/`ax`+`interactiveOnly` (bytes, tokens, tokens MCP, latencia release) en `docs/benchmarks-snapshot-ax.md`; `dom` sigue por defecto |
| R2 | Hecho (meta parcial: artículo 2,3× de motor en release) | Motor `ax`/`dom` release antes → después: SPA 2,2 → **1,8×**, artículo 2,6 → 2,3×, catálogo 2,4 → 2,0×, formulario 1,6 → 1,4×; depuración SPA 2,9 → 2,1×, artículo 2,5 → 2,1×; en pared ≤ 2× en todas; perfil y resto explicado en el bench; TDD `s036_r2_direct_probe_answer_is_the_probe_payload`; `bench/results/2026-12-06-snapshot-ax-036/` |
| R3 | Hecho | E2E «036 R3 …» (tres sitios `127.0.0.1` > `localhost` > `nested.localhost`: nodo del árbol AX propio, estado `checked`, sin relleno `dom-js`, refs y rects iguales a `dom`, clic y `fill` por la ref anidada); antes de la rama esos nodos salían `dom-js`; TDD `s036_r3_session_chain_*` |
| R4 | Hecho | E2E «036 R4 …» (frame de primer nivel y anidado, `interactiveOnly`, estados y refs iguales, `STALE_REFERENCE` tras quitar el elemento) |
| R5 | Hecho | Tabla R5 del bench (1 y 4 iframes, release y depuración) |

Verificación (2026-12-06, Linux, CEF 154 real, *headless*): `e2e_s3_snapshot_ax.py` 119/0/0;
regresiones `e2e_s2_refs007.py` 78/78 (una primera corrida 77/1 en «R7 shadow: strict
revision», sin relación con `ax`; dos repeticiones 78/78), `e2e_s2_frames.py` 25/25
(`DISPLAY=:1`, `--service`, sin ventana), `e2e_s3_canopy.py` 60/0, `e2e_s2_mcp.py --headless`
73/73, `e2e_s2.py --headless` 171/171, `e2e_s3_gherkin025.py` 23/23, `e2e_s3_expect.py`
117/0/0. `cargo test --locked` 703 (+3 protocolo), `cargo +1.100.0 clippy --all-targets -D
warnings` y `-p nautaz-cef -p nautaz-desktop` limpios, `check_examples.py` 454/0; catálogo
MCP 14 472 B (sin cambios, tope 14 500).
