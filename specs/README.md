# Specs — Nautaz Browser

Índice del ciclo de vida de las specs. Este archivo **no es una spec**; las reglas completas viven en [`.agents/skills/nautaz-specs/SKILL.md`](../.agents/skills/nautaz-specs/SKILL.md).

## Reglas rápidas

- Numeración de tres dígitos: `001`, `002`, `003`…; el ID no cambia al mover la spec de carpeta.
- `specs/` — spec en progreso de ejecución o en ejecución estable.
- `specs/backlog/` — no iniciada, pendiente de revisión/decisión, bloqueada antes de empezar o solo una idea.
- `specs/done/` — completada y verificada. No se reabre en el sitio: un cambio de alcance crea una spec nueva.
- **TDD solo para lógica crítica** (contrato/validación del protocolo, seguridad, políticas, refs); el resto se valida con E2E real por feature; suite completa solo al cerrar una spec. Sin tests y evidencia no se mueve a `done/`.

## En progreso / ejecución estable

| ID | Spec | Estado |
| --- | --- | --- |
| 004 | [S3 Linux — headless, servicio, rendimiento y release](004-plataformas-rendimiento-release.md) | in-progress: parte A Linux verificada (F43 headless nativo, F42 servicio, F44 recuperación, F47 retención, F48 perf parcial; `e2e_s3_linux.py` 46/0/1, `e2e_s2.py --headless` 171/171); pendiente en Linux: resto de F39 (máquina Ubuntu limpia, X11/Wayland), canal de F46 y resto de F48; Windows/macOS movidos a la 028 y F45 a la 020 (2026-12-06) |


## Done

Solo specs y ADRs cerrados. La documentación operativa y los registros de evidencia van a `docs/`, no aquí.

| ID | Spec | Tipo | Evidencia |
| --- | --- | --- | --- |
| 001 | [Arquitectura y ADR](done/001-arquitectura.md) | Arquitectura/ADR | Decisiones base aplicadas en S1 |
| 002 | [S1 — base ejecutable](done/002-base-ejecutable.md) | Spec | Gate S1 cerrado; `examples/e2e_s1.py` 26/26 |
| 003 | [S2 — control, E2E y observabilidad](done/003-control-e2e-observabilidad.md) | Spec | F16–F38 y F49–F55; suite completa en `b8fb2a5` (CEF 154.5.0): 174 tests, `e2e_s2*.py` 21 scripts en verde, `e2e_s1.py` 25/26 (puntero físico, documentado), gates 189/0/1 ×3; pendientes a 004 y 007 |
| 005 | [Brechas de control](done/005-brechas-de-control.md) | Auditoría | B01–B17 resueltas o fuera de alcance justificado; `networkQuiet`, scroll-into-view, E1/E3/E4; `e2e_s2_gaps005.py` 29/29, 174 tests, gates 189/0/1 |
| 006 | [Arquitectura modular y workspace](done/006-arquitectura-workspace.md) | Arquitectura/refactor | Etapas 0–7; 8 crates; 103 tests; `StatusView` + `runtime::spaces`; `tests/architecture.rs`; `smoke.py` PASS y `e2e_s1.py` 26/26 |
| 007 | [Refs estables ante mutaciones](done/007-refs-estables-ante-mutaciones.md) | Spec | Refs ligadas al elemento, `revision` estricta opt-in; 193 tests, `e2e_s2_refs007.py` 78/78, gates 190/0/0, E2 NOT-REPRODUCED, MiniWoB sin `STALE_REFERENCE` |
| 008 | [Exportar la página a PDF](done/008-exportar-pdf.md) | Spec | `pdf` por el pipeline de impresión (`@media print`/`@page`, `media:"screen"` opcional); `e2e_s3_pdf.py` 52/0/0 headless, `W2 cli pdf` en la ventana (`e2e_s3_desktop_socket.py` 47/0), smoke del paquete 0.1.3 10/0, demo con el `.deb` 0.1.3 aprobada por el usuario (2026-11-15); 311 tests |
| 009 | [Ventana de escritorio controlable por socket](done/009-ventana-controlable-por-socket.md) | Spec | La ventana sirve el socket del daemon (`nautaz cli`/`mcp` la manejan), stdin intacto, `--no-socket`, busy/stale, cierre ordenado; `e2e_s3_desktop_socket.py` 47/0, 291 tests |
| 010 | [Fluidez de la ventana de escritorio](done/010-fluidez-ventana-escritorio.md) | Spec | Sin congelación al redimensionar (2,1–4,2 s → ≤ 35 ms: ventana en la GPU integrada), subida BGRA nativa wgpu, bombeo CEF a 60 Hz con `on_schedule_message_pump_work`, `NAUTAZ_PERF`; pintado acelerado dmabuf evaluado y descartado con evidencia; [benchmarks](../docs/benchmarks-desktop-render.md) |
| 011 | [Memoria por espacio y total de la aplicación](done/011-memoria-por-espacio.md) | Spec | `memory` + `status.memory`/`space.list` + MCP `inspect memory`; PSS de `/proc` por proceso, renderers atribuidos por id de frame + marcador de hilo, procesos compartidos sin doble conteo; etiquetas en tiles y total en la barra; `e2e_s3_memory.py` 41/0 headless y 42/0 ventana, 311 tests |
| 012 | [Rediseño de la interfaz de escritorio](done/012-rediseno-nautaz.md) | Spec | Fases A y B: shell compacto, panel lateral, chrome por espacio (favicon, candado por estado SSL real, RAM/viewport/escala), mosaico sin huecos, inspector Consola/Red/Actividad/Detalles, preferencias y accesibilidad; 18/18 AC (AC-07 y AC-14 validados manualmente por el usuario); `e2e_s3_redesign.py --real` 48/0; [capturas](../docs/screenshots/) |
| 013 | [Monitor de apertura de la ventana](done/013-monitor-de-apertura.md) | Spec | `--monitor`/`NAUTAZ_MONITOR`/preferencia guardada (selector «Abrir en monitor») > cursor; RandR por `x11rb` antes de crear la ventana, centrada y acotada al 85 %, `_NET_WM_USER_TIME=0` para no robar el foco; `capabilities.window.monitors`/`monitor`; `e2e_s3_monitor.py` 70/0 en 4 monitores (dos GPU, uno vertical), 311 tests + 51 `nautaz-desktop` |
| 014 | [Inspector SEO y Rendimiento, actividad para agentes y preferencias](done/014-inspector-seo-rendimiento-actividad.md) | Spec | Pestañas SEO (`meta` bajo demanda, todas las incidencias heurísticas) y Rendimiento (`metrics`, umbrales web.dev con TDD, «No disponible» con motivo, CrUX con botón); comando `activity` en el host para ventana/`serve`/headless + MCP `inspect`; panel de preferencias nuevo; `e2e_s3_activity.py` 29/0 headless y 31/0 ventana, `e2e_s3_redesign.py --real` 83/0, 339 tests + 101 `nautaz-desktop`, bench sin cambios; [capturas](../docs/screenshots/) |
| 015 | [Herramientas de diseño Canopy y «Acerca de»](done/015-herramientas-de-diseno-canopy.md) | Spec | Port nativo de Canopy Ruler: comando `canopy` (inspect, measure, ruler, pageRulers, color real del frame OSR, fuente renderizada por DevTools, X-Ray, find, grid/cssGrid, breakpoints, viewport, page, draw/highlight/laser) con runtime en shadow root cerrado y estado en el host; visible en capturas/grabación, excluido de snapshot/text/html/meta/wait/refs/clics; funciona con CSP estricta + Trusted Types; chip y menú por panel y modal «Acerca de»; 365 tests + 111 `nautaz-desktop`, `e2e_s3_canopy.py` 60/0 headless, 17/0 sitios reales, 14/0 ventana; [capturas](../docs/screenshots/) |
| 016 | [Órdenes sin bloquear la ventana de escritorio](done/016-comandos-sin-bloquear-la-ventana.md) | Spec | Órdenes como tareas cooperativas (corrutinas en el hilo de UI, ≤8 ms por frame) con carril lateral para la entrada local a otra página; cursor de agente dibujado sigue toda la entrada; espacios visibles a 30 fps (`NAUTAZ_WINDOW_FPS`); paseo real: hueco máx. de frame 41 ms (antes hasta 3,4 s), quietud del vídeo 91,7 → 12,2 s; bench: 57–58 congelaciones → 0; 390 tests + 116 `nautaz-desktop`, regresión headless y de ventana en verde; [benchmarks](../docs/benchmarks-desktop-render.md) |
| 017 | [Importar cookies de un navegador instalado](done/017-importar-cookies-de-navegador.md) | Spec | Verificada manualmente por el usuario (2026-12-06); comando `cookies` (sources/default/setDefault/import/list/clear), crate `nautaz-import` (perfiles Chromium, `os_crypt` v10/v11, Secret Service), `status.cookieSessions`, fuente por defecto (flag/env/config/auto); política de sitios sensibles (`allowSensitive`) y cookies ligadas al dispositivo (`cf_clearance`/`__cf_bm`); `e2e_s3_cookies.py` 65/0/0 headless, 443 tests; falta la prueba con un perfil real (R16) |
| 018 | [Gestión de sesiones importadas en la ventana](done/018-gestion-de-sesiones-en-la-ventana.md) | Spec | Verificada manualmente por el usuario (2026-12-06); sección «Sesión» del menú «…» (selector desde `cookies sources`, dominios, categorías sensibles desmarcadas, confirmación para «Todos los dominios» o una categoría marcada, Conectar/Desconectar con resumen de lo omitido), chip por panel, perfil por defecto en Preferencias, hook `ui.session`; 132 tests `nautaz-desktop`, `e2e_s3_session_ui.py` 30/0 con la ventana real; falta la revisión manual con ratón y teclado |
| 019 | [Grabación con cursor y acciones, MP4 y carpetas configurables](done/019-grabacion-con-cursor-mp4-y-carpetas.md) | Spec | Verificada manualmente por el usuario (2026-12-06); cursor del agente y marcas de acciones en los vídeos por defecto (deslizamiento suavizado, ondas de clic, arrastre, rueda, táctil, rótulo de teclas/escritura con `•••` para lo sensible), `format:"mp4"` (VP9 nativo con muxer propio; H.264 con el `ffmpeg` del sistema), comando `artifacts` (carpetas por tipo flag/env/guardada/`NAUTAZ_ARTIFACTS`, en caliente; formato por defecto), Preferencias «Grabaciones y capturas»; `e2e_s3_recording019.py` 41/41 headless, `e2e_s2_recording.py` 30/30; falta la revisión manual |
| 021 | [MCP 2026-07-28 y respuestas más eficientes](done/021-mcp-2026.md) | Spec | Hosts reales: Claude Code 2.1.337 (2026-07-28) y SDK oficial TS 1.32.2 (2025-11-25); `nautaz mcp` de doble era (2025-11-25 con `initialize` intacto; 2026-07-28 sin handshake: `server/discover`, `_meta` por petición, `resultType`, caché, `-32022`), anotaciones, `structuredContent` en 2026-07-28, catálogo −42 %, snapshot compacto −57 % (`detail:"full"` para el JSON completo), captura como imagen MCP con `inline:true`; `e2e_s2_mcp.py --headless` 51/51, 506 tests |
| 023 | [`expect`: aserciones deterministas con reintento y diferencia visual](done/023-expect-aserciones-deterministas.md) | Spec | `expect` (texto, URL, título, conteo, estado, valor, atributo, `not`, reintento) y diferencia visual con referencias y máscaras; `e2e_s3_expect.py` 77/0/0, 559 tests; seguimiento en la [029](done/029-expect-seguimiento.md) |
| 024 | [Snapshot de accesibilidad (AX), `find` y snapshots incrementales](done/024-snapshot-ax-find-y-delta.md) | Spec | `snapshot mode:"ax"` con las mismas refs que DOM, `interactiveOnly`, `scopeRef`, `delta` (con `moved`) y `find`; `e2e_s3_snapshot_ax.py` 84/0/0, 589 tests; `find` 0,5–1,7 % y `delta` 2–6 % de un snapshot; seguimiento en la 030 |
| 025 | [Gherkin determinista con Cucumber Expressions](done/025-gherkin-determinista-cucumber-expressions.md) | Spec | Registro de 65 pasos ES/EN con Cucumber Expressions y parámetros tipados, localizador unificado (023/024), DataTables, DocStrings, `--list-steps`, `--dry-run`, `suggest`, NDJSON (Messages 35.0.0); `e2e_s3_gherkin025.py` 23/23, 619 tests, `audit.sh` limpio; seguimiento en la 031 |
| 026 | [Red y entorno: interceptación, emulación ampliada, MCP, HAR y traza](done/026-red-y-entorno.md) | Spec | `route` opt-in (abort/fulfill/continue), red/CPU/geolocalización/permisos por espacio, `har`, `trace`, MCP (D6), «Red simulada»; `e2e_s3_network.py` 56/0/1 (GAP = *service worker*), `e2e_s3_network_window.py` 6/6, `e2e_s2_mcp.py --headless` 58/58, `e2e_s2.py --headless` 171/171; seguimiento en la [032](done/032-red-y-entorno-seguimiento.md) |
| 027 | [Almacenamiento, estado de sesión y `evaluate` restringido](done/027-storage-estado-y-evaluate.md) | Spec | `storage` (localStorage/sessionStorage/IndexedDB de orígenes cargados), archivo de estado `nautaz.state/v1` con la política de cookies de la 017, `evaluate` en mundo aislado con doble llave; `e2e_s3_storage027.py` 91/0/0, 643 tests; seguimiento en la 033 |
| 028 | [Windows y macOS: builds y paquetes en el CI de release](done/028-windows-y-macos.md) | Spec | Windows x86_64 MSVC (DLL + bootstrap de CEF, instalador NSIS por usuario, zip) y macOS Apple Silicon (`.app` + `.dmg`) sin firmar, compilados y publicados en el release v0.2.0; ejecución real y firma en la 034 |
| 029 | [Seguimiento de `expect`: iframes cross-origin, máscaras animadas y referencias](done/029-expect-seguimiento.md) | Spec | `crossOriginFrames` en `expect` (OOPIF con `frameId`), máscara sobre un reloj de 100 ms, `expect` en `e2e_s2_mcp.py` (dos eras), antialias tipo *pixelmatch* por defecto (P6), carpeta `baselines` configurable (P7) y poda de `diffs/` sin tocar referencias; `e2e_s3_expect.py` 117/0/0, `e2e_s2_mcp.py --headless` 65/65, 656 tests |
| 030 | [Seguimiento del snapshot AX: latencia, OOPIF, `interactiveOnly` y modo por defecto](done/030-snapshot-ax-seguimiento.md) | Spec | `ax` −25–35 % de latencia, filas de acción MCP con `interactiveOnly` (20–45 % del DOM compacto), `AX_UNAVAILABLE` con un fallo real, árbol AX de los iframes cross-origin por sesión DevTools, un solo `find`, líneas base por parámetros; `e2e_s3_snapshot_ax.py` 106/0/0, 652 tests; `dom` sigue por defecto (decisión en la 036) |
| 031 | [Seguimiento de Gherkin: alias, espacio por `Rule`, tiempos y `suggest`](done/031-gherkin-seguimiento.md) | Spec | Alias declarativos `--steps` (`nautaz.steps/v1`), `@shared-space` por `Rule`, `--step-timeout` 1000–60000, `${secret_NAME}` en `plan.run` sin fugas, `suggest` con parámetros rellenos, `contenteditable` como `textbox`; `e2e_s3_gherkin031.py` 25/25, 680 tests, `audit.sh` limpio |
| 032 | [Seguimiento de red y entorno: plan, MCP, `fulfill` desde archivo, carpetas y *service workers*](done/032-red-y-entorno-seguimiento.md) | Spec | Pasos de plan `route`/`emulation`, MCP `claim`/`release` y `consent` solo `reject`, `fulfill.bodyFile` bajo `<uploads>`, carpetas y cuotas `har`/`traces`, `fetch` de *service workers* enrutado por DevTools `Fetch`, icono de «Red simulada» AA; `e2e_s3_network.py` 76/0/0, `e2e_s2_mcp.py --headless` 73/73, ventana 7/7 en claro y oscuro, 689 tests |
| 033 | [Seguimiento de almacenamiento, estado y `evaluate`: ventana, cifrado, MCP y mundo principal](done/033-storage-estado-seguimiento.md) | Spec | Chip del archivo de estado en la ventana (y la URL de siembra ya no queda en el espacio), `nautaz.state/v2` AES-256-GCM con clave del Secret Service, `state` por `name` en la carpeta `state` (también MCP `act`), `world:"main"` con tercera llave, `route` `continue:{}` para la receta sin terceros; `e2e_s3_storage027.py` 143/0/0, `e2e_s3_state_ui.py` 19/0, 700 tests; seguimiento en la [039](done/039-estado-seguimiento.md) |
| 039 | [Archivos de estado: historial tras `load`, claves, ventana y otras plataformas](done/039-estado-seguimiento.md) | Spec | Sin vuelta atrás a la página de siembra tras `state load` (`Page.resetNavigationHistory`, `canGoBack:false`, `back` sin peticiones), `state keyStatus`/`keyDelete` (ids, `confirm:true`, nunca por MCP; sin rotación, con motivo), carpetas `state`/`har`/`traces` en Preferencias «Grabaciones y capturas»; `e2e_s3_storage027.py` 162/0/0, `e2e_s3_artifacts_ui.py` 45/0, 704 tests + 149 `nautaz-desktop`; el cifrado en Windows/macOS pasa a la 034 (D-STATEKEY) |

> La documentación operativa vive en [Operación y evidencia](../docs/operacion-y-evidencia.md) y no consume ID de spec.

## Backlog

| ID | Spec | Motivo |
| --- | --- | --- |
| 020 | [Perfiles de sesión persistentes](backlog/020-perfiles-de-sesion-persistentes.md) | Pendiente de decisión; login propio en Nautaz con contexto en disco por perfil de sesión, alternativa a importar cookies de Google |
| 022 | [Navegador agéntico con API JavaScript programable](backlog/022-api-javascript.md) | Propuesta (2026-10-21) pendiente de revisión contra el código actual; solapa con `plan`/`run`, refs y MCP |
| 034 | [Windows y macOS: ejecución real, firma, notarización y actualización](backlog/034-windows-y-macos-ejecucion-y-firma.md) | Creada al redefinir la 028 (2026-12-06): F40/F41 con los gates de `bootstrap.rs` quitados solo con evidencia, firma y notarización, F46 sin symlinks, `platforms`, render y (desde la 039) cifrado de archivos de estado con el almacén de claves del sistema; bloqueada por máquinas y certificados |
| 036 | [Snapshot AX: modo por defecto, coste fijo y OOPIF anidados](backlog/036-snapshot-ax-modo-por-defecto.md) | R2–R5 hechos (2026-12-06): mapeo en una sola evaluación (`ax`/`dom` de motor en release: SPA 1,8×, artículo 2,3×), OOPIF anidados y `scopeRef` cross-origin con su árbol AX, bench con 1 y 4 iframes; **pendiente de la decisión del usuario sobre `ax` por defecto (R1)** con la tabla de `docs/benchmarks-snapshot-ax.md`; `dom` sigue por defecto |

Siguiente ID libre: **040**. Los IDs 035, 037 y 038 quedaron sin usar (la 031 se cerró sin seguimiento y no usó la 037; la 032 tampoco necesitó la 038) y no se reasignan; la 039 se cerró sin seguimiento propio.

### Mapa de capacidades pendientes (2026-12-06)

Capacidades identificadas frente a navegadores para agentes comparables (Playwright MCP, Chrome
DevTools MCP, agent-browser, browser-use) y la spec que las recoge:

| # | Capacidad | Spec |
| --- | --- | --- |
| 1 | Aserciones deterministas (`expect`) | 023 |
| 2 | Árbol de accesibilidad, `find` y snapshots incrementales | 024 (Gherkin con rol y nombre: 025) |
| 3 | Interceptación y simulación de red (`route`) | 026 |
| 4 | `localStorage`/`sessionStorage`, IndexedDB y estado de sesión portátil | 027 |
| 5 | Emulación de red, CPU, geolocalización y permisos; `emulation`/`policy`/`record` por MCP | 026 |
| 6 | `evaluate` restringido | 027 |
| 7 | HAR y traza de rendimiento | 026 |
| 8 | Diferencia visual (capturas frente a referencia) | 023 (diferencia de snapshots: 024 `delta`) |

Las 023, 024, 026 y 027 proponen el mismo módulo `engine/devtools.rs` (sesión DevTools con
respuesta, hoy en `engine/canopy.rs`) y crecen el catálogo MCP por encima del presupuesto de la
spec 021 (≤ 13 000 B): el nuevo presupuesto se decide una vez, para todas. Con la 023 mide 12 890 B.
