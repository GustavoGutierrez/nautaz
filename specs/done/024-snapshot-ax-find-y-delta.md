# 024 — Snapshot de accesibilidad (AX), `find` y snapshots incrementales

> **Estado:** done — 2026-12-06 — R1–R14 con evidencia automática (`e2e_s3_snapshot_ax.py`
> 84/0/0, regresiones en verde, bench en `docs/benchmarks-snapshot-ax.md`; ver «Estado de la
> implementación»), fusionada con la 023 en `develop` (`d6306e4`); cerrada por decisión del
> usuario. Lo pendiente (latencia 2,3× frente a ≤ 2×, `interactiveOnly` en formularios, E2E de
> `AX_UNAVAILABLE`, árbol AX de OOPIF, un solo `find`, P1/P2/P6) pasa a la spec 030
> ([`backlog/030-snapshot-ax-seguimiento.md`](../backlog/030-snapshot-ax-seguimiento.md)); la
> unificación de localizadores, a la 025.

## Problema

1. **El snapshot no es el árbol de accesibilidad.** `snapshot` recorre el DOM con un probe JS
   (`SNAPSHOT_PROBE_BODY` en `crates/nautaz-cef/src/engine.rs`) y calcula rol y nombre con
   heurísticas propias (`roleOf`/`nameOf` en `PROBE_TEMPLATE`): ~30 etiquetas mapeadas a rol,
   nombre por `aria-label` → `aria-labelledby` → `<label>` → `alt` → `placeholder` → texto →
   `name`/`title`. La respuesta lo declara (`"derivation":"dom-js"`,
   `crates/nautaz-protocol/src/snapshot.rs`). Difiere del nombre accesible real de Chromium
   (roles implícitos ausentes como `option`, `menuitem`, `switch`, `tab`; `aria-hidden`,
   `role="presentation"`, `aria-owns`, `<legend>`, `title` como descripción…).
2. **Coste en tokens.** Un snapshot por defecto devuelve hasta 100 nodos (`DEFAULT_SNAPSHOT_LIMIT`,
   máx. 500, presupuesto 131 072 B en `limits.rs`); el probe incluye todo nodo «semántico»
   (rol no vacío, `role`/`aria-label` o etiqueta de control). La vista compacta MCP (spec 021,
   `nautaz-interfaces/src/mcp/compact.rs`) ya recortó un 57 %, pero el agente sigue pidiendo
   el árbol entero para encontrar un botón. Un benchmark de terceros midió 19×–128× menos
   tokens con «find» que con un snapshot completo (garyparker.dev, Playwright MCP vs CLI).
3. **Buscar un elemento hoy** exige `snapshot` con filtros `role`/`text` (subcadena sin
   mayúsculas sobre el nombre, `snapshot_matches`) o `canopy` `action:"find"`
   (`nautaz-protocol/src/canopy.rs` `FindQuery`; `canopy_runtime.js` `findAll`), que es una
   herramienta de diseño: inyecta el runtime de Canopy en la página (`window.__nautazCanopy`),
   corta el nombre a 80 caracteres, solo compara por subcadena y su límite es 50/200.
4. **Sin incrementales.** Tras cada acción el agente vuelve a pedir el snapshot completo
   aunque solo haya cambiado un contador. Las refs ya son estables por identidad de elemento
   (spec 007, `nautaz-protocol/src/refs.rs`), lo que permite comparar snapshots por `ref`.

Comparables: Playwright MCP 0.0.86 (`browser_snapshot` ARIA con refs, `browser_find`), Chrome
DevTools MCP 1.15.0 (`take_snapshot` del árbol AX con uids), Vercel agent-browser 0.45.0
(`snapshot -i` solo interactivos, `snapshot --delta`, `find role --name --exact`), browser-use
(serializa ~200 elementos interactivos por orden de pintado y caja).

## Objetivo

- `snapshot` con `mode:"ax"` (árbol de accesibilidad de Chromium por DevTools) que conserve las
  refs de la spec 007, y `interactiveOnly` en ambos modos.
- `delta:true` + `since`: solo nodos añadidos, quitados o cambiados respecto a un snapshot
  anterior del mismo documento.
- Comando `find` barato que devuelve refs a partir de un localizador (rol + nombre exacto o
  parcial, texto, selector).
- Medición de bytes/tokens antes y después sobre páginas fixture.

`mode:"dom"` sigue siendo el valor por defecto: ningún consumidor actual cambia.

## Alcance / no alcance

Dentro: `snapshot` (`mode`, `interactiveOnly`, `scopeRef`, `delta`, `since`), comando `find`,
pasos de plan, MCP `observe`, capacidades, documentación de la skill, *bench*.

Fuera:

- Cambiar el valor por defecto a `ax` (pregunta abierta P1).
- `act`/`click` por rol y nombre sin ref (la 025 lo resuelve con `find` + ref).
- Árbol AX de frames cross-origin en v1 (ver D5).
- Cambiar Canopy `find` (sigue siendo herramienta de diseño con resaltado).
- Accesibilidad como auditoría (reglas WCAG, contraste): no es objetivo.

## Estado actual verificado

| Pieza | Dónde | Hecho |
| --- | --- | --- |
| Snapshot DOM | `engine.rs` `take_snapshot`, `SNAPSHOT_PROBE_BODY`; `snapshot.rs` | filtros `scope` (selector CSS, `document.querySelector`), `role`, `text`; `limit` 1..=500; `maxDepth` 1..=32; ≤5 000 elementos visitados; `revision` y `navigationId` en la respuesta; `build_snapshot_window` pagina y recorta al presupuesto |
| Refs | `refFor`/`resolveRef` en `PROBE_TEMPLATE`, registro `window.__nautazRefRegistryV2` por documento; `refs.rs` | ref = identidad del elemento; `revision` = modo estricto; números únicos por espacio (`ref_floor`) |
| Cross-origin | `snapshot_cross_origin_frames` (`engine.rs`) | probe dentro de cada frame cross-origin, refs `f<n>:r<m>` |
| DevTools crudo | `crates/nautaz-cef/src/engine/canopy.rs`, `DevTools::open`/`call` (`send_dev_tools_message`, ids ≥ 1 500 000, plazo 3 s) | usado para `CSS.getPlatformFontsForNode`: `Runtime.evaluate` → `DOM.requestNode` → `nodeId` |
| Canopy `find` | `canopy.rs` (`FindQuery::{Selector,Text,Role{role,name}}`, límite 50/200), `canopy_runtime.js` `findAll`/`describe` | rol por `H().roleOf`, nombre por `H().nameOf` en subcadena sin mayúsculas, devuelve `ref`, `selector`, `rect`, `visible`, `inViewport` |
| MCP | `mcp.rs` `map_observe` (`snapshot` con `detail`), `mcp/compact.rs` `compact_snapshot` | vista compacta por defecto; catálogo ≤ 13 000 B (test) y hoy ~12 631 B |
| Plan | `plan.rs` `PlanStep::Snapshot` | admite `scope`, `role`, `text`, `limit`, `maxDepth`, `includeValues`, `cursor`, `as`; **no** `crossOriginFrames` ni `valueMaxChars` |
| Bench | `bench/mcp_sizes.py` (página de 60 artículos), `bench/tokenizers.py` | base para medir |

## Resultados de los *spikes* (2026-12-06, CEF 154.5.0, headless, build debug)

Medidos con un *spike* temporal (`engine/ax_spike.rs`, ya retirado) sobre dos fixtures locales:
una página con `role=switch`, `<select>`, `aria-hidden`, `role=presentation`,
`<fieldset><legend>`, shadow abierto y cerrado, iframe same-origin e iframe cross-origin
(`localhost` frente a `127.0.0.1`), y el catálogo de 60 artículos (783 nodos AX, 300
mapeables).

| Medida | Resultado |
| --- | --- |
| `Accessibility.getFullAXTree` | 9 ms / 48 nodos / 21 KB; 27 ms / 783 nodos / 302 KB |
| `DOM.resolveNode` secuencial (`DevTools::call`) | ≈ 2,4 ms por nodo (pausa de 2 ms del bucle): 300 nodos ≈ 0,7 s, inaceptable |
| `DOM.resolveNode` en tubería (enviar todo, recoger después) | 300 nodos en 10 ms |
| `Runtime.callFunctionOn` por nodo en tubería (guardar el elemento en `window.top`) | 300 nodos en 7 ms |
| `Runtime.callFunctionOn` en lote sobre `document` con los elementos como argumentos | 300 nodos en 3 ms, **solo** si todos son del contexto del documento superior |
| Probe de mapeo (`refFor`/`info`) sobre los elementos guardados | 9 ms (300 nodos) |
| Snapshot DOM equivalente (500 de límite, 300 nodos) | 27 ms |
| `revision` antes/después de leer el árbol AX y mapear | sin cambios (0 → 0) |

Conclusiones y ajustes de diseño:

1. **Mapeo AX → ref (riesgo 1).** Viable con mensajes en tubería: `DevTools::call_many` envía
   todos los `DOM.resolveNode` y después recoge los resultados con un solo plazo. Cada elemento
   se guarda con un `Runtime.callFunctionOn` (también en tubería) en un array temporal de
   `window.top` con nombre aleatorio, y un único probe normal (el de siempre, con
   `refFor`/`info`/`safeValue`) lo lee y lo borra. Así el registro, el suelo de refs
   (`__refNext`) y la redacción son exactamente los del modo DOM. Coste total en el catálogo:
   ≈ 50 ms frente a 27 ms del DOM (≤ 2×).
2. **Contexto de iframes same-origin (riesgo 2).** `getFullAXTree` sin `frameId` devuelve solo
   el frame principal: los iframes aparecen como nodos `Iframe` sin hijos (same-origin y
   cross-origin). Para cada `Iframe`, `DOM.describeNode` da su `frameId` y `contentDocument`
   (solo en el mismo proceso); `getFullAXTree({frameId})` devuelve el árbol del iframe
   same-origin (2 ms) y falla con «Frame with the given frameId is not found» en un OOPIF, que
   pasa al relleno DOM (D5). `Runtime.callFunctionOn` sobre el `document` superior con
   argumentos de otro contexto falla («Could not find object with given id»), así que el
   guardado se hace llamando a la función **sobre cada elemento** y escribiendo en
   `window.top` (válido desde el contexto del iframe same-origin). Las refs de iframes
   same-origin salen del registro del documento superior con el `rect` ya desplazado.
3. **Shadow cerrado.** El árbol AX lo incluye y `refFor` acepta el elemento (ref `r25` en el
   *spike*): la diferencia con el modo DOM queda documentada (D5).
4. **Orden del árbol.** `nodes` no viene en preorden: se recorre desde la raíz por `childIds`.
   `StaticText`/`InlineTextBox` llevan el texto; los nodos `LabelText`/`Legend` y `generic`
   no tienen nombre; los controles `<input>` tienen hijos `generic` internos con `editable`.
5. **`Accessibility.queryAXTree` (P4).** Existe en CEF 154 pero devuelve también nodos
   ignorados (encontró el botón dentro de `aria-hidden`): `find mode:"ax"` filtra el árbol
   completo con las mismas reglas que `snapshot` y no usa `queryAXTree`.

## Diseño

### D1. `snapshot mode:"ax"`

```jsonc
{"method":"snapshot","params":{"space":"S1","mode":"ax","interactiveOnly":true,"limit":100}}
```

```jsonc
{"derivation":"ax","snapshotId":"4:7","revision":12,"navigationId":4,
 "count":3,"total":3,"truncated":false,"nextCursor":null,
 "nodes":[
  {"ref":"r5","role":"link","name":"Carrito","depth":3,"rect":{"x":812,"y":14,"width":48,"height":20},"visible":true},
  {"ref":"r9","role":"checkbox","name":"Recordarme","states":{"checked":false},"depth":5,"rect":{…},"visible":true},
  {"ref":"r11","role":"button","name":"Entrar","states":{"disabled":true},"depth":5,"rect":{…},"visible":true}]}
```

Flujo en el motor (sesión `DevTools` existente de `engine/canopy.rs`, extraída a un módulo
compartido `engine/devtools.rs`):

1. `Accessibility.enable`; `Accessibility.getFullAXTree` (`depth` = `maxDepth`) o, con
   `scopeRef`, `Accessibility.getPartialAXTree` con el `backendNodeId` del elemento de la ref
   (`fetchRelatives:false` + recorrido de hijos acotado).
2. Filtrado puro en el host (`nautaz-protocol/src/ax.rs`, TDD): nodos `ignored`, roles
   genéricos sin nombre (`generic`, `none`, `InlineTextBox`, `StaticText` cuyo padre ya lleva el
   nombre), nodos dentro del host `<nautaz-canopy>` (el árbol AX sí ve su shadow cerrado),
   `interactiveOnly`, `role`/`text`, profundidad, ventana `cursor`/`limit`.
3. Para los nodos que quedan (≤ `limit`): `DOM.resolveNode({backendNodeId})` → `objectId` y un
   `Runtime.callFunctionOn` que llama a los ayudantes del probe (`refFor`, `info`) para asignar
   o reutilizar la ref **en el mismo registro** que el modo DOM y leer `rect`/`visible`/
   `sensitive`. Así una ref de `ax` sirve para `click`/`fill`/`expect` sin cambios, y el mismo
   elemento conserva su número entre modos.
4. Estados desde `properties` del nodo AX: `checked`, `disabled`, `expanded`, `selected`,
   `pressed`, `focused`, `required`, `invalid`, `level`; solo los no por defecto.
5. Valores (`value` AX) solo con `includeValues:true` y con la misma redacción que el modo DOM
   (`redact_snapshot_node`; `isSensitiveField` del probe manda).

Si DevTools rechaza o vence el plazo: `AX_UNAVAILABLE` (sin caer en silencio al modo DOM; el
cliente decide reintentar con `mode:"dom"`).

### D2. `interactiveOnly`

En ambos modos. Rol en el conjunto cerrado `button, link, textbox, searchbox, combobox,
listbox, option, checkbox, radio, switch, slider, spinbutton, tab, menuitem, menuitemcheckbox,
menuitemradio, treeitem` **o** elemento editable/enfocable con `tabindex>=0`. Lista en
`nautaz-protocol` (una sola fuente; la usa también la 025 para `{role}`).

### D3. `scopeRef`

`scope` sigue siendo un selector CSS (compatibilidad). `scopeRef` (`r<n>`/`f<n>:r<m>`) limita el
snapshot al subárbol de una ref en ambos modos. `scope` y `scopeRef` son excluyentes.

### D4. Incrementales: `delta` y `since`

- Cada snapshot devuelve `snapshotId` = `"<navigationId>:<seq>"` y el host guarda por espacio
  las **dos últimas** líneas base (nodos ya filtrados, ≤ 500, solo `ref`, `role`, `name`,
  `states`, `rect` redondeado a 4 px y un hash del valor si `includeValues`; nunca el valor).
- `{"delta":true,"since":"4:7"}` con los mismos parámetros de filtrado devuelve:

```jsonc
{"derivation":"ax","snapshotId":"4:8","since":"4:7","delta":{
  "added":[{"ref":"r40","role":"alert","name":"Contraseña incorrecta","depth":4,…}],
  "removed":["r11"],
  "changed":[{"ref":"r9","states":{"checked":true}}]},
 "unchanged":57}
```

- Línea base de otra navegación, de otros parámetros (huella de `mode`/`role`/`text`/`scope`/
  `interactiveOnly`/`maxDepth`) o desalojada → snapshot completo con
  `"delta":{"baseline":"missing","reason":"navigated|parameters|evicted"}`. Nunca un delta
  incorrecto.
- El cálculo (`diff_snapshots`) es puro y por `ref` (`nautaz-protocol/src/snapshot_delta.rs`,
  TDD). La paginación (`cursor`) no se combina con `delta` en v1 (`INVALID_ARGUMENT`).

### D5. Frames

- `mode:"ax"`: frame principal e iframes del mismo proceso (`getFullAXTree` acepta `frameId`).
- Frames cross-origin (OOPIF): la sesión de `send_dev_tools_message` es la del objetivo
  principal; su árbol AX exige adjuntarse al objetivo del frame (`Target.setAutoAttach` con
  sesiones planas). En v1, con `crossOriginFrames:true`, esos frames se rellenan con el probe
  DOM existente (`snapshot_cross_origin_frames`) y sus nodos llevan `"derivation":"dom-js"`.
  Pregunta abierta P3.
- Shadow DOM: el árbol AX incluye shadow abierto **y cerrado**. Las refs a elementos de shadow
  cerrado funcionan (el registro guarda el elemento), pero el modo DOM nunca los mostraba:
  diferencia documentada.

### D6. Comando `find`

```jsonc
{"method":"find","params":{"space":"S1","locator":{"role":"button","name":"Entrar"},"limit":10}}
// también {"locator":{"role":"link","name":"Ayuda","exact":false}}, {"locator":{"text":"Total"}},
// {"locator":{"selector":"form#login input"}}; "mode":"dom"|"ax" (por defecto "dom")
```

```jsonc
{"matches":[{"ref":"r11","role":"button","name":"Entrar","rect":{…},"visible":true,
             "inViewport":true,"states":{"disabled":true}}],
 "total":1,"truncated":false,"revision":12,"navigationId":4,"derivation":"dom-js"}
```

- Localizador = `Locator` de la spec 023 (`nautaz-protocol/src/locator.rs`; la primera spec que
  se implemente lo crea). `exact:true` por defecto para `name`.
- Modo DOM: un probe propio (`FIND_PROBE_BODY`) con la misma consulta que `WAIT_ROLE_BODY` y el
  recorrido de texto de Canopy `findAll`, sin inyectar el runtime de Canopy ni dibujar nada.
- Modo AX: filtro del árbol completo (D1) o `Accessibility.queryAXTree` (`accessibleName`,
  `role`), marcado experimental en CDP: verificar en CEF 154 antes de usarlo (P4).
- `limit` 1..=50 (por defecto 10); nombres recortados a 80 caracteres; solo visibles salvo
  `includeHidden:true`.
- Lectura sin lease ni efectos. Canopy `find` no cambia (P5).

### D7. Plan, MCP, evidencia, capacidades

- `PlanStep::Snapshot` gana `mode`, `interactiveOnly`, `scopeRef`, `delta`, `since` (y, de
  paso, `crossOriginFrames`/`valueMaxChars`, hoy ausentes). Nuevo `PlanStep::Find` con `as`.
  Ambos de solo lectura en `plan_step_may_have_effects`.
- MCP `observe`: `snapshot` acepta los campos nuevos; `action:"find"`. `compact_snapshot`
  conoce `states` y `delta` (sin `rect` en `removed`). Pista de continuación: «usa `find` para
  un elemento concreto» cuando el snapshot se trunca.
- Evidencia: `find` es lectura; se añade a la lista de lecturas no reejecutadas en
  `derive_reexecution_plan`.
- `capabilities.snapshot`: `{modes:["dom","ax"], delta:true, interactiveRoles:[…]}`;
  `capabilities.find`.

### D8. Medición

`bench/snapshot_modes.py` (nuevo, headless): fixtures locales (catálogo de 60 artículos de
`bench/mcp_sizes.py`, formulario largo, artículo de texto, SPA con lista virtual) y `--real URL`
opcional. Para cada página: bytes y tokens (`bench/tokenizers.py`) de `dom` completo, `dom`
compacto MCP, `ax`, `ax interactiveOnly`, `find` de un botón y `delta` tras un clic que cambia
un contador; latencia mediana de 5 corridas. Resultado en
`docs/benchmarks-snapshot-ax.md`.

Hipótesis a confirmar (no son criterios de aceptación cerrados hasta medir): `interactiveOnly`
≤ 50 % del compacto DOM; `find` ≤ 5 % del snapshot completo; `delta` tras un cambio pequeño
≤ 10 %; `ax` ≤ 2× la latencia de `dom` con 100 nodos.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R1 | `mode` `dom`\|`ax`, por defecto `dom` sin cambios en la respuesta | TDD (deserialización) + E2E: `e2e_s2.py --headless` y `e2e_s2_refs007.py` sin cambios |
| R2 | `mode:"ax"` devuelve rol/nombre del árbol AX de Chromium | E2E: fixture con `role=switch`, `<option>`, `aria-hidden`, `role=presentation`, `<fieldset><legend>`; rol/nombre iguales a `Accessibility.getFullAXTree` leído aparte |
| R3 | Refs de `ax` = refs del registro de la spec 007 | E2E: mismo elemento, misma ref en `dom` y `ax`; `click`/`fill` por ref de `ax`; `STALE_REFERENCE` tras quitar el elemento |
| R4 | Nodos del host `<nautaz-canopy>` nunca aparecen | E2E con Canopy activo |
| R5 | `interactiveOnly` en ambos modos con la lista cerrada | TDD (lista y filtro) + E2E |
| R6 | `scopeRef` en ambos modos; excluyente con `scope` | TDD + E2E |
| R7 | `delta` correcto o snapshot completo con `baseline:"missing"` | TDD (`diff_snapshots`: añadido, quitado, cambiado, sin cambios, huella distinta, navegación) + E2E (clic que cambia un estado → un `changed`) |
| R8 | Valores redactados igual que en `dom`; la línea base nunca guarda valores | TDD + E2E (`password` con `includeValues`) |
| R9 | `find` con `Locator`, exacto por defecto, `limit` 1..=50 | TDD (validación) + E2E (exacto vs parcial, ambigüedad devuelve varias refs, selector en shadow e iframe same-origin) |
| R10 | `find` no inyecta Canopy ni muta la página | E2E: `window.__nautazCanopy` ausente y `revision` sin cambios tras `find` |
| R11 | Frames cross-origin en `ax` con relleno DOM marcado | E2E con fixture cross-origin |
| R12 | `AX_UNAVAILABLE` explícito; sin caída silenciosa | E2E/forzado (prueba unitaria del mapeo de error del adaptador) |
| R13 | Plan (`snapshot` ampliado, `find`) y MCP (`observe`) | E2E `e2e_s2_plan.py`/`e2e_s2_mcp.py` ampliados; test de presupuesto del catálogo |
| R14 | Medición publicada | `docs/benchmarks-snapshot-ax.md` con la tabla de D8 |

## TDD

Casos que deben fallar primero (`nautaz-protocol`, `s024_*`):

1. `s024_r1_snapshot_mode_defaults_to_dom_and_rejects_unknown`.
2. `s024_r6_scope_and_scope_ref_are_exclusive`; `scope_ref_must_be_a_valid_ref`.
3. `s024_r5_interactive_roles_are_closed_and_filter_both_modes`.
4. `s024_ax_filter_drops_ignored_generic_and_redundant_static_text`.
5. `s024_r4_ax_filter_drops_canopy_host_subtree`.
6. `s024_ax_states_keep_only_non_default_properties`.
7. `s024_r7_diff_added_removed_changed_unchanged`.
8. `s024_r7_diff_with_other_navigation_or_parameters_returns_missing_baseline`.
9. `s024_r7_delta_with_cursor_is_invalid`.
10. `s024_r8_baseline_never_stores_values`.
11. `s024_r9_find_validation_limit_and_exact_default`.
12. `s024_snapshot_id_is_navigation_and_sequence`.

## Pruebas E2E

`examples/e2e_s3_ax.py` (nuevo, headless): R1–R13 sobre fixtures locales (incluye un iframe
cross-origin servido en otro puerto, shadow abierto y cerrado, Canopy activo). Regresiones:
`e2e_s2.py --headless`, `e2e_s2_refs007.py`, `e2e_s2_frames.py`, `e2e_s3_canopy.py`,
`e2e_s2_mcp.py --headless`.

## Evidencia esperada

- `cargo test --locked` con los `s024_*`.
- `e2e_s3_ax.py` N/0 y regresiones en verde.
- `docs/benchmarks-snapshot-ax.md` con cifras reales (R14).

## Estado de la implementación (2026-12-06, Linux, CEF 154 headless)

Código: `nautaz-protocol` `ax.rs` (filtro AX puro, roles interactivos, `states`,
`AX_UNAVAILABLE`), `snapshot_delta.rs` (`snapshotId`, huella, líneas base, `diff_snapshots`),
`find.rs` (`FindLocator`, validación, comparación de nombres, resultado), `snapshot.rs`/
`command.rs`/`plan.rs`/`evidence.rs`; `nautaz-runtime` `SpaceState.snapshot_baselines`;
`nautaz-cef` `engine/devtools.rs` (sesión DevTools compartida, extraída de `canopy.rs`, con
llamadas en tubería), `engine/ax.rs` y `engine/find.rs`; `nautaz-interfaces` `observe`
`find`/campos nuevos de `snapshot` y vista compacta (`compact_find`, `delta`).

Localizadores tras fusionar la 023: `FindLocator` (`find.rs`) y `Locator` (`locator.rs`) siguen
separados. Unificarlos no es mecánico: `find` acepta `exact` en `text` (subcadena por defecto) y
no admite `ref`, y el límite es en bytes frente a caracteres; `normalize_name` duplica
`normalize_text`. La spec 025 debe unificarlos (un solo `Locator`, misma regla de nombres).

| ID | Estado | Evidencia |
| --- | --- | --- |
| R1 | Hecho | `s024_r1_*`; `e2e_s2.py --headless` 171/171, `e2e_s2_refs007.py` 78/78 sin cambios |
| R2 | Hecho | `e2e_s3_snapshot_ax.py`: `switch` con `checked`, `<option>`/`combobox`, `role=presentation`, `<legend>` como nombre del grupo, `aria-hidden`/`display:none` fuera |
| R3 | Hecho | misma ref en `dom` y `ax` (botón y campo), `click`/`fill` por ref `ax`, `STALE_REFERENCE` tras quitar el elemento |
| R4 | Hecho | `s024_r4_*` + E2E con la cuadrícula de Canopy activa |
| R5 | Hecho | `s024_r5_*` + E2E en ambos modos |
| R6 | Hecho | `s024_r6_*` + E2E en ambos modos, `STALE_REFERENCE` tras navegar, `scopeRef` `f<n>:r<m>` |
| R7 | Hecho | `s024_r7_*` (incluido `moved`) + E2E: añadido, quitado, estado cambiado, sin cambios, `parameters`, `navigated`, id desconocido |
| R8 | Hecho | `s024_r8_*`; E2E `password` `[redacted]` en `ax` |
| R9 | Hecho | `s024_r9_*`; E2E exacto/parcial/ambiguo/texto/selector/iframe/shadow/`limit`/ocultos |
| R10 | Hecho | E2E: `revision` igual tras `find`, Canopy apagado, `find` sin lease con lease activo |
| R11 | Hecho | E2E: nodo del iframe cross-origin con `derivation:"dom-js"` y `crossOrigin:true` |
| R12 | Hecho | `s024_r12_*` (mapeo del error); no se fuerza un fallo de DevTools en E2E |
| R13 | Hecho | E2E: pasos `find` y `snapshot` `ax` en `plan`, evidencia con `find`, MCP `observe` `snapshot`/`find`/`delta`; catálogo MCP 12 596 → 12 958 B (+362); fusionada con la 023 mide 13 252 B y el límite del test sube a 13 500 B |
| R14 | Hecho | `docs/benchmarks-snapshot-ax.md` |

Pruebas: `cargo test --locked` (protocolo 228, interfaces 40, raíz 106);
`examples/e2e_s3_snapshot_ax.py` 84/0/0 headless (dos corridas); regresiones
`e2e_s2.py --headless` 171/171, `e2e_s2_refs007.py` 78/78, `e2e_s2_frames.py` 25/25 (`--service`
en el display), `e2e_s2_mcp.py --headless` 51/51, `e2e_s3_canopy.py` 60/0.

Desviaciones:

- `delta`: un nodo cuyo único cambio es la posición va en `moved` (solo refs), no en `changed`
  con su `rect`. Un aviso que desplaza la página generaba 124 `changed` (30 % del snapshot);
  con `moved` el `delta` queda en el 2–6 %.
- `find`: en un paso de `plan`, `as` guarda el JSON del resultado, como el resto de pasos (no
  la primera ref).
- El E2E se llama `examples/e2e_s3_snapshot_ax.py` (no `e2e_s3_ax.py`) y cubre R13 en lugar de
  ampliar `e2e_s2_plan.py`/`e2e_s2_mcp.py` (que siguen en verde).
- El hit-test por ref acepta como impacto el *host* de un shadow root cerrado que contiene el
  elemento (las refs `ax` de shadow cerrado no daban `TARGET_OBSCURED` falso).
- Latencia: `ax` 2,3× la de `dom` con 100 nodos (binario de depuración), algo por encima de la
  hipótesis de 2×.

## Riesgos

- **Mapeo AX → ref por nodo.** `DOM.resolveNode` + `Runtime.callFunctionOn` por nodo son
  idas y vueltas por DevTools (plazo 3 s por llamada en `DevTools::call`). Con 500 nodos puede
  ser lento: medir y, si hace falta, agrupar (`Runtime.callFunctionOn` con varios argumentos) o
  bajar el límite en `ax`. A verificar en un *spike* antes de empezar.
- **Contexto de ejecución.** Para elementos de iframes same-origin, `DOM.resolveNode` devuelve
  un objeto del contexto del iframe; la ref debe registrarse en el registro del documento
  superior (como hace el probe). Hay que comprobar que `Runtime.callFunctionOn` acepta como
  argumento un objeto de otro contexto del mismo proceso, o llamar desde el contexto del
  iframe a `window.top.__nautazRefRegistryV2`. *Spike*.
- **Mundo de ejecución.** Los probes corren en el mundo principal (`execute_java_script`), igual
  que `Runtime.evaluate` sin `contextId`; las páginas pueden ver el registro (ya ocurre hoy).
- **Contadores de mutación.** `Accessibility.enable` no muta el DOM; comprobar que no altera
  `revision` (R10 lo vigila para `find`; añadir la misma comprobación a `ax`).
- **Presupuesto del catálogo MCP** (≤ 13 000 B, ~370 B libres): `find` y los campos nuevos
  compiten con la spec 023. Decidir umbral nuevo con cifras.
- **Shadow cerrado expuesto** por el árbol AX: es información que la página quiso encapsular;
  no es un riesgo de seguridad para el usuario (ya se renderiza), pero cambia lo observable.

## Dependencias

- Ninguna obligatoria. Comparte `Locator` con la 023.
- La 025 usa `find` para `{role} {string}`; sin esta spec usa el snapshot DOM.
- Reutiliza `DevTools` de la spec 015 (extraído a módulo compartido, sin cambiar Canopy).

## Preguntas abiertas

- P1. ¿`ax` pasa a ser el modo por defecto tras medir? Propuesta: no antes de una versión
  completa con las dos opciones y la tabla de D8; nunca sin aviso en la skill.
- P2. ¿Líneas base: dos por espacio bastan? ¿Exponer `snapshotId` también en `act` con
  `include.snapshot`?
- P3. ¿Árbol AX real de OOPIF (adjuntar sesiones por objetivo) en esta spec o en otra?
- P4. ¿`Accessibility.queryAXTree` es estable en CEF 154 para `find mode:"ax"`?
- P5. ¿Canopy `find` debe delegar en el `find` nuevo (misma semántica) y quedarse solo con el
  resaltado?
- P6. ¿Orden de los nodos de `interactiveOnly` por documento (actual) o por pintado/caja como
  browser-use?
