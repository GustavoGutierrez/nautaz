# 005 — Brechas de control detectadas al operar el navegador

> **Estado:** done — 2026-11-14 — B01–B17 auditadas contra el código con evidencia ejecutada: todas resueltas (B05 `networkQuiet` y el scroll-into-view de refs de B06 se implementaron en esta auditoría), con las partes fuera de alcance justificadas; hallazgos E1/E3/E4 del benchmark corregidos y E2 (G1) derivado a la spec 007. Ver "Auditoría".

Registro de capacidades que faltaron al controlar Nautaz Browser desde un agente en sesiones reales (2026-10-20): DeepL (cambiar idioma y traducir) y Google (buscar y leer resultados). Cada brecha indica la evidencia observada, su impacto y si la especificación ya la cubre. Las columnas "Evidencia" describen lo ocurrido; la causa se marca como no verificada cuando no se investigó.

Los IDs `B01…` son de este documento. `F##` remite a [S2](../003-control-e2e-observabilidad.md) y [S3](../backlog/004-plataformas-rendimiento-release.md). "No cubierto" significa que ningún requerimiento F lo exige explícitamente: candidato a añadirse a S2.

## Prioridad alta (bloquearon o forzaron rodeos)

| ID | Brecha | Evidencia observada | Impacto | Cobertura |
| --- | --- | --- | --- | --- |
| B01 | **Teclas especiales y atajos** (Enter, Tab, Escape, flechas, Backspace, Ctrl+A…) | En Google, `type` con `"\r"` insertó un salto de línea en el cuadro (el campo creció a dos líneas) y no lanzó la búsqueda; hubo que hacer clic en "Buscar con Google". | No se puede enviar formularios ni navegar por teclado ni cerrar menús. | F23 (`press`) |
| B02 | **URL final y título de la página actual** | Tras buscar, `status.url` siguió en `https://www.google.com/` con la página ya en resultados (guarda la URL *solicitada*). El agente no sabe dónde está. | No se puede verificar una navegación ni detectar redirecciones. | Nota en S1 (`navigationId`); sin F explícito → no cubierto como requerimiento |
| B03 | **Leer texto de la página** (texto visible, AX/DOM acotado) | Los títulos y descripciones de los resultados se leyeron a partir de capturas (visión), no del DOM. Frágil con tipografía pequeña y sin texto copiable. | Lentitud, coste de tokens y riesgo de errores de lectura. | F21 |
| B04 | **Feedback de acierto en `click` / `type`** (qué elemento recibió el evento) | Un clic en (430,397) con el menú ya cerrado devolvió `accepted:true` sin efecto alguno; `type` tampoco informa si había un campo enfocado. | Fallos silenciosos: solo se detectan mirando otra captura. | F23 (hit test, "fallos explicables"); foco actual → no cubierto |
| B05 | **Esperas por condición** (texto, selector, URL, red inactiva) | La traducción de DeepL se esperó con una pausa fija de 5 s. Para las capturas hubo que construir un helper que espera `frameGeneration` nuevo + 1.2 s sin cambios (heurística). | Pausas ciegas o heurísticas locales; no hay forma de esperar "ya apareció X". | F25 (red inactiva no está explícita) |
| B06 | **Referencias a elementos en vez de coordenadas** | Todo el flujo dependió de coordenadas leídas en capturas (p. ej. banner de cookies de DeepL, selector de idioma). Cambian con el layout, el idioma o el banner. | Scripts frágiles; hay que recapturar antes de cada clic. | F22, F23 |
| B07 | **Detección de navegación iniciada por clic** | Al pulsar "Buscar con Google", `status.phase` siguió en `loaded` y `frameGeneration` apenas cambió justo después; la página de resultados llegó segundos más tarde. No hay evento ni `navigationId` que marque "empezó una navegación nueva". | No se sabe cuándo está lista la página siguiente. | Nota en S1 (`navigationId`, `viewportRevision`); F25 |

## Prioridad media

| ID | Brecha | Evidencia observada | Impacto | Cobertura |
| --- | --- | --- | --- | --- |
| B08 | **Reemplazar/borrar texto** (`fill`, `clear`) | `type` solo inserta en el foco y no borra el valor previo (limitación ya documentada). Para cambiar un campo ya escrito no hay forma directa. | Campos con contenido previo quedan mal. | F23 (`fill`) |
| B09 | **Scroll con control** (a un punto, hasta un elemento, hasta el final, leer posición) | `scroll` rueda siempre en el centro del viewport con `delta_y` cuyo signo es el inverso al intuitivo (positivo = arriba). Para llegar al tercer resultado hubo que adivinar -700 y recapturar. No se puede leer el `scrollY` ni el alto total. | Exploración de páginas largas ineficiente. | F23 (scroll-into-view); posición de scroll y ruedas locales → no cubierto |
| B10 | **Capturas de página completa, elemento y recorte; cursor opcional** | `screenshot` solo devuelve el viewport; `cursorIncluded:false`. Para ver más contenido hay que hacer scroll y repetir. | Más capturas/tokens y no se ve dónde cayó el clic. | F30 |
| B11 | **Popups y enlaces `target=_blank`** | `window.open` devuelve `null` y los popups se bloquean por política (verificado en e2e). Un enlace que abre pestaña nueva se pierde sin aviso. | Flujos de login/OAuth o descargas por popup imposibles. | F36 |
| B12 | **Control de tema, idioma y zona** (color-scheme, locale, timezone, DPR, UA) | Los resultados de Google salieron en **tema oscuro** sin pedirlo, y la home en "Colombia"/español sin elegirlo. No se investigó qué lo determina (no verificado). El agente no puede fijarlo para reproducir. | Capturas y comportamiento no reproducibles entre máquinas. | F29 |
| B13 | **Perfil/caché separado por instancia** | `root_cache_path` no está configurado: lanzar una segunda instancia mientras corría otra falló con `CEF initialize failed` ("Se está abriendo en una sesión de navegador existente"). | Imposible ejecutar varios agentes o pruebas en paralelo. | F45/F47 no lo exigen explícitamente → no cubierto |

## Prioridad baja / ergonomía

| ID | Brecha | Evidencia observada | Impacto | Cobertura |
| --- | --- | --- | --- | --- |
| B14 | **Clic derecho, doble clic, modificadores, hover y arrastre** | Solo existe clic izquierdo simple. | Menús contextuales, selección de texto, drag&drop y tooltips inaccesibles. | F23 (hover, drag, touch); doble/derecho/modificadores no explícitos |
| B15 | **Eventos y diálogos de la página** (alert/confirm/beforeunload), consola, errores JS y red | No hay canal de eventos; no se sabe si la página lanzó un diálogo o falló una petición. | Depuración e2e ciega. | F28, F36 |
| B16 | **Cliente/daemon y planes en una llamada** | Para controlar desde un agente sin pipe abierto hubo que escribir `session_driver.py` + `send.sh`, y un helper local (acción → esperar frame fresco y estable → captura) que debería ser una operación del producto. Un error de ids repetidos del helper devolvió respuestas viejas. | Mucha lógica de cliente duplicada y propensa a errores. | F16, F19 |
| B17 | **Banners de cookies y consentimiento** | En DeepL hubo que cerrar el aviso a mano con un clic por coordenadas. | Ruido recurrente en casi cualquier sitio. | No cubierto (candidato a política opt-in o utilidad) |

## Qué haría falta primero (orden sugerido)

1. **B01 + B04** (`press`, y respuesta de `click`/`type` con elemento destino y foco): desbloquean formularios y dan feedback sin capturas.
2. **B02 + B07** (`navigationId`, URL final, título, evento de navegación): permiten saber dónde se está y cuándo terminó de cargar.
3. **B03 + B05** (texto/AX de la página y esperas por condición): sustituyen la lectura por visión y las pausas.
4. **B06** (referencias vinculadas a documento/revisión) una vez exista el snapshot.
5. **B13** (perfil temporal por instancia) antes de cualquier uso con varios agentes.

Estas brechas se alinean con F16–F25 de S2. Las que no estaban cubiertas ya se redactaron como requerimientos **F49–F55** y criterios añadidos en la sección "Ampliación derivada de pruebas reales" de [S2](../003-control-e2e-observabilidad.md) (con casos de uso UC12–UC15). Estado de implementación: ver "Auditoría" (2026-11-14).

## Auditoría (2026-11-14)

Cada brecha se comprobó contra el código actual (binario `cargo build --locked --features cef-engine`, Linux, display existente, sin `--xephyr`) con un test o E2E ejecutado en esta sesión; no se marcó nada como resuelto solo por la documentación. Comandos y resultados en "Evidencia ejecutada".

| Brecha | Estado | Requisito / comando | Evidencia |
| --- | --- | --- | --- |
| B01 teclas y atajos | resuelta | F23 `press` (teclas con nombre y acordes), `type` rechaza controles con `USE_PRESS` | `e2e_s2.py` ("press Enter submits…", "type \r -> USE_PRESS", "named chords accepted"); `gate_s2_keyboard.py` UC12 22/0/0 |
| B02 URL final y título | resuelta | F50 `status.url`/`title`/`requestedUrl`/`navigationId`/eventos | `e2e_s2.py` ("F50 final url and title", "F50 redirect…", "F50 click does not rewrite requestedUrl") |
| B03 leer texto de la página | resuelta | F21 `snapshot` DOM/JS acotado (rol/texto/scope/paginación; `maxDepth` 32 y `total` real tras B8) | `gate_s2_search.py` UC15 12/0/0 (top-N desde el DOM, sin `screenshot`); `e2e_s2_snapshot_realsite.py` 11/11. **Fuera de alcance:** repetir la sesión sobre Google real: responde con su página anti-bot `/sorry` (CAPTCHA), que no se intenta sortear nunca; se valida con un buscador local equivalente. El snapshot es DOM, no AX nativo (decisión de F21) |
| B04 feedback de `click`/`type` | resuelta | F49 `target`/`focus`, `NO_TARGET`/`NO_FOCUS` | `e2e_s2.py` ("F49 click empty area -> NO_TARGET", "F49 NO_FOCUS sends no input"); `gate_s2_keyboard.py` UC13 |
| B05 esperas por condición | resuelta (completada aquí) | F25 `wait` load/domReady/selector/text/role/url/all + **`networkQuiet`** nuevo (`idleMs` 100–10000, `maxInflight` 0–8); también en `act` y `plan` | `e2e_s2.py` (F25); `e2e_s2_gaps005.py` B05 ×13 (espera el fetch lento, long-poll bloquea salvo `maxInflight` explícito, `act`/`plan`, límites); TDD `b05_network_*`. `response` sigue `UNSUPPORTED_CONDITION` (no lo pedía B05) |
| B06 refs en vez de coordenadas | resuelta (completada aquí) | F22 refs con `revision`/`STALE_REFERENCE`, hit-test `TARGET_OBSCURED`; **scroll-into-view** nuevo para refs fuera del viewport (`target.scrolledIntoView`) | `e2e_s2.py` (F22/F54 por ref); `gate_s2_dom.py` 27/0/1; `e2e_s2_gaps005.py` F23 ×6. Límite conocido G1 (toda mutación invalida todas las refs) → spec [007](../backlog/007-refs-estables-ante-mutaciones.md) |
| B07 navegación iniciada por clic | resuelta | F50 `navigationId` por navegación de clic/formulario + eventos start/commit/finish | `e2e_s2.py` ("F50 click navigation allocates one id", "F50 form Enter allocates one id", "F50 start/commit/finish events") |
| B08 reemplazar/borrar texto | resuelta | F23 `fill`/`clear` | `e2e_s2.py` ("fill replaces hola with mundo", "clear + Enter submits empty value", "F22 fill/clear by ref") |
| B09 scroll con control | resuelta | F51 `scrollTo` (punto/ref/borde), `scrollBy` (Y positivo abajo), métricas | `e2e_s2.py` ("F51 scrollTo absolute", "F51 scrollBy positive Y goes down", "F51 scrollTo ref", "F51 scroll metrics are present") |
| B10 capturas completas/elemento/recorte, cursor | resuelta | F30 `screenshot` viewport/fullPage/element/clip, cursor opcional | `e2e_s2_capture.py` 13/13 |
| B11 popups y `target=_blank` | resuelta | F36 `policy.popups` child/sameSpace/block con `popupEvents` | `e2e_s2_dialogs.py` 26/26. `window.opener` no se preserva (documentado en F36) |
| B12 tema, idioma y zona | resuelta | F29 `emulation` (DPR/UA/acceptLanguage/timezone/colorScheme/reducedMotion/touch) en `status.emulation` | `e2e_s2_emulation.py` 17/17. Sin `emulation` la página sigue el tema del sistema: para reproducir hay que fijarlo. **Fuera de alcance:** la región que el sitio deduce por IP (Google "Colombia") es decisión del servidor |
| B13 perfil por instancia | resuelta | F53 perfil temporal por proceso, `--profile`, `PROFILE_BUSY` | `e2e_s2_profiles.py` 21/21; `gate_s2_parallel.py` UC14 24/0/0 |
| B14 ratón completo, hover, drag | resuelta | F52 botones/doble clic/modificadores/rueda; F23 hover/drag | `e2e_s2.py` ("F52 right/double/middle/modifier click", "F52 wheel at point", "F23 hover/drag…") |
| B15 diálogos, consola y red | resuelta | F36 `dialog`/`policy`, F28 `console`, F26 `resources` | `e2e_s2_dialogs.py` 26/26; `e2e_s2_observability.py` 16/16 en el binario final (15/15 en una corrida previa: el error JS no capturado no siempre llega; los redirects de CEF siguen como GAP documentado) |
| B16 daemon y planes en una llamada | resuelta | F16 `serve`/`cli` (una petición por conexión), F19 `plan`, F54 `act` | `e2e_s2_cli.py` 30/30; `e2e_s2_plan.py` 12/12; `e2e_s2_gaps005.py` B16 (dos peticiones concurrentes con el mismo id reciben cada una su respuesta) |
| B17 banners de consentimiento | resuelta | F55 `consent` explícito y opt-in (reject/accept, `acceptMarketing` obligatorio) | `e2e_s2_consent.py` 12/12. **Fuera de alcance por decisión:** auto-detección y descarte automático (F55: por defecto no se toca el banner) |

### Hallazgos del benchmark (`docs/benchmarks-s2.md`)

| Hallazgo | Estado | Cambio | Evidencia |
| --- | --- | --- | --- |
| E1 truncado silencioso de `value`/`name` | resuelto | Nodos con `valueTruncated` + `valueLength` / `nameTruncated`; `fieldsTruncated` por página; `valueMaxChars` 1–20000 (500 por defecto) para leer un valor largo entero; un valor redactado nunca lleva marca ni longitud | TDD `e1_snapshot_*`; `e2e_s2_gaps005.py` E1 ×6; `bench/repro_findings.py` NOT-REPRODUCED |
| E2 una mutación invalida todas las refs (G1) | seguimiento | Sin rediseño aquí | Spec [007](../backlog/007-refs-estables-ante-mutaciones.md); `bench/repro_findings.py` sigue REPRO |
| E3 clic por ref fuera del viewport → `COMMAND_ERROR` | resuelto | Scroll-into-view (centro) y nuevo hit-test; si sigue fuera (p. ej. `position:fixed`), `OUT_OF_VIEWPORT` tipado con `point`/`viewport` (también para clics por punto) | TDD `e3_point_outside_viewport_is_typed`; `e2e_s2_gaps005.py` E3 ×2; `bench/repro_findings.py` NOT-REPRODUCED |
| E4 `NO_FRAME` tras `wait load` | resuelto | `wait load` exige primer frame pintado; `screenshot` espera el primer frame hasta 1,5 s | `e2e_s2_gaps005.py` E4 (8 espacios nuevos, 0 `NO_FRAME`); `bench/repro_findings.py` 0/10 |

### Evidencia ejecutada

- `cargo test --locked`: 174 pruebas (98 raíz + 2 arquitectura + 3 contrato + 12 interfaces + 20 protocolo + 36 runtime + 3 theme). TDD en rojo primero: `b05_network_quiet_condition_serde_and_bounds`, `b05_network_activity_tracks_pending_requests_and_idle_window`, `e1_snapshot_marks_truncated_fields_and_never_for_redacted_values`, `e1_snapshot_value_max_chars_bounds`, `e3_point_outside_viewport_is_typed`.
- `cargo build --locked --features cef-engine` después de los tests.
- Binario final: `examples/e2e_s2_gaps005.py` 29/29; `e2e_s2.py` 171/171; `e2e_s2_dialogs.py` 26/26 (se corrigió una aserción obsoleta del propio script: comparaba `policies` entero y F35 añadió claves de descarga); `e2e_s2_capture.py` 13/13; `e2e_s2_plan.py` 12/12; `e2e_s2_mcp.py` 33/33; `e2e_s2_snapshot_realsite.py` 11/11; `e2e_s2_frames.py` 25/25; `e2e_s2_touch.py` 28/28; `e2e_s2_evidence.py` 21/21; `gate_s2_all.py --runs 1` 189 PASS / 0 FAIL / 1 GAP (G1); `bench/repro_findings.py`: E1/E3/E4 NOT-REPRODUCED, E2 REPRO.
- Binario final: `e2e_s2_profiles.py` 21/21, `e2e_s2_cli.py` 30/30, `e2e_s2_emulation.py` 17/17, `e2e_s2_consent.py` 12/12 y `e2e_s2_observability.py` 16/16 (GAP CEF de redirects).

Seguimiento: spec [007](../backlog/007-refs-estables-ante-mutaciones.md) (G1/E2). Ninguna brecha de plataformas: nada para la spec 004.
