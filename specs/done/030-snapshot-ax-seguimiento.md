# 030 — Seguimiento del snapshot AX: latencia, OOPIF, `interactiveOnly` y modo por defecto

> **Estado:** done — 2026-12-06 — R1–R6 con evidencia (ver «Estado de la implementación»);
> R7 decidido sin cambiar el modo por defecto, pendiente del usuario en la
> [036](../backlog/036-snapshot-ax-modo-por-defecto.md). Creada al cerrar la spec 024
> ([`024-snapshot-ax-find-y-delta.md`](024-snapshot-ax-find-y-delta.md)) con lo que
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

## Decisiones

- **R1 (latencia).** Perfilado con una traza por pasos (`ax timings`, nivel `debug` de
  `nautaz_cef`, `NAUTAZ_LOG=nautaz_cef=debug`). Lo caro era convertir el árbol (~300 KB) a
  `Value`, el cierre en serie, la búsqueda aparte del host de Canopy y un `callFunctionOn` por
  nodo. Se cambió: árbol tipado (`parse_ax_tree_bytes`), árbol + Canopy en una tubería
  (`call_batch_raw`), un solo `callFunctionOn` para aparcar los elementos del documento
  principal (uno por elemento si falla, y en iframes same-process), probe sin recalcular nombre
  ni rol, cierre sin esperar (`notify`). Resultado: −25–35 % en depuración; ≤ 2× en pared salvo
  la SPA (2,1–2,4×); en tiempo de motor ≤ 2× en catálogo y formulario, 2,2–2,9× en las páginas
  pequeñas por un coste fijo de ~10 ms. Ese resto va a la 036 (R2).
- **R2 (`interactiveOnly`, P6).** El ahorro que faltaba estaba en la vista compacta MCP, no en
  el filtro: con `interactiveOnly:true` cada nodo es una fila de acción (sin `depth`, `rect` ni
  el `editable:true` implícito; el resultado marca `"interactiveOnly":true`). Las opciones de un
  `<select>` nativo (`MenuListPopup`) salen del filtro: no tienen caja que pulsar y se eligen
  con `select`. Orden: de documento (P6), porque el orden de caja solo invierte el 0–0,75 % de
  los pares en las cuatro páginas y no ahorra bytes.
- **R3 (`AX_UNAVAILABLE`).** Gancho de fallo solo en builds de depuración
  (`#[cfg(debug_assertions)]`; el paquete se compila en release, donde no existe):
  `NAUTAZ_TEST_AX_FAULT=getFullAXTree` pide el árbol de un `frameId` inexistente y Chromium
  devuelve un error real, que llega como `AX_UNAVAILABLE` con `step` y `retry:"mode:dom"`, sin
  nodos; `dom` sigue funcionando.
- **R4 (OOPIF, P3).** CEF 154 permite sesiones planas por objetivo: `Target.getTargets` (los
  objetivos de OOPIF se crean al listarlos), `DOM.describeNode` del `<iframe>` anfitrión da el
  `frameId` (= `targetId`), `Target.attachToTarget {flatten:true}` y los mensajes con
  `sessionId`. Sus respuestas solo llegan por `on_dev_tools_message` (nunca por
  `on_dev_tools_method_result`), así que el observador las enruta. Cada iframe cross-origin
  alojado por el documento principal se lee con su árbol AX, se mapea con el probe de su propio
  frame (refs `f<n>:r<m>` iguales a `dom`, rect al nivel superior) y sustituye en su sitio al
  relleno DOM. Límites (a la 036): OOPIF anidados en otro OOPIF y `scopeRef` sobre una ref
  `f<n>:r<m>` siguen con el probe DOM (`derivation:"dom-js"`); si la sesión falla, el frame
  conserva el relleno DOM (no es `AX_UNAVAILABLE`). `capabilities.snapshot.axCrossOriginFrames`
  pasa de `"dom-fallback"` a `"frame-session"` con `axCrossOriginFallback:"dom-js"`.
- **R5 (un solo `find`, P5).** Canopy `find` construye el `Locator` del núcleo
  (`FindQuery::core_locator`; `name`/`text` por subcadena) y llama al mismo probe que `find`
  (`scan_dom`, con o sin frames); el runtime de Canopy solo resuelve las refs devueltas, las
  numera y las resalta. Mismo contrato de respuesta.
- **R6 (líneas base, P2).** Dos por conjunto de parámetros (modo, filtros, alcance) y hasta
  cuatro conjuntos por espacio (`MAX_SNAPSHOT_BASELINES` 2 → 8; `capabilities.snapshot`
  añade `baselinesPerParameters` y `parameterSets`): un snapshot con otros parámetros nunca
  expulsa tu línea base, y `delta` sin `since` usa la última con los mismos parámetros. `act`
  con `include.snapshot` ya devolvía `snapshotId` (usa `take_snapshot`); se mantiene booleano y
  su snapshot por defecto es su propio conjunto.
- **R7 (modo por defecto, P1).** `dom` sigue siendo el modo por defecto. R2 se cumple, pero R1
  no del todo y el cambio necesita la aprobación del usuario: queda como decisión pendiente en
  la [036](../backlog/036-snapshot-ax-modo-por-defecto.md).

## Estado de la implementación

| ID | Estado | Evidencia |
| --- | --- | --- |
| R1 | Hecho (meta parcial; resto en la 036) | Perfil y tabla antes/después en depuración y release en `docs/benchmarks-snapshot-ax.md`; `bench/results/2026-12-06-snapshot-ax-030/`; TDD `s030_r1_typed_tree_parse_equals_the_value_parse` |
| R2 | Hecho | Tokens MCP 31/45/20/26 % del DOM compacto (meta ≤ 60 %); E2E «R2 every interactiveOnly row is actionable by ref» (12 controles) y «R2 MCP rows»; TDD `s030_r2_*` (compacto y `<select>`) |
| R3 | Hecho | E2E con un daemon `NAUTAZ_TEST_AX_FAULT=getFullAXTree`: `snapshot` y `find` `ax` → `AX_UNAVAILABLE` sin nodos, `dom` intacto |
| R4 | Hecho (OOPIF de primer nivel; anidados en la 036) | E2E «R4 …»: botón, `switch` con su estado y campo nombrado por su `<label>` del iframe cross-origin desde su árbol AX, misma ref y rect que `dom`, `interactiveOnly` dentro del frame, clic y `fill` por esa ref; TDD `s030_r4_oopif_ax_nodes_replace_its_dom_fill_in_place` |
| R5 | Hecho | `e2e_s3_canopy.py` 60/0; TDD `s030_r5_canopy_find_matches_through_the_core_locator` |
| R6 | Hecho | E2E «R6 …» (tres `act` con `include.snapshot` no expulsan la base `ax`, `delta` sin `since`, delta encadenado desde el `snapshotId` de `act`); TDD `s030_r6_*` |
| R7 | Decidido: sin cambio; pendiente del usuario en la 036 | — |

Verificación (2026-12-06, Linux, CEF 154 real, *headless*): `e2e_s3_snapshot_ax.py` 106/0/0;
regresiones `e2e_s2_refs007.py` 78/78 (una primera corrida dio 76/2 en el primer clic tras
cargar; dos repeticiones 78/78), `e2e_s2_frames.py` 25/25 (`DISPLAY=:1`, `--service`, sin
ventana), `e2e_s3_canopy.py` 60/0, `e2e_s2_mcp.py --headless` 58/58, `e2e_s2.py --headless`
171/171, `e2e_s3_gherkin025.py` 23/23. `cargo test --locked` 652 (+7 protocolo, +2
interfaces), `-p nautaz-desktop` 148, `cargo check --features cef-check,desktop`, `cargo fmt
--check`, `cargo clippy --all-targets -D warnings` y `-p nautaz-cef`, `scripts/audit.sh`
limpios; `check_examples.py` 430/0. Catálogo MCP sin cambios.
