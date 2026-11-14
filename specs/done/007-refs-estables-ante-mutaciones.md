# 007 — Refs estables ante mutaciones no relacionadas

> **Estado:** done — 2026-11-14 — refs ligadas a la identidad del elemento y `revision` como modo estricto; `cargo test --locked` 193, `e2e_s2_refs007.py` 78/78, gates 190/0/0, E2 NOT-REPRODUCED. Evidencia abajo.

## Problema

Hoy cualquier mutación del DOM invalida **todas** las refs F22: el `MutationObserver` del probe vacía el registro y sube `revision`, también sin `revision` en la petición y para nodos que no se tocaron (gap G1 de `docs/gates-s2.md`, hallazgo E2 de `docs/benchmarks-s2.md`). En páginas con tickers, SPA o marcadores de atributo (MiniWoB `click-checkboxes`: el core escribe `data-tampered` en cada clic) cada acción encadenada paga un `STALE_REFERENCE` y un snapshot extra, y un `plan` no puede encadenar clics por ref.

## Resultado esperado

Una ref sigue siendo válida mientras **su elemento** siga conectado al mismo documento vivo, sin perder la garantía de F22: **una ref nunca actúa sobre un elemento distinto del que la emitió**. `revision` queda como modo estricto opt-in con la semántica actual.

## Diseño

### Modo por defecto: identidad de elemento (sin `revision`)

- El registro del probe (`window.__nautazRefRegistryV2`, uno por documento/ventana) guarda `ref → { WeakRef(elemento), WeakRef(documento) }` y `WeakMap elemento → ref`. El `MutationObserver` ya no vacía el registro: solo cuenta mutaciones (`revision`).
- Al resolver una ref sin `revision`, el probe exige: la entrada existe en el registro de este documento, el `WeakRef` sigue vivo, el elemento está `isConnected`, su `ownerDocument` es el documento con el que se emitió y ese documento está vivo (es el documento del probe o el `contentDocument` actual de un `<iframe>` conectado, recursivamente). Si falla cualquiera: `STALE_REFERENCE` y no se envía input.
- **Reemisión estable:** el mismo elemento conserva la misma ref en snapshots sucesivos y en las respuestas de acciones (`target.ref`).
- **Unicidad por espacio:** los números de ref no se reinician con cada documento. El host lleva un suelo monótono por espacio (`refFloor`, el mayor `next` visto en cualquier respuesta de probe) y un registro nuevo empieza en ese suelo. Así una ref de un documento anterior nunca se resuelve en el siguiente aunque este ya haya emitido refs (navegación → `STALE_REFERENCE`). El suelo vive en el host porque el estado JS muere con el documento.
- **Reemplazo o re-render:** un elemento sustituido por otro equivalente (misma etiqueta, texto o rol) es otro elemento: la ref antigua da `STALE_REFERENCE`. **No hay rebind automático** por semántica; el cliente pide un snapshot nuevo.
- **Mutaciones sobre el propio elemento** (atributo, clase, texto): la ref sigue siendo válida porque es el mismo elemento. Un elemento movido dentro del mismo documento (sacado y reinsertado) también: misma identidad. Moverlo a otro documento lo invalida.
- **Navegación del mismo documento** (`pushState`, fragmento): no cambia el documento, así que las refs de identidad siguen valiendo; en modo estricto el host las rechaza porque cambia `navigationId`.

### Modo estricto: `revision` (opt-in, sin cambios de contrato)

Si la petición lleva `revision`, se aplica la regla actual: el host comprueba `revision` = revisión del último snapshot y mismo `navigationId`, y el probe exige además que el contador de mutaciones de su documento siga siendo esa revisión (cualquier mutación → `STALE_REFERENCE`). Para refs de frame cross-origin `f<n>:r<m>` la revisión esperada en el frame es la que su propio probe reportó en el snapshot (guardada en el binding del frame), y el `<iframe>` anfitrión se resuelve también en estricto con la revisión de su raíz. Se eligió **no** añadir `refMode`: el campo `revision` ya expresa la intención y no rompe clientes.

### Frames y shadow DOM

- Iframes same-origin y shadow roots abiertos comparten el registro del documento superior (como hoy); el documento vivo se comprueba con la cadena de `<iframe>` anfitriones.
- Frames cross-origin: la ref vive en el registro del propio frame. Es `STALE_REFERENCE` si el frame ya no existe o no está en el último snapshot `crossOriginFrames` (como hoy), si el `<iframe>` anfitrión se desconectó, si el frame navegó (registro nuevo, números por encima del suelo) o si el elemento se desconectó.
- Antes de actuar se repite el hit-test y la accionabilidad de siempre (`TARGET_OBSCURED`, `NO_TARGET`, scroll-into-view y `OUT_OF_VIEWPORT`).

## Alcance / no alcance

- Alcance: semántica de validez de refs y de `revision` en el probe y el host (frame principal, iframes same-origin, shadow abierto, frames cross-origin), E2E real, gates y benchmark afectados.
- No alcance: AX nativo, shadow roots cerrados, cambiar el formato `rN`/`f<n>:r<m>`, rebind semántico de elementos re-renderizados, protección frente a una página hostil que reescriba el registro JS (el registro vive en el mundo de la página, como antes).

## Dependencias y supuestos

- F22/F24 (spec 003) y scroll-into-view (spec 005).
- Chromium 154 (CEF 154.5.0) soporta `WeakRef`/`WeakMap`.
- Un documento descartado al navegar no vuelve a ser el `contentDocument` de su `<iframe>`; si bfcache restaura un documento, sus refs vuelven a apuntar a sus propios elementos (no se viola F22).

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| R1 | Validez por identidad | Sin `revision`, una mutación de atributo/clase/texto en otro elemento **o en el propio** no invalida la ref y la acción cae en el mismo elemento |
| R2 | Desconexión/reemplazo | Elemento eliminado o reemplazado → `STALE_REFERENCE`, sin input |
| R3 | Navegación | Tras navegar, una ref anterior da `STALE_REFERENCE` aunque el documento nuevo ya haya emitido refs |
| R4 | Modo estricto | Con `revision`, cualquier mutación posterior al snapshot → `STALE_REFERENCE` (sin input); también para `f<n>:r<m>` con la revisión del frame |
| R5 | Refs estables | El mismo elemento devuelve la misma ref en snapshots sucesivos |
| R6 | Plan encadenado | Un `plan` encadena 3 clics por ref (sin `revision`) en una página que muta tras cada clic |
| R7 | Frames y shadow | R1, R2 y R4 se cumplen dentro de un iframe same-origin, un shadow root abierto y un frame cross-origin |
| R8 | Sin regresiones de seguridad | Hit-test (`TARGET_OBSCURED`), accionabilidad y scroll-into-view siguen igual; gates S2 en verde y el GAP G1 pasa a PASS |

## TDD

Lógica crítica host-side, en `crates/nautaz-protocol/src/refs.rs` y `SpaceState` (deben fallar primero):

1. `ref_check` sin `revision` → modo identidad (`null` al probe) para `rN` y `f<n>:r<m>`.
2. `ref_check` con `revision` → estricto con la revisión pedida para `rN` y con la revisión del frame para `f<n>:r<m>`; frame sin revisión conocida → `STALE_REFERENCE`.
3. `ref_check` rechaza refs mal formadas con `INVALID_ARGUMENT`.
4. `SpaceState::observe_ref_next` mantiene un suelo monótono que sobrevive a navegaciones y nunca baja.
5. La validación de `revision` existente (`f22_reference_parsing_and_revision_validation`) sigue en verde.

Las reglas de validez dentro del probe (JS en el renderer) se validan con E2E real: `examples/e2e_s2_refs007.py`.

## Evidencia esperada

`cargo test --locked`; `cargo build --locked --features cef-engine`; `examples/e2e_s2_refs007.py`; `examples/e2e_s2.py`, `e2e_s2_frames.py`, `e2e_s2_plan.py`, `e2e_s2_evidence.py`; `examples/gate_s2_all.py --runs 1` (G1 → PASS); `bench/repro_findings.py` (E2 NOT-REPRODUCED); MiniWoB del benchmark si es rápido.

## Riesgos y decisiones

- **Riesgo principal:** una ref de identidad sigue valiendo aunque el elemento cambie de significado (texto/rol) sin ser reemplazado. Decisión: identidad = mismo elemento, que es exactamente la garantía F22; quien necesite "nada cambió desde el snapshot" usa `revision`.
- Memoria: el registro guarda `WeakRef`, no referencias fuertes; se poda de entradas muertas al superar 4096 entradas.
- El suelo de refs solo sube con respuestas que el host leyó; una ref que el cliente nunca recibió no puede reutilizarse en su contra.

## Progreso y evidencia (2026-11-14, Linux, CEF 154.5.0)

| Requisito / paso | Estado | Evidencia |
| --- | --- | --- |
| TDD 1–3 `ref_check` | hecho | `crates/nautaz-protocol/src/refs.rs`: 4 tests `spec007_*`, rojos con `todo!()` antes de implementar |
| TDD 4 suelo de refs | hecho | `src/tests.rs::spec007_r3_ref_floor_is_monotonic_and_survives_navigation`, rojo (métodos inexistentes) antes de `SpaceState::observe_ref_next`/`ref_floor` |
| TDD 5 `revision` existente | verde | `f22_reference_parsing_and_revision_validation` sin cambios |
| Suite neutral | verde | `cargo test --locked`: 193 = 99 raíz + 2 arquitectura + 3 contrato + 13 interfaces + 24 protocolo + 49 runtime + 3 theme |
| Build real | verde | `cargo build --locked --features cef-engine` después de los tests |
| R1–R8 | hecho | `examples/e2e_s2_refs007.py` (top-level, plan, iframe same-origin, shadow abierto, frame cross-origin; overlay `TARGET_OBSCURED` y scroll-into-view): 78/78; la 2.ª corrida dio 76/2 por una carrera del propio test (el clic estricto llegó antes del siguiente tick de 120 ms del documento superior, así que aceptarlo era correcto); con una espera de 0,4 s antes de esa aserción, 78/78 en dos corridas más |
| Regresiones | verde | `e2e_s2.py` 171/171, `e2e_s2_frames.py` 25/25, `e2e_s2_plan.py` 12/12, `e2e_s2_evidence.py` 21/21 |
| R8 gates | verde | `gate_s2_all.py --runs 1`: 190 PASS / 0 FAIL / 0 GAP (gate 5: 28/0/0; antes 27/0/1 con G1 como GAP) |
| E2 | cerrado | `bench/repro_findings.py`: E1–E4 NOT-REPRODUCED; E2 detalle: sin `revision` ok, refs `r10,r12,r14` iguales antes y después del clic |
| MiniWoB | mejora medida | `bench/run.py --suite miniwob --runs 1 --strategies B,C,D --transports cli`: B 51→39 llamadas y 6→0 errores, D 65→43 y 11→0; click-checkboxes 17/5 → 7/0; 9/10 éxitos igual (scroll-text semilla 1, ajeno). Detalle en `docs/benchmarks-s2.md` |

Cambios de comportamiento visibles para clientes:

- Sin `revision`, una ref ya no caduca por mutaciones ajenas ni del propio elemento; el mismo elemento conserva la misma ref entre snapshots y en `target.ref`.
- Los números de ref no se reinician al navegar (únicos por espacio): tras una navegación las refs nuevas empiezan por encima de las anteriores.
- `capabilities.refs`: `{"validity":"element-identity","strictMode":"revision","stableAcrossSnapshots":true,"uniquePerSpace":true,"rebind":false}`.
- Con `revision` el contrato no cambia (estricto). Para `f<n>:r<m>` estricto se usa la revisión del propio frame y el `<iframe>` anfitrión se valida contra la revisión de su raíz.

Aserciones E2E actualizadas por codificar la regla anterior:

- `examples/e2e_s2_frames.py` «fresh snapshot re-issues refs in the same frame id» (`paid.ref != pay.ref`) → «fresh snapshot keeps the same frame ref for the same element» (`==`): el mismo botón conserva su ref (R5).
- `examples/gate_s2_dom.py` (ticker sin `revision`): la rama GAP de G1 se sustituye por un check obligatorio.
- `examples/e2e_s2.py`: ninguna. Todas sus comprobaciones de stale usan `revision` (estricto) o navegan.

Benchmark: las políticas B/C/D envían refs sin `revision` y C encadena clics por ref en el `plan`; `bench/run.py --strict-refs` reproduce las políticas anteriores.

Límites conocidos (no bloquean el cierre):

- Una ref de identidad sigue valiendo si su elemento cambia de texto o rol sin reemplazarse; quien necesite «nada cambió» usa `revision`.
- Sin rebind: un componente que re-renderiza su nodo invalida la ref; hay que pedir un snapshot.
- El registro vive en el mundo JS de la página (como antes): una página hostil podría manipularlo; F22 no protege contra eso.
- La navegación same-document (`pushState`/fragmento) no invalida refs de identidad; sí las estrictas.
