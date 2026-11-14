# S2 — control para agentes, E2E y observabilidad

> **Estado:** done — 2026-11-14 — suite completa en `main` `b8fb2a5` con CEF 154.5.0: `cargo test --locked` y `--workspace` 174/174, builds `cef-engine,recording` y `cef-check,desktop`, `smoke.py` PASS, `e2e_s1.py` 25/26 (solo el check de puntero físico, documentado), 21 scripts `e2e_s2*.py` en verde y `gate_s2_all.py --runs 3` 189/0/1 (G1) por corrida. Pendientes derivados a 004 y 007. Ver "Cierre".

Estado: especificación a implementar sobre S1. Ampliada el 2026-10-20 con F49–F55 y UC12–UC15 a partir de brechas observadas operando el navegador (ver sección "Ampliación derivada de pruebas reales"). Depende del gate CEF Linux de S1 (done). Implementación en curso desde 2026-10-21; ver "Progreso de ejecución".

## Objetivo

Pasar de input por coordenadas a un workspace operable con pocas llamadas, observación semántica, condiciones de espera, evidencias y diagnósticos. El contrato debe ser el mismo desde CLI, MCP y Gherkin.

## Requerimientos funcionales

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| F16 | Daemon persistente y CLI nativa Rust | CLI reutiliza espacios; pipe Unix/Named Pipe Windows con ACL de usuario |
| F17 | MCP stdio | handshake, tools/list, tools/call, cancelación; respuestas estructuradas y artifacts |
| F18 | Skill breve para agentes | Describe cuándo observar/actuar, rutas y errores; no carga todo el manual al contexto |
| F19 | Lotes y planes tipados | Variables de resultado, 1..64 pasos, condiciones, deadline y stop-on-error |
| F20 | Ownership y leases por espacio | Dos agentes no escriben simultáneamente en un mismo espacio |
| F21 | Snapshot AX/DOM acotado | Filtro por región/rol, paginación y presupuesto; redacción de valores sensibles |
| F22 | Referencias accionables | `ref` vinculado a session/frame/document/revision; rechazar referencia obsoleta |
| F23 | Click/fill/press/select/hover/drag/touch | Actionability, hit test, scroll-into-view y geometría; fallos explicables |
| F24 | Iframes/OOPIF/shadow DOM | Enumerar targets/frames y actuar en contexto correcto sin romper origen |
| F25 | Esperas por condición | DOM ready/load/selector/role/text/URL/response/business-ready y timeout |
| F26 | Inventario de recursos | JS/CSS/fuentes/imágenes/media, URLs, estado, bytes, caché, iniciador, duración |
| F27 | Código inline y assets dinámicos | Separar scripts inline, módulos, imports CSS y requests; no contar todo como un fichero JS |
| F28 | Consola, errores JS y red | Buffers bounded, redacción, filtros y exportación por consulta |
| F29 | Responsive reproducible | Viewport, DPR, UA, touch, locale/timezone/color-scheme, reduced-motion |
| F30 | Capturas | Viewport/full-page/elemento/clip; esperar revisión correcta; cursor opcional |
| F31 | Grabación bajo demanda | Start/stop, timestamps, fps, dropped frames, cursor opcional y fichero reproducible |
| F32 | Runner Gherkin | Parser oficial, steps tipados, fixtures, hooks, Scenario Outline y reports JUnit/JSON |
| F33 | Métricas locales | CWV y recursos con origen/unidad/ventana/estado de validez |
| F34 | Consulta CrUX | API key externa, URL/origen, form factor, periodo y ausencia de datos explícita |
| F35 | Descargas/uploads controlados | Paths bajo carpeta autorizada, cuotas, hashes; nunca diálogo de escritorio |
| F36 | Dialogs, popup y navegación nueva | Emitir eventos; aceptar/rechazar dialog; popup como contexto hijo bajo política |
| F37 | Cancelación/stop del usuario | Canal de control prioritario que no espera detrás de acciones largas |
| F38 | Replay de evidencia | Timeline acciones/frames/eventos; distingue replay visual de reejecución |
| F49 | Resultado accionable de input | `click`/`type`/`press` devuelven elemento destino (ref, rol, nombre, rect), foco antes/después y si el evento llegó a algo accionable. Un clic sin objetivo falla con `NO_TARGET`; `type` sin campo enfocado falla con `NO_FOCUS`. Sin éxito silencioso |
| F50 | Estado de navegación | `navigationId` que cambia con cada navegación (incluida la iniciada por clic o formulario), URL final, título, redirecciones, `back`/`forward`/`reload` y eventos start/commit/finish/fail. `status.url` deja de ser solo la URL solicitada |
| F51 | Scroll controlado | Leer posición (`scrollX/Y`) y tamaño total; scroll a punto, a elemento y a extremos; convención de signo única y documentada (`delta_y` positivo = abajo, a decidir en el ADR; hoy S1 usa positivo = arriba) |
| F52 | Ratón completo | Doble clic, clic derecho y medio, modificadores (Shift/Ctrl/Alt/Meta) y rueda en un punto. Hover y drag siguen en F23 |
| F53 | Perfil aislado por instancia | Cada proceso usa su propio `root_cache_path` (temporal por defecto). Dos instancias simultáneas no se bloquean; un perfil persistente ocupado devuelve un error claro (no `CEF initialize failed` genérico) |
| F54 | Actuar y observar en una llamada | Una operación ejecuta la acción, espera frame fresco y estable (o una condición de F25) y devuelve captura/snapshot y estado de navegación. Sustituye heurísticas de espera en el cliente; no requiere un plan completo de F19. La acción `click` acepta `ref`+`revision` (F22) o coordenadas |
| F55 | Avisos de consentimiento | Política explícita y opt-in para descartar banners de cookies; por defecto no se acepta marketing ni se oculta el banner. Cada decisión queda en el timeline de evidencia |

## Contrato unificado propuesto

Envolver operaciones en `requestId`, `spaceId`, `lease`, `deadlineMs`, `navigationId`, `outputBudget`. Respuesta: `ok`, `result`, `error.code`, `timing`, `revision`, `artifacts[]`, `truncated`, `nextCursor`. Un error no debe devolver gigabytes de DOM o logs. Resultados binarios se devuelven como URI/path/resource; bytes solo bajo solicitud explícita.

MCP expone inicialmente cinco herramientas: `workspace`, `observe`, `act`, `run`, `inspect`. Cada una tiene un schema finito y discriminado. No exponer CDP arbitrario por defecto. CLI tiene subcomandos equivalentes, `--json` y pipe persistente opcional. La compatibilidad del transporte no debe duplicar el comportamiento del motor.

### Plan en una llamada

```json
{
  "spaceId":"s1",
  "deadlineMs":15000,
  "steps":[
    {"op":"navigate","url":"http://localhost:3000/login"},
    {"op":"wait","condition":{"role":"textbox","name":"Correo"}},
    {"op":"fill","target":{"role":"textbox","name":"Correo"},"valueFromSecret":"test.email"},
    {"op":"click","target":{"role":"button","name":"Continuar"}},
    {"op":"assert","condition":{"text":"Bienvenido"}}
  ],
  "output":{"mode":"summary","artifactsOnFailure":true}
}
```

Este schema es propuesta S2, no compatible aún con la CLI S1. No se ejecuta código arbitrario del agente. Cada paso conoce si produce efectos: no reintentar clicks/pagos/envíos automáticamente. Los retries solo para lectura o precondiciones seguras; cancelación puede dejar efectos parciales, reportarlos.

## Consumo de tokens

El ahorro depende más del número de rondas y salida que de CLI vs MCP. Medir la misma tarea con el mismo modelo y tokenizer, incluyendo catálogo de herramientas, skill, argumentos, resultados, imágenes y errores. Informar tokens de entrada/salida y llamadas por tarea; no usar caracteres como si fueran tokens.

Estrategia: snapshot inicial compacto, referencias cortas estables por revisión, diffs cuando proceda, `limit`/`fields`/`scope`, sumarización determinista, planes locales y captura visual solo cuando aporte información. Si un diff pierde contexto, exigir snapshot completo. Una consulta a recursos devuelve conteos primero y listas paginadas después. No enviar todo el árbol AX en cada click.

## Instrumentación de recursos y carga

Usar observer DevTools integrado en CEF y correlación de request/session/frame. Activar antes de navegar. Capturar redirects, failures, served-from-cache, service worker, worker/OOPIF según capacidades; declarar cobertura parcial si un target no está instrumentado. JS/CSS no se clasifican solo por extensión: considerar resource type y MIME.

Cada recurso: requestId, URL redactada, tipo, método, status, initiator, start/end monotónico, encoded/decoded/transfer bytes si disponibles, cache/source, frameId. No guardar cuerpos ni cookies por defecto. Distinguir 20 requests de 18 URLs únicas, scripts declarados de scripts cargados y bytes transferidos de descomprimidos.

Carga: `created → navigating → dom-ready → loaded`, con `failed/crashed/closed`; flags paralelos `networkQuiet` y `appReady`. Un `load` no implica que la SPA terminó. `networkQuiet` excluye streams/WebSockets según política explícita y espera ventana configurable (por ejemplo 500 ms); nunca criterio universal. Cada navegación tiene ID monotónico para ignorar eventos tardíos de la anterior.

## Core Web Vitals y CrUX

| Dato | Fuente | Semántica |
| --- | --- | --- |
| LCP | web-vitals/PerformanceObserver en la página | Valor local, candidato/final según lifecycle; no capturarlo tarde sin buffered |
| CLS | web-vitals | Ventanas de sesión, excluir interacciones conforme definición |
| INP | web-vitals + interacciones reales | Sin interacción → no disponible, nunca cero inventado |
| FCP, TTFB | Performance API/web-vitals | Métricas adicionales, no todas son CWV |
| JS heap | CDP Runtime/Performance | Heap JS, no memoria total de página |
| CPU, RSS | APIs de SO y process IDs Chromium | Ventana y procesos incluidos; shared/unattributed explícitos |
| CrUX | API Chrome UX Report | Campo agregado; periodo de la respuesta, percentil/histograma, URL/origen |

`web-vitals` es una biblioteca JS pequeña ejecutada dentro de las páginas instrumentadas; que el host sea Rust no elimina el JavaScript que requiere observar APIs web. Inyectar mediante lifecycle/instrumentación controlada, nunca exponer funciones del host al sitio. Registrar flags, visibility, navegación, warm/cold y actividad. El navegador de laboratorio no reproduce por sí solo la población real de Chrome.

CrUX requiere API key y elegibilidad de URL/origen. Manejar `NO_DATA`, cuotas, timeout y cache; no enviar dominios internos ni URL sensible sin solicitud. No afirmar que el localhost tiene CrUX. La consulta de campo no debe bloquear navegación y no reemplaza la medición local.

## Grabación y screenshot

Capturas PNG y JPEG/WebP opcional. El cursor es overlay independiente: screenshot por defecto sin cursor; evidencia de acciones puede incluirlo con metadata. Full-page tiene límites de píxeles y estrategia por tiles; tratar sticky/fixed y lazy-load, sin prometer identidad con un solo viewport.

Grabar únicamente cuando se solicite: capturar frames por timestamp, cola bounded, drop contabilizado, resolución/fps configurables, duración y cuota de disco. Primera opción de interoperabilidad: WebM/VP8 o VP9 mediante backend de encoding con licencia auditada. No inventar un codec ni confundir secuencia PNG con video. Revisar libvpx/FFmpeg o alternativas antes de incorporarlas; selección final tras PoC de latencia y revisión de distribución. Audio es opcional y fuera de S2 inicial.

## Ampliación derivada de pruebas reales

Origen: sesiones de operación sobre DeepL y Google con el binario S1 (ver [005 — Brechas de control](005-brechas-de-control.md), IDs `B01…B17`). Los requerimientos F49–F55 cubren lo que ningún F anterior exigía; esta tabla añade criterios de aceptación a los ya existentes.

| Requerimiento | Criterio añadido | Brecha |
| --- | --- | --- |
| F23 | `press` con teclas con nombre (`Enter`, `Tab`, `Escape`, flechas, `Backspace`) y acordes (`Ctrl+A`). Enviar `Enter` en un campo de formulario del fixture lo envía y cambia `navigationId`. `fill` reemplaza el valor previo; `clear` lo vacía | B01, B08 |
| F23 | `type` rechaza caracteres de control (p. ej. `\r`, `\t`) con error `USE_PRESS` en vez de insertarlos como texto | B01 |
| F21 | Extracción de texto visible y AX acotada por región/rol con presupuesto; sustituye la lectura de capturas por visión | B03 |
| F22 | Referencias vinculadas a documento y revisión; tras una navegación devuelven `STALE_REFERENCE`, nunca actúan sobre otro elemento | B06 |
| F25 | Condiciones por texto, selector, URL y **red inactiva** (ventana configurable); además de las ya listadas | B05 |
| F29 | `color-scheme`, locale, timezone, DPR y UA fijables y devueltos por `status`/`capabilities`; sin dependencia del tema del sistema | B12 |
| F30 | Página completa, elemento y recorte; cursor opcional en la captura | B10 |
| F36 | `window.open` y enlaces `target=_blank` emiten evento con contexto hijo bajo política; nunca se pierden en silencio | B11 |
| F16/F19 | El cliente no necesita mantener un pipe abierto ni reimplementar esperas; identificadores de petición únicos por sesión (evitar respuestas ajenas con ids repetidos) | B16 |

### Casos de uso añadidos

- **UC12 — formulario por teclado:** fixture con un campo y envío por `Enter`. `type` + `press Enter` envía el formulario; `navigationId` aumenta, la URL final y el título corresponden a la página nueva y no se hizo clic por coordenadas.
- **UC13 — acción sin efecto:** clic en una zona vacía devuelve `NO_TARGET`, no `accepted`; `type` sin foco devuelve `NO_FOCUS`. El estado de la página no cambia.
- **UC14 — instancias paralelas:** dos procesos arrancan a la vez con perfiles distintos y ninguno falla ni ve las cookies del otro. Un perfil persistente ya abierto produce un error que lo nombra.
- **UC15 — buscar y leer:** abrir una página de buscador, escribir, enviar con `Enter`, esperar por texto o red inactiva y devolver el texto de los N primeros resultados desde el DOM, sin capturas.

### Orden sugerido

1. F49 + F23 (`press`/`fill`) + F50: desbloquean formularios y dan feedback verificable.
2. F21 + F25 + F54: lectura por texto y esperas por condición sin heurísticas de cliente.
3. F22 sobre el snapshot; F51/F52/F30 como mejoras de exploración.
4. F53 antes de cualquier uso con varios agentes.
5. F55 y F29 al preparar el corpus de benchmark reproducible.

## Progreso de ejecución

| Fecha | Slice | Estado | Evidencia |
| --- | --- | --- | --- |
| 2026-10-21 | A — F23 parcial: `press`, `fill`, `clear`; `type` rechaza controles | verificado | `cargo test` 16/16; `e2e_s2.py` 22/22; `smoke.py` OK |
| 2026-10-21 | B — F49 target/foco + F50 navegación | verificado | `cargo test` 26/26; `e2e_s2.py` 69/69; `NO_TARGET`/`NO_FOCUS`, URL final/título, eventos, redirects, back/forward/reload |
| 2026-10-21 | C — F21 snapshot + F25 wait + F54 act | verificado | `cargo test` 30/30; `e2e_s2.py` 115/115; snapshot DOM acotado, redacción, waits, act |
| 2026-10-21 | D — F22 refs + F23 select/hover/drag + F51 scroll + F52 mouse | verificado | `cargo test` 35/35; `e2e_s2.py` 153/153; `STALE_REFERENCE`, scroll/mouse completo |
| 2026-10-21 | E — F53 perfil aislado | verificado | `cargo test` 42/42; `e2e_s2_profiles.py` 21/21; temp/persistent, lock, `PROFILE_BUSY` |
| 2026-10-21 | F — F16 daemon/CLI + F20 leases + F18 skill | verificado | `cargo test` 49/49; `e2e_s2_cli.py` 30/30; socket/leases/skill |
| 2026-10-21 | G — F19 planes tipados | verificado | `cargo test` 53/53; `e2e_s2_plan.py` 12/12; variables/deadline/stopOnError |
| 2026-10-21 | H — F17 MCP stdio | verificado | `cargo test` 58/58; `e2e_s2_mcp.py` 33/33; cinco tools, sin DISPLAY |
| 2026-10-21 | I — F30 capturas avanzadas | verificado | `cargo test` 63/63; `e2e_s2_capture.py` 13/13; viewport/fullPage/element/clip |
| 2026-10-21 | J — F26/F27/F28 recursos/assets/consola | verificado | `cargo test` 69/69; `e2e_s2_observability.py` 16/16; buffers/redacción/filtros |
| 2026-10-21 | K — F29 emulación responsive | verificado | `cargo test` 72/72; `e2e_s2_emulation.py` 17/17; DPR/UA/idioma/timezone/color/reduced/touch/reset/persistencia; DPR vía DevTools; emulación directa, no MCP |
| 2026-10-21 | L — F55 consentimiento explícito | verificado | `cargo test` 75/75; `e2e_s2_consent.py` 12/12; default off, reject/accept, acceptMarketing, targets ref/selector/text, eventos 32+dropped, lease; sin MCP tool |
| 2026-10-21 | M — F33 métricas locales | verificado | `cargo test` 78/78; `e2e_s2_metrics.py` 21/21; lab/fieldData, navegación/paint/FCP/LCP/CLS, INP `no interaction`, heap Chrome-only, entorno, PerformanceResourceTiming, scope/limit/since/redacción |
| 2026-10-21 | N — F34 CrUX de campo | verificado | `cargo test` 83/83; `e2e_s2_crux.py` 15/15 con mock local y key dummy; URL/origen, header, caché TTL, guard interno/allow, no-data/quota/unavailable/malformed, sin key; sin llamada real |
| 2026-10-21 | O — F37 cancelación real | verificado | `cargo test` 87/87; `e2e_s2_cancel.py` 13/13 con dos clientes CLI y Xephyr; listener separado, generaciones, CANCELLED/PLAN_CANCELLED, abortos ~0.05/0.09/0.10 s, semántica parcial, lease y no sticky |
| 2026-10-21 | P — F32 runner Gherkin | verificado | `cargo test` 91/91; `e2e_s2_gherkin.py` 14/14; parser oficial 0.16, pasos ES/EN, Background/Outline, tags, secretos redactados, JSON/JUnit, exit 0/1/2; sin CEF/display |
| 2026-10-23 | Q — F54 `act` por ref (F22) | verificado | `cargo test` 104/104; `e2e_s2.py` 158/158; `click` por `ref`/`revision` en `act`, `STALE_REFERENCE` tras mutación y navegación sin input, coordenadas siguen válidas |
| 2026-10-23 | R — F24 iframes same-origin + shadow DOM abierto | parcial | `cargo test` 105/105; `e2e_s2.py` 171/171; nodos con `frame`/`shadow`, fill/click por ref dentro de iframe, `STALE_REFERENCE` por mutación en iframe y shadow root; un iframe cross-origin no se recorre |
| 2026-11-14 | S — F36 dialogs/popups | verificado | `cargo test --locked` 108/108; `e2e_s2_dialogs.py` 26/26 (alert, confirm accept/dismiss, prompt con texto/default/dismiss, `NO_DIALOG`, `DIALOG_OPEN`, políticas accept/dismiss, timeout manual, beforeunload, `window.open` y `target=_blank` bajo child/sameSpace/block, popup vacío `BLANK_POPUP`, límite `SPACE_LIMIT`, lease); regresión `e2e_s2.py` 171/171. Comandos `dialog` y `policy`; `window.opener` no se preserva |
| 2026-11-14 | T — F35 descargas/uploads | verificado | `cargo test --locked` 113/113 (TDD de saneado de nombres, colisiones, política/cuotas, contención de uploads con traversal/absolutos/symlinks/`\`, chooser y validación); `e2e_s2_files.py` 25/25 (Content-Disposition bajo `deny` y `allow`, ruta contenida en `<downloads>/<space>`, sha256 contra bytes servidos, colisión `(1)`, `FILE_TOO_LARGE` con y sin Content-Length, `QUOTA_EXCEEDED`, `<input type=file>` simple y múltiple leído con FileReader, `PATH_NOT_ALLOWED`, `UPLOAD_NOT_FOUND`, `NOT_ARMED`, `MULTIPLE_NOT_ALLOWED`, lease); regresión `e2e_s2.py` 171/171 |
| 2026-11-14 | U — F24 cross-origin/OOPIF | verificado | `cargo test --locked` 117/117 (TDD de refs `f<n>:r<m>`, regla de origen, emparejado frame↔`<iframe>` y cualificación/offset de nodos); `e2e_s2_frames.py` 25/25 con dos sitios (127.0.0.1 y localhost): renderer propio para el hijo (site isolation), `frames` con id/parentId/url redactada/origin/isMain/crossOrigin, `snapshot.crossOriginFrames` opt-in con `frameId`/`crossOrigin`/rect en coordenadas top-level, fill y click por ref dentro del hijo con efecto verificado, `STALE_REFERENCE` tras mutación en el hijo, `window.origin` intacto en ambos lados y el top sigue sin leer el documento hijo; regresión `e2e_s2.py` 171/171. Sin flags de aislamiento desactivado |
| 2026-11-14 | V — F38 replay de evidencia | verificado | `cargo test --locked` 122/122 (TDD de redacción de args —texto de `type`/`fill`, `promptText`, variables de plan, lease, query sensibles—, límites de entradas/frames/bytes con drops contados, harvest incremental de eventos con `missedEvents`, derivación del plan con `effects`/`portable`/placeholders `valueFromSecret` validado como `plan` F19, viewer escapado y validación del comando); `e2e_s2_evidence.py` 21/21 (timeline con `captureFrames`: navigate/wait/click/fill de contraseña/click/dialog en orden, eventos navigation/dialog/console, seq/tMs monótonos, contraseña ausente de todo el bundle, PNG por acción mutadora, `index.html` sin scripts ni red, `replayKind` visual vs `reexecution`, plan derivado re-ejecutado con éxito en un espacio nuevo, `maxEntries`/`maxFrames` reportados como drops, `EVIDENCE_ACTIVE`/`EVIDENCE_NOT_ACTIVE`/`NO_EVIDENCE`, lease); regresión `e2e_s2.py` 171/171. Comando `evidence` y MCP `inspect` `evidence` |
| 2026-11-14 | W — F31 grabación | verificado | `cargo test --locked` 129/129 (TDD de validación y límites de `record`, resolución par con tope 1920x1080, pacer fps con slots, cola acotada con drops, contabilidad de tiempos de encode, timeline del muxer con timestamps reales estrictamente crecientes y reserva de cuota); `e2e_s2_recording.py` 30/30 con CEF real (display existente, sin `--xephyr`): WebM VP8 1280x800 validado con `ffprobe` (`nb_read_frames` = `encoded`, duración declarada = timeline real ~4 s, pts desde 0 estrictamente crecientes) y `ffmpeg` sin errores de decodificación, sha256/bytes/0600/sidecar, contadores `captured` = `encoded` + `droppedQueue` + `droppedLimit`, autostop por `maxBytes` (fichero bajo el límite) y por `maxDurationMs`, VP9 opt-in, página estática VFR, `RECORDING_ACTIVE`/`NO_RECORDING`/`RECORDING_LIMIT`, lease, finalización al cerrar el espacio y en shutdown; UC10: `status` p50 0.9 ms y máx. 2.9 ms grabando (0.9 ms sin grabar), encode medio 11.7 ms y máx. 20.5 ms por frame, CPU del proceso principal 0.42 núcleos frente a 0.09 sin grabar; regresión `e2e_s2.py` 171/171. Comando `record`, feature `recording` |
| 2026-11-14 | Fusión F31 + F38/gates | verificado | `cargo test --locked` 142/142 (TDD de `stopReason:"rendererCrashed"`); build `cef-engine` y `cef-engine,recording`; con el binario `recording`: `e2e_s2_recording.py` 30/30, `e2e_s2_evidence.py` 21/21, `e2e_s2.py` 171/171 y `gate_s2_all.py` (1 corrida) 189 PASS / 0 FAIL / 1 GAP. Comprobación ad hoc con CEF real: SIGKILL del renderer durante una grabación la finaliza con frames (`rendererCrashed`), `record start` da `RENDERER_CRASHED` hasta que `navigate` recupera y los `record` quedan en el timeline de evidencia |
| 2026-11-14 | X — paridad transporte Windows/macOS (F16/F17) | compile-only, sin ejecución real en Windows/macOS | Abstracción `Listener`/`Connection` en `nautaz-runtime::transport` (un cliente compartido por CLI/MCP/Gherkin). macOS: socket Unix, default `$TMPDIR/nautaz-<user>/nautaz.sock` sin `XDG_RUNTIME_DIR`, límite `sun_path` 104 (103 usables; Linux 108) con `SOCKET_PATH_TOO_LONG` claro, `accept` vuelve a modo bloqueante (BSD hereda `O_NONBLOCK`), directorio padre propio o sticky o `SOCKET_INSECURE_DIR`. Windows: Named Pipe `\\.\pipe\nautaz-<user>`, SDDL `O:<sid>D:P(A;;GA;;;<sid>)`, `PIPE_REJECT_REMOTE_CLIENTS`, `FILE_FLAG_FIRST_PIPE_INSTANCE` + sondeo → `SOCKET_BUSY`, sin `SOCKET_STALE` (el pipe muere con su último handle), I/O overlapped con timeouts, cliente con `SECURITY_IDENTIFICATION` y verificación del dueño del pipe; `windows-sys` 0.61 (MIT/Apache-2.0). `cargo test --locked` 136/136 en Linux (TDD de rutas, nombre de pipe, SDDL, flags y mapeo de errores); `e2e_s2_cli.py` 30/30, `e2e_s2_mcp.py` 33/33, `e2e_s2_cancel.py` 13/13, `e2e_s2_gherkin.py` 14/14 en Linux; `cargo check` de `nautaz-runtime`/`nautaz-interfaces` para `x86_64-pc-windows-{gnu,msvc}` y `{x86_64,aarch64}-apple-darwin`; tests de runtime para `windows-gnu` 32/32 bajo Wine 11 (no es Windows real). `serve` sigue bloqueado por el gate CEF de Windows/macOS (spec 004) |
| 2026-11-14 | Y — touch OSR (F23) | verificado | Comando `touch` con gestos `tap` (punto o `ref`+`revision`), `longPress` (`ms`, 800 por defecto), `swipe` (`from`/`to`, `durationMs`, `steps`) y `pinch` (dos ids, horizontal); también en `act` (`kind:"touch"`), `plan` (`op:"touch"`, refs con `${var}`), MCP `act`/`run` y evidencia F38. Entrega por `BrowserHost::SendTouchEvent` (`pointer_type` touch), sin fallback a ratón y sin flags de línea de comandos. Sonda previa con CEF real: tap → `pointerdown`/`touchstart`/`pointerup`/`touchend`, `mousedown`/`mouseup` y `click` sintetizado con `pointerType:"touch"`; pulsación de 1 s → `contextmenu` sin click; swipe → `touchmove`, `pointercancel` al empezar el scroll y scroll con inercia; todo igual con la emulación F29 `touch` apagada o encendida (la emulación solo cambia `ontouchstart`/`maxTouchPoints`). `cargo test --locked` 163/163 (TDD de validación/límites de gestos —coordenadas ≥0 y dentro del viewport (`OUT_OF_VIEWPORT`), `ms`/`durationMs` 1..=10000, `steps` 1..=100, distancias de pinch 2..=4000—, interpolación de swipe/pinch y reparto exacto de esperas, ids 0..2 con `TouchTracker` y cableado command/act/plan); `e2e_s2_touch.py` 28/28 (tap con eventos touch/pointer y click, longPress 900 ms con `contextmenu`, swipe con `touchmove` y scroll de elemento y página, pinch con dos toques simultáneos, tap por ref, `STALE_REFERENCE`, `TARGET_OBSCURED` sin input, límites, `act`/`plan`, emulación off vs on); `e2e_s2.py` 171/171, `e2e_s2_emulation.py` 17/17, `e2e_s2_plan.py` 12/12, `e2e_s2_mcp.py` 33/33, `e2e_s2_evidence.py` 21/21 |

Cobertura parcial conocida: F24 cubre iframes same-origin, shadow roots abiertos y frames cross-origin/OOPIF; el probe corre dentro de cada frame cross-origin (CEF `execute_java_script` por frame), nunca cruza el origen. La inclusión cross-origin en `snapshot` es opt-in (`crossOriginFrames:true`, sin `scope`) y no está en pasos `plan`; el emparejado frame↔`<iframe>` es heurístico (nombre, luego URL, luego orden); la geometría se suma por niveles (máx. 4 niveles cross-origin; E2E verifica uno) e ignora recortes/transformaciones del `<iframe>`; `screenshot` element y `consent` rechazan refs de frame con `UNSUPPORTED_FRAME`; los shadow roots cerrados siguen fuera de alcance (requieren APIs DOM de CDP). F54 `act` cubre `click` por ref/revisión y por coordenadas; `type`/`fill`/`press`/`clear` siguen usando el foco. F21 es snapshot DOM/JS, no AX nativo (bug real corregido el 2026-11-14 en DuckDuckGo: el `maxDepth` por defecto era 8 y el recorrido podaba en silencio, así que el buscador, a profundidad 13, y los títulos/enlaces de resultados, a 12–14, no salían por rol; además el probe recogía solo los primeros 500 nodos/120 KB y `cursor` no llegaba más allá. Ahora el defecto es 32, un corte por profundidad devuelve `depthTruncated:true` y `truncated:true`, el probe devuelve la ventana `[cursor, cursor+limit)` y `total` es el número real de coincidencias; con `crossOriginFrames` se pagina en el host sobre los primeros 500 nodos por frame. Fixture offline: `examples/e2e_s2_snapshot_realsite.py`); F23 touch es atómico por comando (presión→liberación en una llamada, sin toques que persistan entre comandos), con máximo 2 puntos, radio fijo 4 px y presión 1.0; `pinch` es horizontal, por punto (sin ref) y sin rotación; Chromium fusiona `touchmove` (se envían todos los pasos, la página puede ver menos) y el swipe hereda la inercia del scroll; si un `cancel` interrumpe un gesto se envía `cancelled` a los ids activos, pero ese camino no tiene E2E (stdin `--service` es best-effort); las refs de frame cross-origin usan la misma resolución que `click` sin E2E táctil propio; F25 no implementa `response` ni `networkQuiet`; F26/F28 usan callbacks CEF (no timing DevTools; redirects/XHR incompletos en esta build); F30 fullPage no garantiza fixed/sticky/lazy-load; F53 limpia perfiles temporales solo en cierre limpio; F16/F17/F19/F20 son Linux/Unix first. F36 cancela siempre la ventana nativa: el popup hijo es un espacio nuevo sin `window.opener` ni scripting entre ventanas; `window.open('')`/`about:blank` se reporta como `BLANK_POPUP`; el diálogo `beforeunload` solo aparece si la página tuvo activación de usuario (regla de Chromium). F35 nunca abre diálogos del sistema: descargas `deny` por defecto; con `allow` se guardan solo bajo `<downloads>/<space>` (`NAUTAZ_DOWNLOADS`/`--downloads-dir`) y Chromium ya sustituye `/` en el nombre sugerido antes de que Nautaz lo sanee; los uploads se arman con `upload` y los consume el siguiente file chooser (no se elige qué `<input>` los recibe); los modos carpeta/guardar se cancelan con `UNSUPPORTED_MODE`; la cuota cuenta bytes en disco de este proceso, no archivos previos del directorio. F38 registra solo comandos de protocolo sobre el espacio con sesión activa (no input humano ni pasos internos de `plan`, que se registra como un único comando con sus pasos redactados); el texto de `type`/`fill` se redacta siempre (no solo en campos sensibles) y en el plan derivado pasa a `${secret_N}`; los eventos se recogen de los buffers acotados por espacio en cada comando y en `stop`/`status`/`export`, así que lo expulsado entre comandos cuenta como `missedEvents`; el límite de entradas conserva las primeras (se descartan las nuevas); un frame se toma tras cada comando mutador correcto con espera acotada de 600 ms a un frame fresco (puede mostrar el estado previo si la página no repinta); el plan omite comandos sin paso F19 (`dialog`, `policy`, `back`/`forward`/`reload`, `consent`, `upload`, `emulation`…) y los lista en `skipped`; las refs de la sesión fuente se marcan `portable:false` y se descartan sus revisiones; la sesión se borra al cerrar el espacio (exportar antes). La re-ejecución nunca es automática. F31 graba bajo demanda en WebM (VP8 por defecto, VP9 opt-in) solo con la feature `recording`; sin ella `record` responde `RECORDING_UNAVAILABLE`. La tasa efectiva está limitada por los paints de CEF (`windowless_frame_rate` 15, así que `fps` > 15 no añade frames) y el vídeo es VFR: una página estática apenas genera frames. La resolución queda fija al frame del `start` (tope 1920x1080, sin escalado); un resize posterior se recorta o rellena en negro. El control de tasa de libvpx supone CFR porque el crate usa un contador como pts. Sin audio, sin tool MCP ni paso de `plan`. Si el renderer muere, la grabación se finaliza con lo recibido (`stopReason:"rendererCrashed"`) y `record start` sobre un renderer muerto responde `RENDERER_CRASHED`; `record` pasa por `Engine::execute`, así que con evidencia F38 activa queda en el timeline (sin paso F19 en el plan derivado, listado en `skipped`). libvpx llega como prebuilt descargado en el build; `source-build` en CI queda pendiente.

Gates (2026-11-14, `docs/gates-s2.md`): la suite `examples/gate_s2_*.py` pasa con CEF real (189 PASS / 0 FAIL / 1 GAP por corrida, 3 corridas) tras corregir B1–B7: redacción por valor de secretos, URLs redactadas en `status`/`space.list`/eventos, `plan.variables` sin secretos, hit-test de refs (`TARGET_OBSCURED`), `wait` a través de shadow DOM abierto, asentamiento acotado de `act` (`actionApplied`) y crash del renderer (`phase:"crashed"`, `RENDERER_CRASHED`). UC11: `cancel` **no** libera el lease, por decisión (canal sin autenticar; el dueño hace `space.release`). Quedan como cobertura parcial: G1 (toda mutación invalida todas las refs), los secretos de menos de 4 bytes o escritos en campos no sensibles, que no se rastrean por valor, y el hit-test, que no cubre un `<iframe>` cross-origin tapado.

## Cierre (2026-11-14)

Verificación completa ejecutada una vez al cerrar la spec sobre `main` (`b8fb2a5`), en Linux 6.8 x86_64, con `cef = "=154.5.0"` (`cef_binary_154.0.34+g14c5a08+chromium-154.0.8037.98_linux64_minimal`), display existente y sin `--xephyr`:

| Comando / script | Resultado |
| --- | --- |
| `cargo test --locked` | 174/174 |
| `cargo test --workspace --locked` | 174/174 (17 suites) |
| `cargo build --locked --features cef-engine,recording` (tras los tests) | OK |
| `cargo check --locked --features cef-check,desktop` | OK |
| `smoke.py` | PASS |
| `e2e_s1.py` | 25/26: falla solo UC02 ratón físico (barridos continuos del puntero real del usuario en el display compartido; límite documentado en `docs/operacion-y-evidencia.md`) |
| `e2e_s2.py` | 171/171 |
| `e2e_s2_cancel` / `capture` / `cli` / `consent` / `crux` | 13/13, 13/13, 30/30, 12/12, 15/15 |
| `e2e_s2_dialogs` / `emulation` / `evidence` / `files` / `frames` | 26/26, 17/17, 21/21, 25/25, 25/25 |
| `e2e_s2_gaps005` / `gherkin` / `mcp` / `metrics` / `observability` | 29/29, 14/14, 33/33, 21/21, 16/16 |
| `e2e_s2_plan` / `profiles` / `recording` / `snapshot_realsite` / `touch` | 12/12, 21/21, 30/30, 11/11, 28/28 |
| `gate_s2_all.py --runs 3` | 189 PASS / 0 FAIL / 1 GAP (G1) en cada corrida |

Correcciones de los propios scripts durante el cierre (sin cambios en el motor):

- `e2e_s1.py` asumía que `window.open` se bloquea por defecto; desde F36 la política por defecto es `child`, así que se abría un espacio hijo (pedía `/popup-target` y consumía uno de los 8 espacios, rompiendo después el check F03). El script fija ahora `policy popups:block` en el espacio B, que es el contrato F13 de S1.
- `e2e_s2_recording.py` fallaba de forma intermitente (1 de cada 3 corridas) en "full decode without errors": el WebM es correcto (bloques estrictamente crecientes en ms), pero `ffmpeg -f null` reescala el VFR a una base 1/fps y dos frames caían en el mismo tick (`non monotonically increasing dts`). La decodificación usa ahora `-enc_time_base -1`; sigue detectando ficheros truncados. 4/4 corridas posteriores en 30/30.

Lo que quedaba pendiente se ha movido:

- Ejecución real del transporte y de CEF en Windows/macOS (hoy compile-only + Wine) → spec [004](../backlog/004-plataformas-rendimiento-release.md).
- G1 (toda mutación invalida todas las refs) y el hallazgo E2 del benchmark → spec [007](../backlog/007-refs-estables-ante-mutaciones.md).
- `source-build` de libvpx en CI → release de la spec [004](../backlog/004-plataformas-rendimiento-release.md).
- Los benchmarks de tokens/control con corpus público están publicados en [`docs/benchmarks-s2.md`](../../docs/benchmarks-s2.md).

Límites conocidos: los del párrafo "Cobertura parcial conocida" de "Progreso de ejecución" y los gaps de cobertura parcial de los gates (secretos de menos de 4 bytes o en campos no sensibles sin rastreo por valor; hit-test que no cubre un `<iframe>` cross-origin tapado). Se mantienen como límites documentados, no como bloqueos.

## Casos de uso y aceptación

- **UC06 agente explora:** snapshot → acción por ref → observación delta; si cambió documento, `STALE_REFERENCE`, sin click sobre otro elemento.
- **UC07 E2E:** usuario suministra feature; runner crea contexto limpio por escenario, usa fixtures locales, verifica resultado y guarda evidencia solo según política. Fallo de aserción distinto de fallo de infraestructura.
- **UC08 diagnóstico:** preguntar cuántos JS/CSS cargaron; devolver scope, conteos y cursor de paginación; listar imports dinámicos registrados después.
- **UC09 rendimiento:** comparar desktop/móvil con mismo build y fixture; métricas provisionales marcadas; INP ausente hasta interacción.
- **UC10 grabación:** iniciar, ejecutar plan, finalizar, reproducir archivo; frames perdidos y timeline coherentes; motor sigue respondiendo bajo presión.
- **UC11 cancelación:** parar acción que espera elemento; cancelar sin esperar el timeout; liberar lease y reportar efectos ejecutados.

```gherkin
Feature: Prueba de login reproducible
  Scenario: Credenciales de fixture válidas
    Given un espacio limpio de 1280 por 800
    And la aplicación de fixture en "/login"
    When completo el campo "Correo" con el secreto "test.email"
    And pulso el botón "Continuar"
    Then aparece "Bienvenido"
    And no hay errores JavaScript no permitidos
```

No hacer que un LLM decida silenciosamente qué significa cada step en CI. Steps definidos/validables; step desconocido o ambiguo falla. Lenguaje natural usa al agente externo para preparar el plan y confirmar intención cuando sea necesario.

## Gates

Pruebas de UC12–UC15 (teclado, `NO_TARGET`/`NO_FOCUS`, instancias paralelas, lectura por texto), de refs obsoletas, DOM cambiante, overlays, shadow DOM, iframe cross-origin, SPA, websocket activo, secretos, cancelación, recuperación de renderer y paridad CLI/MCP. Validar aislamiento con cookie/localStorage/indexedDB/cache/service worker. Benchmarks de token y control con corpus público reproducible, sin usar credenciales reales. Los resultados se publican con fallos, versiones y metodología, nunca solo un porcentaje de éxitos seleccionado.
