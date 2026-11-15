> **Historial.** Copia literal del `README.md` anterior (hasta la versión 0.1.3, commit `7ab06a1`), conservada por su registro de verificación por slice y sus ejemplos de protocolo. Solo se ajustaron los destinos de los enlaces relativos para que funcionen desde `docs/`. El estado vigente está en [`README.md`](../README.md), [`AGENTS.md`](../AGENTS.md) y [`specs/README.md`](../specs/README.md).

# Nautaz Browser — base Rust + CEF

**Navega con propósito.** El navegador que tus agentes pueden controlar.

Nautaz Browser es un navegador controlable por agentes de inteligencia artificial y automatización. Su workspace permite observar páginas, organizar sesiones aisladas en mosaico y consultar evidencias. Producto: **Nautaz Browser**; CLI y binario: `nautaz`.

**Decisión:** Rust para el host, CEF para Chromium y egui/wgpu para el mosaico nativo. Sin Electron, Tauri, Node, Playwright ni Chrome instalado aparte.

**Ramas:** el desarrollo va en `develop` (un push ahí no ejecuta CI); solo un PR `develop`→`main` ejecuta la validación, y al fusionarlo se publica el release `v<versión>` ([flujo](../docs/release-linux.md#flujo-de-ramas-y-releases)).

## Estado de entrega

| Componente | Estado |
| --- | --- |
| Núcleo Rust, validación, estado y buffers | Implementado; 311 pruebas pasan (`cargo test --locked`) |
| Protocolo JSONL persistente | Implementado; build diagnóstico ejecutable |
| Backend CEF offscreen | Implementado; compila y corre en Linux (smoke real pasa, DeepL verificado); aislamiento, popups, descargas, permisos y diálogos validados (e2e_s1) |
| Control de teclado S2 (Slice A) | `press`, `fill`, `clear` y rechazo de controles en `type`; verificado con CEF real (`e2e_s2.py`) |
| Navegación y feedback S2 (Slice B) | `navigationId`, URL final, título, `back`/`forward`/`reload`, eventos y redirects; `click`/`type`/`fill`/`clear`/`press` devuelven target/foco real. Verificado (`e2e_s2.py` 69/69) |
| Observación y acción S2 (Slice C) | `snapshot` DOM acotado con redacción, `wait` por selector/texto/rol/URL y `act` con espera+captura/snapshot. Verificado (`e2e_s2.py` 115/115) |
| Control avanzado S2 (Slice D) | Refs accionables con revisión, `act` por `ref`, `select`/`hover`/`drag`, `scrollTo`/`scrollBy` y ratón completo (botones, doble clic, modificadores, wheel). Verificado (`e2e_s2.py` 171/171); touch en Slice Y |
| Touch OSR S2 (Slice Y) | `touch` con `tap` (punto o ref), `longPress`, `swipe` y `pinch` (dos ids) por `SendTouchEvent`: eventos `touch*`/`pointer*` con `pointerType:"touch"`, click sintetizado en tap, scroll en swipe; sin fallback a ratón; también en `act`/`plan`. Verificado (`e2e_s2_touch.py` 28/28) |
| Lectura de contenido (`text`/`html`/`meta`) | `text`: texto visible completo en `plain`/`markdown` paginado por `cursor`; `html`: bloque por selector/ref con `strip` y redacción; `meta`: SEO/head con `issues`. El clic por ref en enlaces partidos en dos líneas usa los fragmentos de línea. Verificado (`e2e_s2_text.py` 63/63) |
| Exportar a PDF (`pdf`, spec 008) | Imprime el documento completo (todas las páginas, no el viewport) con el pipeline de impresión de Chromium: aplican `@media print` y `@page`; `media:"screen"` opcional, papel A4/Letter/Legal/A3/A5/Tabloid o pulgadas, `landscape`, márgenes, `scale`, `pageRanges`, cabecera/pie por defecto, PDF etiquetado y outline. Salida en `<artifacts>/pdf/<uuid>.pdf` (0600, cuota de artefactos) con `bytes`, `sha256` y `pages`. Por socket, `nautaz cli`, MCP `observe` y `plan`; con lease. Verificado headless (`e2e_s3_pdf.py` 52/0/0) y en la ventana desktop (0.1.3) |
| Memoria por espacio (spec 011) | Como el administrador de tareas de Chrome: `status.memory`/`space.list[].memory` y el comando `memory` dan la RAM real (PSS de `/proc`) de los procesos de cada espacio, incluidos los iframes de otro origen (OOPIF), con alcance de proceso, `shared-process`/`sharedWith` si un proceso sirve a varios espacios, edad y `stale`, y `available:false` en vez de `0` cuando no hay dato; el total de la app (browser, GPU, red/utilidades, zygotes y renderers) se mide aparte contando cada proceso una vez. La ventana lo muestra en cada tile y en la barra («RAM total»); MCP `inspect memory`. Solo Linux. Verificado contra `/proc` (`e2e_s3_memory.py` 41/0 headless, 42/0 ventana) |
| Inspector SEO/Rendimiento, `activity` y preferencias (spec 014) | Inspector con pestañas **SEO** (resumen y todas las incidencias heurísticas de `meta`, bajo demanda) y **Rendimiento** (LCP, CLS, INP, FCP y TTFB de `metrics` con Bueno / Necesita mejora / Deficiente según web.dev, «No disponible» con el motivo real; CrUX solo con botón y clave). Nuevo comando `activity` (y MCP `inspect` `activity`): registro por espacio, en el host y en todos los modos, de comandos atendidos (método, ok/código, duración, origen `socket`/`stdin`/`ui`) y eventos de la página, sin parámetros ni secretos; la pestaña Actividad lee la misma fuente. Panel de preferencias nuevo (Apariencia, Idioma, Ventana, Vista, Atajos) |
| Monitor de apertura (spec 013) | Con varios monitores, la ventana se abre donde se elija sin robar el foco: `--monitor <conector\|primary\|cursor>` > `NAUTAZ_MONITOR` > selector «Abrir en monitor» de la barra (guardado en `desktop.json`, aplica al siguiente arranque y mueve la ventana ya) > donde está el cursor (comportamiento anterior). Centrada y acotada al 85 % del monitor; monitor ausente → cursor + aviso. `capabilities.window.monitors`/`monitor`. Solo X11 (Wayland: ignorado con aviso). Verificado en 4 monitores (`e2e_s3_monitor.py` 70/0) |
| Iframes y shadow DOM S2 (Slice R) | `snapshot`/refs atraviesan iframes same-origin y shadow roots abiertos; un iframe cross-origin no se recorre. Verificado (`e2e_s2.py` 171/171) |
| Dialogs y popups S2 (Slice S) | `dialog` acepta/descarta alert/confirm/prompt/beforeunload (`promptText`, `NO_DIALOG`); `policy` por espacio (`dialogs` manual\|accept\|dismiss con timeout, `popups` child\|sameSpace\|block); `window.open`/`target=_blank` nunca se pierden: emiten `popupEvents` y, en `child`, abren un espacio hijo con `openerSpace` (sin `window.opener`). Verificado (`e2e_s2_dialogs.py` 26/26) |
| Descargas y uploads S2 (Slice T) | Nunca abre diálogos del sistema: descargas `deny` por defecto y, con `policy.downloads=allow`, guardadas solo bajo `<downloads>/<space>` (`NAUTAZ_DOWNLOADS`/`--downloads-dir`) con nombre saneado, cuotas por archivo/espacio y sha256 en `status.downloads`; `upload` arma archivos de `<uploads>` (`NAUTAZ_UPLOADS`/`--uploads-dir`) para el siguiente `<input type=file>` y rechaza traversal/symlinks con `PATH_NOT_ALLOWED`. Verificado (`e2e_s2_files.py` 25/25) |
| Frames cross-origin/OOPIF S2 (Slice U) | `frames` enumera el árbol de frames CEF (id, parentId, URL redactada, origin, isMain, crossOrigin); `snapshot` con `crossOriginFrames:true` ejecuta el probe dentro de cada frame cross-origin (OOPIF incluido) y fusiona sus nodos con `frameId` y rect top-level; refs `f<n>:r<m>` para fill/click/select/hover en el frame correcto, ligadas al elemento (spec 007; `STALE_REFERENCE` si se desconecta o el frame navega, o tras mutación con `revision`); sin desactivar site isolation. Verificado (`e2e_s2_frames.py` 25/25) |
| Replay de evidencia S2 (Slice V) | `evidence` start/stop/status/export por espacio (off por defecto): timeline acotado de comandos con args redactados, eventos de navegación/diálogo/popup/consentimiento/descarga/file chooser/errores de consola y frames PNG opcionales tras acciones mutadoras; `export` escribe un bundle con `timeline.json` versionado, `frames/` e `index.html` estático (**replay visual**) y un plan F19 derivado (**reejecución**, nunca automática, secretos como `${secret_N}`/`valueFromSecret`). Verificado (`e2e_s2_evidence.py` 21/21) |
| Gates S2 (spec 003) | Suite `examples/gate_s2_*.py` con Chromium real; bugs B1–B7 corregidos: redacción por valor de secretos, URLs redactadas en `status`/`space.list`/eventos, `plan.variables` sin secretos, hit-test en clics por ref (`TARGET_OBSCURED`), `wait` que atraviesa shadow DOM, `act` sin `wait` acotado en páginas que repintan (`actionApplied`), crash del renderer como `phase:"crashed"`/`RENDERER_CRASHED`. Resultados en `docs/gates-s2.md` |
| Grabación WebM S2 (Slice W) | `record` start/stop/status bajo demanda con la feature `recording`: VP8 por defecto, VP9 opt-in (libvpx estático + libwebm), timestamps reales, cola acotada con drops contados, encoder en un worker fuera del hilo UI de CEF, límites de fps/resolución/duración/cuota, sha256 al parar y `status.recording`. Sin la feature, `RECORDING_UNAVAILABLE`. Verificado (`e2e_s2_recording.py` 30/30 con `ffprobe`) |
| Perfil aislado S2 (Slice E) | Perfil temporal único por proceso, perfil persistente opt-in, lock `PROFILE_BUSY` y recuperación de locks stale. Verificado (`e2e_s2_profiles.py` 21/21) |
| Daemon, CLI, leases y skill S2 (Slice F) | `serve`/`cli` por socket Unix, espacios persistentes, leases opt-in y skill `nautaz-browser`. Verificado (`e2e_s2_cli.py` 30/30) |
| Planes tipados S2 (Slice G) | `plan` con variables `${name}`, `as`, deadline total, stop-on-error, 1–64 pasos y resultado por paso. Verificado (`e2e_s2_plan.py` 12/12) |
| MCP stdio S2 (Slice H) | `nautaz mcp` JSON-RPC 2.0 sobre stdin/stdout, cinco tools (`workspace`, `observe`, `act`, `run`, `inspect`) y forward al daemon Unix sin CEF ni display. Verificado (`e2e_s2_mcp.py` 33/33) |
| Capturas avanzadas S2 (Slice I) | `screenshot` viewport/fullPage/element/clip, cursor opcional y PNG; tiling full-page con restauración de scroll y límites 8192/16 MP. Verificado (`e2e_s2_capture.py` 13/13) |
| Recursos, assets y consola S2 (Slice J) | `resources` (CEF request/response/complete, redacción, filtros, summary), `console` (errores/redacción/buffer) y `assets` (inline counts/bytes/types). Verificado (`e2e_s2_observability.py` 16/16) |
| Emulación responsive S2 (Slice K) | `emulation` per space: DPR, UA, Accept-Language/locale, timezone, color scheme, reduced motion y touch; reset y persistencia. Verificado (`e2e_s2_emulation.py` 17/17) |
| Consentimiento explícito S2 (Slice L) | `consent` opt-in con target `ref`/`selector`/`text`, reject/accept, `acceptMarketing` obligatorio para accept, eventos acotados y política default off. Verificado (`e2e_s2_consent.py` 12/12) |
| Métricas locales S2 (Slice M) | `metrics` por espacio con navegación, paint/FCP, LCP/CLS de `PerformanceObserver`, INP explícitamente no disponible sin interacción, heap Chrome-only, entorno y `PerformanceResourceTiming`; datos de laboratorio, nunca CrUX/campo. Verificado (`e2e_s2_metrics.py` 21/21) |
| CrUX de campo S2 (Slice N) | `crux` por URL u origen, `formFactor`, métricas opcionales, guard de URLs internas, clave solo por `NAUTAZ_CRUX_API_KEY`, endpoint mockeable, errores tipados y caché en memoria de 1 h. Verificado (`e2e_s2_crux.py` 15/15); sin llamada real a Google |
| Cancelación real S2 (Slice O) | `cancel` prioritario por el listener del daemon, generaciones por espacio/global, `CANCELLED`/`PLAN_CANCELLED`, aborto de `wait`/`act`/`plan` en <500 ms y efectos parciales explícitos. Verificado (`e2e_s2_cancel.py` 13/13); stdin `--service` best-effort y MCP sin forward |
| Runner Gherkin S2 (Slice P) | `nautaz gherkin` nativo por socket, parser oficial `gherkin` 0.16, pasos tipados ES/EN, Background, Scenario Outline/Examples, tags, secretos, JSON/JUnit y exit codes 0/1/2; sin CEF ni display. Verificado (`e2e_s2_gherkin.py` 14/14) |
| UI nativa mosaico + cursor por espacio | Abre y muestra espacios en mosaico (Linux); arreglados pánico wgpu y cierre; cursor propio verificado; layout del mosaico corregido y comprobado con 1 y 8 espacios; identidad Nautaz (Manrope, icono Paso, temas claro/oscuro) aplicada |
| Bootstrap Linux | Implementación inicial, requiere SDK y sandbox/display funcionales |
| Bootstrap Windows/macOS | Pendiente; devuelve error explícito |
| Transporte daemon Windows/macOS (Slice X) | Una abstracción `Listener`/`Connection` en `nautaz-runtime::transport`: socket Unix en Linux/macOS (default `$TMPDIR/nautaz-<user>/nautaz.sock` en macOS, límite `sun_path` 104/108 con `SOCKET_PATH_TOO_LONG`, directorio propio o sticky o `SOCKET_INSECURE_DIR`) y Named Pipe `\\.\pipe\nautaz-<user>` en Windows (DACL solo del usuario, `PIPE_REJECT_REMOTE_CLIENTS`, primera instancia exclusiva → `SOCKET_BUSY`, cliente con identificación y verificación del dueño). **Compile-only, sin ejecución real en Windows/macOS**; `serve` sigue bloqueado por el gate CEF |
| Headless sin X11/Wayland (F43, spec 004) | Linux: sin `DISPLAY`/`WAYLAND_DISPLAY`/Xvfb resuelve a headless (`--headless`, `NAUTAZ_HEADLESS`), con `--ozone-platform=headless --use-angle=swiftshader`, sandbox activo y `capabilities.display`. Verificado (`e2e_s3_linux.py` 46 PASS/1 GAP, `e2e_s2.py --headless` 171/171) |
| Limpieza y retención (F47, spec 004) | Cuotas de disco `QUOTA_EXCEEDED` (`NAUTAZ_QUOTA_*_BYTES`), `nautaz artifacts usage\|prune` opt-in y cierre ordenado con SIGTERM; sin huérfanos tras `shutdown`/SIGTERM/muerte del padre. Verificado en Linux |
| Paquete Linux y actualización firmada (F39/F46, spec 004) | `scripts/package-linux.sh` (por defecto `desktop,recording`): `tar.gz` y `.deb` reproducibles con runtime CEF, ventana Nautaz, `.desktop` e iconos, lanzador, health check (`/usr/bin/nautaz-healthcheck`), licencias y SBOM CycloneDX; `.AppImage` si hay `appimagetool`; `nautaz update verify\|apply\|rollback` con ed25519, anti-downgrade y rollback automático. Verificado en local y en contenedores Ubuntu 22.04/24.04; falta máquina limpia real y CI ([guía](../docs/release-linux.md)) |
| MCP, Gherkin, video, CrUX, cancelación, AX nativo | MCP stdio (Slice H), métricas locales (Slice M), CrUX de campo (Slice N), cancelación real (Slice O) y runner Gherkin (Slice P); video y AX nativo siguen pendientes; el snapshot es DOM/JS, no AX |

**No es todavía un navegador comercial terminado ni un release multiplataforma validado.** `cargo check` con `cef/dox` no enlaza ni ejecuta Chromium. No usar ese resultado como evidencia E2E.

## Verificación realizada en esta entrega

- `cargo test --locked`: **11 pruebas aprobadas en la entrega original** (8 de protocolo + 3 de tema y contraste); hoy son 91 (ver actualizaciones S2).
- `cargo check --locked --features cef-check,desktop`: **aprobado** (tipos, sin link CEF).
- Ejecución del binario diagnóstico: respuesta capabilities y rechazo ENGINE_UNAVAILABLE correctos.
- Sintaxis del cliente Python: comprobada.
- `cargo build --locked --features cef-engine`: **bloqueado al descargar CEF**, error de conexión del build script upstream (`connection refused`). No se llegó al enlace nativo.
- Runtime Chromium, UI visual y smoke E2E: **no ejecutados** en la entrega original. No hay resultados de rendimiento reales.

### Actualización posterior (Linux, 2026-10-20)

- `cef-engine` y `desktop` compilan; `examples/smoke.py` pasa con y sin `--desktop`. Requiere `LD_LIBRARY_PATH=target/debug`.
- Corregidos dos defectos de `desktop` (pánico wgpu por falta de backend; `shutdown` que no cerraba).
- Pendientes F04/F09/F13 cerrados con `examples/e2e_s1.py` (26/26 en escritorio; en servicio el check del ratón solo es fiable sin mover el ratón real): aislamiento de sesión, bloqueo de popups/descargas/permisos/diálogos, cursor por espacio y ratón físico intacto.
- Flujo real verificado en DeepL (cambiar idioma y traducir). Detalle, comandos y limitaciones: [Operación y evidencia](../docs/operacion-y-evidencia.md).
- Identidad Nautaz aplicada a `desktop` y verificada en Xephyr (`DISPLAY=:9`): Manrope, barra Abisal, temas claro/oscuro, estados vacío/carga/error, icono Paso y cursor `Agente`. `NAUTAZ_THEME=light|dark` fuerza el tema para revisión.
- Ventana `desktop` (2026-11-14): la barra superior tiene un control de tema (Sistema → Claro → Oscuro, icono + tooltip, navegable con teclado) y un selector de idioma ES/EN. Solo cambia el marco de Nautaz; las páginas conservan sus colores y no se toca la emulación `colorScheme`. Precedencia del tema: `NAUTAZ_THEME` (el control queda bloqueado y muestra `Forzado`) > elección guardada > sistema. Idioma: elección guardada > `LC_ALL` > `LC_MESSAGES` > `LANG` > primera entrada de `LANGUAGE`; `es*` español, `en*` inglés, cualquier otro español (en Windows/macOS sin esas variables, español). Las preferencias se guardan en `$XDG_CONFIG_HOME/nautaz/desktop.json` (o `~/.config/nautaz/desktop.json`; `NAUTAZ_CONFIG_DIR` para pruebas), con escritura atómica, fichero 0600 y directorio 0700; un fichero corrupto o de versión desconocida da valores por defecto con aviso y se mueve a `desktop.json.bak` antes de guardar. Se retiró la etiqueta `S2 / EXPERIMENTAL` del pie.
- Selector de idioma con tres opciones: `Auto` (sigue el idioma del sistema, guardado como `locale:"system"`; el tooltip muestra el detectado, p. ej. `Sistema (español)`), `ES` y `EN`; resaltado según la preferencia guardada.
- Maximizar un espacio (2026-11-14): cada tile tiene un botón maximizar/restaurar (tooltip, Tab + Enter/Espacio) y el doble clic en su cabecera alterna; Esc restaura (la ventana nunca reenvía teclado a las páginas, así que Esc no llega a la página). Maximizado, una tira muestra los demás espacios con su estado (y `Grabando`) para cambiar el maximizado o restaurar. Los espacios ocultos no se pausan: no se llama a `was_hidden` ni se cambia el frame rate, y CEF los sigue pintando (`frameGeneration`, `screenshot`, `record`, `wait`, `plan`). Los agentes usan `layout` (`maximize`/`restore`/`status`); por defecto solo cambia la presentación (mismo viewport, pruebas deterministas) y `fitViewport:true` ajusta el viewport al área y lo restaura (requiere lease). Sin ventana (`--service`, `serve`, headless) responde `{applied:false, reason:"NO_DESKTOP"}`. Evidencia real: `examples/e2e_s3_layout.py` 34/34 (B oculto: 19,8 → 19,9 incrementos/s, ~15 frames/s y la grabación sigue codificando).
- Ventana controlable por socket (spec 009, 2026-11-15): la ventana (`nautaz` sin subcomando o el lanzador `.desktop`) sigue leyendo stdin y además sirve el socket del daemon en el mismo endpoint que `serve` (`$XDG_RUNTIME_DIR/nautaz/nautaz.sock`, `--socket PATH`), así que `nautaz cli …`, `nautaz mcp` y `nautaz gherkin` manejan la ventana que el usuario está viendo (capturas, `fullPage`, `pdf`, `layout`…). `--no-socket` o `NAUTAZ_NO_SOCKET=1` la dejan solo con stdin. Si el socket está ocupado (otro `serve` u otra ventana), la ventana abre igual, avisa por stderr y queda solo con stdin; un socket stale (proceso matado) se recupera si es un socket del usuario (`serve` sigue respondiendo `SOCKET_STALE`). `cancel` lo responde el hilo del listener; `shutdown` (socket o stdin), cerrar la ventana y SIGTERM cierran en orden y borran el socket. `capabilities.window` informa `present`, `control` y `socket.{path,status,error}`. La ventana pasa por `HostEngine` como `serve`: cuotas F47 y `capabilities.display`/`artifacts` también en escritorio. Evidencia: `examples/e2e_s3_desktop_socket.py` 47/0 (cancel 0,02 s, `shutdown` 0,17–0,21 s). El `shutdown` por stdin que no cerraba la ventana con 0.1.2 no se reprodujo (1 y 3 espacios, páginas reales, grabación activa, ventana minimizada: 0,16–0,31 s).
- Fluidez de la ventana (spec 010, 2026-11-15): la ventana se congelaba 2–4 s al redimensionar porque egui la dibujaba en la GPU discreta (NVIDIA + PRIME) sobre una pantalla de la integrada; ahora usa la GPU de bajo consumo (`WGPU_POWER_PREF=high` lo revierte) y el redimensionado queda en ≤ 35 ms por frame. Los frames OSR se suben como textura wgpu `Bgra8Unorm` nativa sin conversión CPU (fallback de una pasada con `NAUTAZ_TEXTURE_UPLOAD=cpu` o backend GL) y solo para los espacios visibles; CEF se bombea con `on_schedule_message_pump_work` y como mínimo a 60 Hz, en vez de repintar a la frecuencia del monitor (144 → ~64 frames/s en reposo). `NAUTAZ_PERF=1` imprime métricas de render por stderr; `bench/desktop_render.py` reproduce la medida. El pintado acelerado OSR (dmabuf) se evaluó y no se implementa (rompería capturas/grabación; detalle y números en [benchmarks de la ventana](../docs/benchmarks-desktop-render.md)).
- Memoria por espacio (spec 011, 2026-11-15): un hilo lee cada 2 s el PSS de `/proc/<pid>/smaps_rollup` de todos los procesos de Nautaz (RSS de `status` como respaldo). Cada renderer publica su id de Chromium en el nombre de su hilo principal (`nautaz-r<id>`), porque los renderers sandboxed tienen su propio PID namespace y la línea de comandos del zygote; el motor lo cruza con los ids de frame de CEF, así que un espacio con un iframe de otro origen suma sus dos renderers. Medido: espacios de 24–48 MB, una página que reserva 200 MB da 245 MB, total de la app 700–740 MB en 13 procesos, igual que un recorrido independiente de `/proc`. Los espacios no comparten renderers (cada uno tiene su `RequestContext`); si ocurriera, se etiqueta «RAM proceso» y el total no lo suma dos veces. Coste ≈1,3 % de un núcleo. [Spec](../specs/done/011-memoria-por-espacio.md).
- Rediseño de la ventana (spec 012, cerrada, 2026-11-15): entorno compacto de observación. Cabecera Abisal de 44 px con migas, «Solo observación», canal de control real y menú de preferencias (tema, idioma y monitor, con la misma persistencia); lista lateral plegable y redimensionable con favicon, título, agente (propietario del lease), estado, filtro y RAM total; barra con Vista general, Enfocar (`layout maximize`), distribución Automática/Mosaico/Mixta (columna para viewports verticales) y Ajustar/100 %; paneles con favicon real (descargado por el propio navegador, chip con contraste), estado icono+texto, URL copiable con seguridad real de Chromium (candado, aviso de certificado, «No seguro», local), página escalada con `min(A/W, B/H)` sin cambiar el viewport, y pie `RAM · W × H · Vista N %`. Divisores arrastrables y con flechas. Fase B (2026-11-15): inspector compartido acoplado abajo (Ctrl+J; Consola con niveles, filtros, recuentos y vaciado local; Red con fallos; Actividad con comandos atendidos y eventos; Detalles), mosaico sin celdas vacías, proporciones de divisores e inspector guardados en `desktop.json`, atajos de teclado, movimiento reducido y contraste verificado. Verificado con páginas locales y sitios reales (`examples/e2e_s3_redesign.py` 48/0, [capturas](../docs/rediseno-capturas/)); E2E de ventana sin regresiones. [Auditoría](../docs/rediseno-auditoria.md), [spec](../specs/done/012-rediseno-nautaz.md).
- Inspector SEO y Rendimiento, actividad para agentes y preferencias (spec 014, cerrada, 2026-11-15). **SEO**: lee `meta` solo con la pestaña visible (al abrirla, una vez por navegación terminada y con «Actualizar»; nunca por frame ni con la pestaña oculta) y muestra título y longitud, descripción, canonical, indexación (meta robots + `X-Robots-Tag`), `lang`/hreflang, Open Graph/Twitter, bloques JSON-LD con tipo, H1 y esquema de encabezados, imágenes sin `alt` y todas las incidencias con su severidad, marcadas como heurísticas. **Rendimiento**: `metrics` (laboratorio, «esta sesión») con tarjetas LCP/CLS/INP/FCP/TTFB clasificadas con los umbrales de web.dev (lógica pura en `nautaz-protocol/src/vitals.rs`, TDD), navegación, heap JS y resumen de recursos; INP «No disponible · Sin interacción todavía»; lectura al abrir, dos relecturas automáticas a 5 s (LCP/CLS se asientan) y luego solo con «Actualizar» o navegación, porque el probe de `metrics` espera ~300 ms en el hilo de la UI. Datos de campo CrUX solo con botón, con `NAUTAZ_CRUX_API_KEY` y URL pública, en un hilo aparte. **`activity`**: el registro de Actividad pasa al `HostEngine` (`nautaz-runtime`), así existe en ventana, `serve` y headless; `{space, limit 1–500, since (seq), kinds}` → entradas acotadas (300 comandos + 200 eventos por espacio) y redactadas (nunca parámetros, texto escrito, mensajes de error, textos de diálogo, nombres de archivo ni textos de consentimiento); los eventos de navegación llevan ahora `atMs` del motor. **Preferencias**: panel anclado al engranaje con tema e idioma segmentados, lista de monitores (resolución, «Principal», «Donde está el cursor», «Se aplica al próximo inicio» + «Mover ahora»), vista (distribución, lista plegada) y atajos como teclas; se cierra con Esc o clic fuera; misma persistencia. `examples/e2e_s3_activity.py` 29/0 headless y 31/0 ventana, `e2e_s3_redesign.py --real` 83/0. [Spec](../specs/done/014-inspector-seo-rendimiento-actividad.md), [capturas](../docs/rediseno-capturas/).
- Monitor de apertura (spec 013, 2026-11-15): la ventana se abría en el monitor del cursor y se llevaba el foco. Ahora `--monitor HDMI-1-0` (nombres de conector de `xrandr --listmonitors`, `primary` o `cursor`; sin índices porque cambian al conectar monitores), `NAUTAZ_MONITOR` o el selector «Abrir en monitor» de la barra (lista los monitores con resolución y marca de principal, más «Donde está el cursor»; se guarda en `desktop.json` como `monitor`) eligen el monitor; sin configurar, todo sigue como antes. Los monitores se leen por RandR 1.5 con `x11rb` antes de crear la ventana (sin ejecutar `xrandr`); la ventana sale centrada, 1400×900 o el 85 % del monitor si es menor (así GNOME no la auto-maximiza), y con `_NET_WM_USER_TIME=0` para que el gestor no la active (`with_active(false)` no hace nada en X11 con winit 0.30). Un monitor desconectado abre donde está el cursor con aviso por stderr; un valor inválido sale con código 2 antes de iniciar CEF. `capabilities.window.monitors` y `window.monitor` (`requested`, `source`, `saved`, `placed`, `fallback`, `focus`). Medido en GNOME/Mutter con 4 monitores en dos GPU, uno vertical: dentro del monitor, sin maximizar y sin cambiar la ventana activa (`examples/e2e_s3_monitor.py` 70/0). [Spec](../specs/done/013-monitor-de-apertura.md).

### Actualización S2 Slice A (Linux, 2026-10-21)

- Protocolo de teclado: `type` inserta, `fill` reemplaza el contenido del campo enfocado, `clear` lo vacía y `press` envía teclas con nombre o acordes (`Enter`, `Tab`, `Escape`, flechas, `Ctrl+A`, `Ctrl+Shift+A`, `F1`–`F12`). Todo usa eventos de teclado de CEF; no hay puente JS/DOM.
- `type` y `fill` rechazan caracteres de control ASCII con `error.code = "USE_PRESS"`; una tecla o acorde desconocido devuelve `INVALID_KEY`.
- `cargo test --locked`: **16 pruebas aprobadas** en Slice A. `examples/e2e_s2.py` cubría 22 comprobaciones de teclado con CEF real en Xephyr `:9` (formulario de un campo, envío único con `Enter`, reemplazo con `fill`, vaciado con `clear`, `press` imprimible, texto acentuado, códigos `USE_PRESS`/`INVALID_KEY`).
- En Slice A quedaban pendientes F49 (elemento/foco de destino) y F50 (`navigationId`, URL final, título); se cierran en Slice B.

### Actualización S2 Slice B (Linux, 2026-10-21)

- F50: `status` y `space.list` exponen `navigationId` monotónico, `requestedUrl`, `url` final, `title`, `canGoBack`, `canGoForward`, `navigationEvents` (máximo 32; `start`/`commit`/`finish`/`fail`) y `redirects` (máximo 16). Nuevos comandos `back`, `forward` y `reload`. Cada navegación de documento consume un solo id; los redirects no lo incrementan.
- F49: `click`, `type`, `fill` y `clear` devuelven `target` (`tag`, `role`, `name`, `ref`, `rect`, `editable`) y `focus.before`/`focus.after`. Un clic sin objetivo devuelve `NO_TARGET` sin enviar el evento; `type`/`fill`/`clear` sin campo editable devuelven `NO_FOCUS` sin enviar input. `press` devuelve foco pero funciona sin él.
- CEF no permite `Frame::visit_dom` desde el proceso browser (es API de render process), así que el hit test y el foco se obtienen con `execute_java_script` (`document.elementFromPoint`, `document.activeElement`) más un canal `console.log` con nonce capturado por `DisplayHandler::on_console_message`. El `ref` es informativo (ruta DOM), no una referencia accionable de F22.
- `cargo test --locked`: **26 pruebas aprobadas**. `examples/e2e_s2.py`: **69/69** con CEF real en Xephyr `:9`, incluyendo navegación por clic/formulario, redirects, `back`/`forward`/`reload`, fallo de carga, `NO_TARGET`, `NO_FOCUS` y geometría/foco del objetivo. `smoke.py` pasa; `e2e_s1.py` 26/26 con el puntero X parkeado (el check UC02 es sensible al puntero del host).
- Siguen pendientes F21 (snapshot textual/AX), F25 (esperas por condición) y F54 (actuar+observar en una llamada); F22 tampoco está implementado y no se debe tratar `ref` como referencia estable.

### Actualización S2 Slice C (Linux, 2026-10-21)

- F21 `snapshot`: árbol de roles derivado del DOM (no AX nativo) con `ref` informativo, `tag`, `role`, `name`, `value` opcional, `rect`, `editable`, `visible`, `depth` y `childCount`. Filtros `scope`, `role`, `text`, `limit` (1–500), `maxDepth` (1–32), `cursor`; `maxDepth` por defecto 32; respuesta con `count`, `total` (coincidencias reales), `truncated`, `depthTruncated`, `nextCursor` y presupuesto de salida (~128 KiB). E1: `name` se corta a 200 caracteres y `value` a `valueMaxChars` (1–20000, 500 por defecto); un nodo cortado lleva `nameTruncated`/`valueTruncated` (con `valueLength` completo) y `fieldsTruncated` cuenta esos nodos. Para leer un valor largo entero: `scope` al elemento + `valueMaxChars`. Un valor redactado nunca lleva longitud ni marca. `wait load` implica que ya hay primer frame (E4) y `screenshot` espera el primer frame hasta 1,5 s; un punto fuera del viewport (también un ref que sigue fuera tras el scroll-into-view) da `OUT_OF_VIEWPORT` (E3).
- F21 redacción: valores omitidos por defecto; con `includeValues=true`, password/email/secret/token/API-key/credit/CVV se devuelven como `[redacted]` y el valor crudo nunca sale de la página. El probe vuelve a limitar en host y el árbol está acotado a 500 candidatos y 5000 nodos visitados.
- F25 `wait`: condiciones `load`, `domReady`, `selector`, `text`, `role`+`name`, `url` (contains/equals) `networkQuiet` (B05: `idleMs` 100–10000, 500 por defecto, sin peticiones iniciadas/respondidas/terminadas en esa ventana; `maxInflight` 0–8, 0 por defecto, tolera de forma explícita peticiones pendientes como long-poll) y `all`; `timeoutMs` 1–30000 y `pollMs`. Devuelve `matched`, `kind`, `elapsedMs`, `navigationId`, `url`, `title` (y `network` con `inflight`/`idleForMs` en `networkQuiet`); timeout con `WAIT_TIMEOUT`. Una petición cuenta como pendiente hasta sus cabeceras de respuesta: el cuerpo posterior no se observa porque CEF no siempre entrega `on_resource_load_complete` para XHR/fetch. Los WebSocket no cuentan. `response` sigue devolviendo `UNSUPPORTED_CONDITION`.
- F54 `act`: acciones `click`, `type`, `fill`, `press`, `clear`, `navigate`; reutiliza exactamente los helpers de F49/F23 (mismos NO_TARGET/NO_FOCUS, sin duplicar lógica). Con `wait` aplica la condición; sin `wait` exige frame posterior al baseline, estable 200 ms o aceptado tras 1 s de asentamiento máximo si la página repinta sin parar (`wait.stable:false`). Devuelve acción, `status`, `frameGeneration`, `navigationId`, snapshot y/o screenshot opcionales. Timeout con `ACT_TIMEOUT`.
- `cargo test --locked`: **30 pruebas aprobadas**. `examples/e2e_s2.py`: **115/115** con CEF real en Xephyr `:9` (snapshot/redacción/paginación, esperas y timeout, act con texto/navegación/captura y fallos F49). `smoke.py` pasa; `e2e_s1.py` 26/26 con puntero X parkeado.
- En ese avance seguían pendientes F22 (refs accionables/estables sobre el snapshot), F26/F28 (red/consola), F29 (responsive), F30 (capturas avanzadas), F53 (perfil aislado) y F55.

### Actualización S2 Slice D (Linux, 2026-10-21)

- F22: el snapshot devuelve `revision` y `navigationId`; `ref` es ahora una referencia accionable (`rN`) emitida por un registro por documento, y `path` conserva la ruta DOM informativa. Desde la spec 007 la ref queda ligada a la identidad del elemento (`WeakRef`): sigue valiendo mientras el elemento siga conectado al mismo documento aunque la página o el propio elemento muten, el mismo elemento conserva la misma ref entre snapshots y los números no se repiten entre documentos del espacio. El `MutationObserver` solo cuenta mutaciones para el modo estricto. `click`/`type`/`fill`/`clear`/`hover`/`drag`/`select` y `act` (`kind:"click"`) aceptan `ref` + `revision` opcional (estricta: cualquier mutación desde ese snapshot invalida). Ref desconocida, de otro documento, de un elemento eliminado/reemplazado (sin rebind) o, en estricto, de una revisión anterior devuelve `STALE_REFERENCE` sin enviar input. Los datos de ref siguen siendo de página y no autorizan nada.
- F23: `select` por ref con `value` o `label` (evento DOM `input`+`change`, no popup nativo), `hover` por ref o punto, `drag` de ref/punto a ref/punto con pasos y botón. El fixture verifica cambio de select, `mouseenter`/`mousemove`, y senda de drag hasta `drop`. Touch: CEF expone `SendTouchEvent`, pero la entrega OSR a eventos DOM táctiles no está validada; no se expone comando para no fingir soporte (gap explícito).
- F51: `scrollTo` (x/y absoluto, ref o `top`/`bottom`/`left`/`right`) y `scrollBy` (dx/dy); Y positivo = abajo. Devuelven `scrollX/Y`, `scrollWidth/Height`, `clientWidth/Height` y revisión. El `scroll` legado (rueda, Y positivo = arriba) se conserva documentado como deprecado; no se cambió su signo.
- F52: `click` acepta `button` (left/right/middle), `clickCount` 1–3 y `modifiers` (Shift/Ctrl/Alt/Meta); `mouseMove` en un punto; `wheel` con `deltaX/deltaY`; `drag` con botón/pasos. El doble clic envía la secuencia de conteos 1..N para producir `dblclick`; se verifican contextmenu, auxclick, modificadores y wheel.
- `cargo test --locked`: **35 pruebas aprobadas**. `examples/e2e_s2.py`: **153/153** con CEF real en Xephyr `:9` (refs, staleness por navegación y mutación, select/hover/drag, scroll y métricas, botones/doble clic/modificadores/wheel). `smoke.py` pasa; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F26/F28 (red/consola), F29 (responsive), F30 (capturas avanzadas), F55 y touch OSR. No se declara S2 terminada.

### Actualización S2 Slice E (Linux, 2026-10-21)

- F53: cada proceso usa por defecto un `root_cache_path` temporal único (`nautaz-profile-<pid>-<uuid>` bajo el directorio temporal del sistema) y lo elimina en un cierre limpio. `NAUTAZ_PROFILE=<dir>` o `--profile <dir>` (CLI gana) seleccionan un perfil persistente; el directorio y sus datos no se borran.
- El perfil se bloquea antes de `cef::initialize` con un lock de sistema de archivos sobre `.nautaz-profile.lock` (PID del propietario). Un segundo proceso con el mismo perfil persistente falla con `PROFILE_BUSY` nombrando la ruta, no con `CEF initialize failed`. Un lock file residual de un proceso muerto no bloquea: el lock OS desaparece y el fichero se reescribe (recuperación stale documentada).
- `capabilities` expone `profileMode` (`temporary`/`persistent`) y `profileName` (nombre seguro, sin ruta completa). `root_cache_path` se fija antes de inicializar; el aviso `Please customize CefSettings.root_cache_path` desaparece.
- `cargo test --locked`: **42 pruebas aprobadas**. `examples/e2e_s2.py`: **153/153**; `examples/e2e_s2_profiles.py`: **21/21** (dos instancias simultáneas aisladas, perfil persistente, `PROFILE_BUSY`, lock stale, limpieza temporal y `NAUTAZ_PROFILE`). `smoke.py` pasa; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F26/F28 (red/consola), F29 (responsive), F30 (capturas avanzadas), F55 y touch OSR. S2 sigue en ejecución.

### Actualización S2 Slice F (Linux, 2026-10-21)

- F16: `nautaz serve [--socket PATH] [--profile DIR]` mantiene CEF y los espacios en un daemon sin UI. `nautaz cli <method> [params-json] [--socket PATH]` es un cliente de una sola petición que no inicializa CEF ni necesita display; imprime una línea JSON y sale 0/1/2 según respuesta/conexión. `serve` acepta y lee cada conexión en un listener thread, ejecuta comandos no-cancel en el hilo UI y responde; `cancel` se atiende directamente en el listener; `shutdown` responde antes de salir y elimina el socket.
- Cliente (0.1.1): `cli`/`mcp`/`gherkin` reintentan la conexión mientras el socket falta o rechaza (daemon arrancando), hasta 10 s por defecto (`--connect-timeout SECS`, `NAUTAZ_CONNECT_TIMEOUT`, `0` = sin reintento); después, `SOCKET_CONNECT` con el tiempo esperado. `nautaz serve --headless & nautaz cli space.create '{}'` ya no necesita `sleep`.
- Socket por defecto: `$XDG_RUNTIME_DIR/nautaz/nautaz.sock` o fallback `$TMPDIR/nautaz-<user>/nautaz.sock`; padre 0700, socket 0600. `--socket` lo sobrescribe. NO se usa TCP. Un socket vivo devuelve `SOCKET_BUSY`; uno stale devuelve `SOCKET_STALE` con instrucción explícita y no se borra solo. Linux/Unix primero; Windows/macOS devuelven error de gate.
- F20: `space.claim {owner, ttlMs?}` (default 30000, máx 300000) y `space.release {lease}`. Los comandos mutadores aceptan `lease`; sin lease activo funcionan como antes, con lease activo exigen el token (`LEASE_REQUIRED`/`LEASE_MISMATCH`), y un segundo claim activo devuelve `LEASE_BUSY`. Expiración perezosa; `status`/`space.list` exponen `leaseOwner`/`leaseExpiresAt` pero nunca el token. Lecturas (`status`, `snapshot`, `wait`, `screenshot`, `space.list`, `capabilities`) no se bloquean.
- F18: skill para agentes en [`skills/nautaz-browser/SKILL.md`](../skills/nautaz-browser/SKILL.md) (copia canónica; `.agents/skills/nautaz-browser` es un enlace simbólico relativo), con flujo `snapshot`→`ref`→acción, `wait`/`act`, `serve`/`cli`, leases y perfiles; registrada en `.atl/skill-registry.md`.
- `cargo test --locked`: **49 pruebas aprobadas**. `examples/e2e_s2.py`: **153/153**; `e2e_s2_profiles.py`: **21/21**; `e2e_s2_cli.py`: **30/30** (daemon, CLI sin display, espacios persistentes, leases, socket vivo/stale, permisos y shutdown). `smoke.py` y `smoke.py --desktop` pasan; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F26/F28 (red/consola), F29 (responsive), F30 (capturas avanzadas), F55 y touch OSR. S2 sigue en ejecución.

### Actualización S2 Slice G (Linux, 2026-10-21)

- F19 `plan`: plan tipado por espacio con `deadlineMs` total (default 15000, máx 120000), `stopOnError` (default true), `variables` string y 1–64 pasos. Ops: `navigate`, `wait`, `click`, `type`, `fill`, `clear`, `press`, `select`, `hover`, `drag`, `scrollTo`, `scrollBy`, `snapshot`, `screenshot`. `act` no se incluye para evitar recursión; usar pasos equivalentes.
- Variables `${name}` en URL, texto, ref, key, selector, rol/nombre y valor/etiqueta de select; interpolación de una sola pasada, sin eval. `as:"nombre"` guarda el resultado JSON del paso (máx 64 KiB) para pasos posteriores. `deadlineMs` se reparte entre pasos; los `wait` reciben el tiempo restante y al agotarse el plan se devuelve `PLAN_TIMEOUT`.
- El resultado incluye `completed`, `stoppedAt` (índice 0-based), `steps[{index,op,ok,result|error,durationMs}]`, `failedSteps`, `variables` final y `planError` si paró. `stopOnError:true` corta en el primer fallo; `false` continúa y deja los errores en cada paso. El transporte `ok:true` significa que el plan se ejecutó: hay que mirar `completed`/`planError`, no solo el exit code del CLI. No hay reintentos ocultos.
- `cargo test --locked`: **53 pruebas aprobadas**. `examples/e2e_s2_plan.py`: **12/12** (variables URL/text/key, fill+press Enter, wait URL/text, snapshot `as`, stop/continue, PLAN_TIMEOUT, lease y 65 pasos rechazados); `e2e_s2.py` 153/153; `e2e_s2_profiles.py` 21/21; `e2e_s2_cli.py` 30/30. `smoke.py`/`smoke.py --desktop` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F26/F28 (red/consola), F29 (responsive), F30 (capturas avanzadas), F55 y touch OSR. S2 sigue en ejecución.

## Specs y documentación

Las specs viven en `specs/`, numeradas con tres dígitos. Reglas de estado y TDD: [`.agents/skills/nautaz-specs/SKILL.md`](../.agents/skills/nautaz-specs/SKILL.md). Índice: [`specs/README.md`](../specs/README.md). **TDD obligatorio en código:** test que falla → implementación mínima → verde → refactor.

- [001 — Arquitectura y ADR](../specs/done/001-arquitectura.md): investigación, comparación, decisiones, seguridad, licencias y presupuestos. **done**.
- [002 — S1 base ejecutable](../specs/done/002-base-ejecutable.md): alcance, protocolo, casos de uso y gate S1. **done**.
- [003 — S2 control, E2E y observabilidad](../specs/done/003-control-e2e-observabilidad.md): CLI/MCP/skill, Gherkin, snapshots, recursos, video y métricas. **done**.
- [004 — S3 plataformas y release](../specs/004-plataformas-rendimiento-release.md): slice Linux (headless, servicio, crash, retención, perf) verificado; parte B en Linux: paquete, SBOM/licencias/`cargo deny` y núcleo de actualización firmada ([release Linux](../docs/release-linux.md)); Windows/macOS/firma pendientes. **in-progress**.
- [005 — Brechas de control](../specs/done/005-brechas-de-control.md): capacidades que faltaron al operar el navegador; auditadas B01–B17 con evidencia. **done**.
- [007 — Refs estables ante mutaciones](../specs/done/007-refs-estables-ante-mutaciones.md): refs ligadas al elemento, `revision` como modo estricto; cierra G1/E2. **done**.

Documentación operativa: [Operación y evidencia](../docs/operacion-y-evidencia.md): cómo se compiló, ejecutó y controló el navegador; evidencia S1, driver persistente, DeepL y defectos corregidos.

## Identidad visual

La identidad sigue el [manual de marca v2.1](../docs/manual-marca/nautaz-manual-marca.md). El símbolo **Paso** usa dos orillas y un canal abierto; el icono de aplicación es Abisal con el símbolo Sal. La UI nativa consume roles semánticos desde [`crates/nautaz-theme`](../crates/nautaz-theme/src/theme.rs), no HEX sueltos.

| Rol | Claro | Oscuro |
| --- | --- | --- |
| Fondo | Sal `#F6F8F7` | `#101F25` |
| Superficie | `#FFFFFF` | `#192F37` |
| Texto | Tinta `#172A30` | Sal `#F6F8F7` |
| Acción | Canal `#236F7A` | `#91CFD7` |
| Borde | Borde `#CBD7DB` | `#537782` |
| Error | `#B23C35` | `#FFAAA2` |

Reglas para agentes y contribuciones: [`.agents/skills/nautaz-brand/SKILL.md`](../.agents/skills/nautaz-brand/SKILL.md). Tipografía Manrope 400/600/700 y textos técnicos en monoespaciada; retícula de 4 px, radios 6/10 px y bordes de 1 px. Las páginas visitadas conservan su propio color: el tema solo afecta al marco de Nautaz. Para revisar ambos temas al desarrollar: `NAUTAZ_THEME=light` o `NAUTAZ_THEME=dark` (fuerza el tema por encima del control de la barra). El eslogan en inglés de la UI (`Navigate with purpose`) es una decisión de producto: el manual v2.1 solo define el descriptor internacional.

## Probar el núcleo sin descargar Chromium

Rust estable y Cargo; lockfile incluido. En esta entrega se usó Rust 1.99.1.

```bash
cargo test --locked
cargo run --locked
```

Pegar una línea y pulsar Enter:

```json
{"id":"1","method":"capabilities"}
```

El build por defecto informa `browserAvailable:false`. Esto es intencional; no crea páginas simuladas. Para terminar, cerrar stdin (Ctrl+D en Unix; EOF correspondiente en Windows).

## Comprobar APIs nativas sin enlazar CEF

```bash
cargo check --locked --features cef-check,desktop
```

`cef-check` habilita `cef/dox`; se usa solo para análisis de tipos. No compilar un release con esa feature. La versión CEF está fijada en Cargo.toml y Cargo.lock.

## Compilar el motor real — Linux inicial

Requisitos: toolchain nativo requerido por CEF, SDK/binarios de la versión compatible, librerías de SO, usuario normal y sandbox funcional. Según el build script upstream, CEF se obtiene al construir si no se proporciona `CEF_PATH`. Para caché/redistribución reproducible se debe fijar y verificar el SDK. Leer [cef-rs](https://github.com/tauri-apps/cef-rs) para layout, `CEF_PATH`, paths del loader y distribución.

```bash
# libcef.so queda junto al binario: el loader necesita este path
export LD_LIBRARY_PATH=$PWD/target/debug
cargo build --locked --features cef-engine
# Proceso persistente sin observador (no garantiza ausencia de display):
./target/debug/nautaz --service

cargo build --locked --features desktop
# Ventana nativa: lee stdin y sirve el socket del daemon (spec 009)
./target/debug/nautaz                       # socket por defecto ($XDG_RUNTIME_DIR/nautaz/nautaz.sock)
./target/debug/nautaz --socket /tmp/w.sock  # otro endpoint; --no-socket = solo stdin
./target/debug/nautaz --monitor HDMI-1-0     # spec 013: monitor de apertura (o primary/cursor; NAUTAZ_MONITOR)
./target/debug/nautaz cli capabilities      # desde otro proceso: window.present:true
```

Grabación F31 (opcional): `cargo build --locked --features cef-engine,recording` enlaza libvpx estático (`shiguredo_libvpx`, que en el build descarga un prebuilt) y libwebm. Los avisos de licencia están en `THIRD_PARTY_NOTICES.md`.

```json
{"id":"20","method":"record","params":{"space":"ID","action":"start","fps":15,"codec":"vp8","maxDurationMs":60000,"maxBytes":209715200,"cursor":false}}
{"id":"21","method":"record","params":{"space":"ID","action":"stop"}}
```

`stop` devuelve `path` (`<artifacts>/recordings/<id>.webm`), `encoded`, `droppedQueue`, `durationMs`, `bytes` y `sha256`. El vídeo es VFR: una página estática apenas genera frames, y CEF pinta a 15 fps como máximo.

No hay un instalador ni auto-configurador de librerías nativas en esta entrega. No desactivar sandbox ni ejecutar el motor como root para eludir problemas de entorno. Windows/macOS están bloqueados expresamente hasta implementar sus bootstraps nativos.

## Primera navegación

En el proceso ya abierto:

```json
{"id":"1","method":"space.create","params":{"viewport":{"width":1280,"height":800}}}
```

Sustituir `ID` por `result.space`:

```json
{"id":"2","method":"navigate","params":{"space":"ID","url":"https://example.com"}}
{"id":"3","method":"status","params":{"space":"ID"}}
{"id":"4","method":"screenshot","params":{"space":"ID"}}
{"id":"5","method":"shutdown"}
```

Esperar estado `loaded` y un frame antes de capturar. Para frescura: leer `frameGeneration` en `status` antes de la acción y capturar con `"min_generation": baseline+1` (error `STALE_FRAME` si el frame es anterior); garantiza un frame pintado tras el baseline, no que el efecto esté renderizado (ver `docs/operacion-y-evidencia.md`). Los PNG van a `NAUTAZ_ARTIFACTS`; si no está, a `./artifacts` en builds ejecutados desde `target/` y a `~/.local/share/nautaz/artifacts` (XDG, 0700) en el bundle instalado. No hay grabación continua ni exportación de secretos por defecto; una captura puede contener datos de la página y debe tratarse como evidencia sensible.

Modos de captura (F30):

```json
{"id":"8","method":"screenshot","params":{"space":"ID","mode":"viewport","min_generation":8}}
{"id":"9","method":"screenshot","params":{"space":"ID","mode":"clip","clip":{"x":20,"y":20,"width":320,"height":200},"cursor":true}}
{"id":"10","method":"screenshot","params":{"space":"ID","mode":"element","ref":"r12","revision":3}}
{"id":"11","method":"screenshot","params":{"space":"ID","mode":"fullPage","cursor":false}}
```

`viewport` es el modo por defecto y mantiene `min_generation` (alias `minGeneration`). `clip` recorta el último frame; `element` usa una ref F22, hace scroll into view y falla con `CAPTURE_ELEMENT_CLIPPED` si el rect no cabe. `fullPage` cose tiles verticales/horizontales, espera un frame por tile y restaura el scroll; devuelve `scrollRestored`, `truncated`, `tileCount` y `frameGeneration` del último tile. `element` deja la página desplazada al elemento (no restaura el scroll). `cursor:true` compone la flecha del agente en el PNG; por defecto está excluida. Límites: 8192 px por lado, 16 MP totales (`CAPTURE_TOO_LARGE`), PNG únicamente (`UNSUPPORTED_FORMAT`). Las páginas con fixed/sticky o lazy-load pueden repetir u omitir contenido en fullPage.

Emulación por espacio (F29):

```json
{"id":"15","method":"emulation","params":{"space":"ID","dpr":2.0,"userAgent":"NautazAgent/1.0","acceptLanguage":"es-ES,es;q=0.9","timezone":"America/New_York","colorScheme":"dark","reducedMotion":"reduce","touch":true}}
{"id":"16","method":"emulation","params":{"space":"ID","reset":true}}
```

`dpr` usa `Emulation.setDeviceMetricsOverride`, UA/idioma usan `Emulation.setUserAgentOverride`/locale y header de request, timezone/media/touch usan DevTools. `status` devuelve `emulation` con los valores aplicados y `capabilities` declara los campos soportados. `reset` limpia todo y no se combina con campos. Los valores sobreviven a la navegación y son por espacio; `INVALID_EMULATION`/`UNSUPPORTED_EMULATION` son errores tipados. La emulación no se expone todavía como tool MCP.

Consentimiento explícito (F55):

```json
{"id":"17","method":"consent","params":{"space":"ID","action":"reject","selector":"#reject-all"}}
{"id":"18","method":"consent","params":{"space":"ID","action":"accept","text":"Accept all","acceptMarketing":true}}
```

No hay detección automática: sin `consent` el banner queda intacto. `accept` sin `acceptMarketing:true` devuelve `CONSENT_MARKETING_NOT_CONFIRMED`; targets ambiguos/no accionables dan `INVALID_CONSENT_TARGET` y ausentes `CONSENT_TARGET_NOT_FOUND`. El clic es DOM (`element.click()`), no coordenadas. `status.consentEvents` guarda hasta 32 eventos (con `consentEventsDropped`); el comando requiere lease si hay uno activo. No está expuesto como tool MCP.

Métricas locales (F33):

```json
{"id":"19","method":"metrics","params":{"space":"ID","scope":"all","limit":100}}
{"id":"20","method":"metrics","params":{"space":"ID","scope":"resources","limit":25,"since":500}}
```

`scope` es `page`, `resources` o `all` (default); `limit` acota las entradas de recursos (1–500) y `since` filtra por `startTime` de `PerformanceResourceTiming`. La respuesta declara `lab:true` y `fieldData:false`: son mediciones locales del navegador, no datos de campo ni CrUX (F34). Cada elemento de `metrics[]` trae `name`, `value`, `unit`, `source`, `window`, `available`, `valid` y `reason?`.

- Navegación: TTFB, `domContentLoaded`, `load`, `transferSize`, `encodedBodySize`, `decodedBodySize`, `protocol` y `navigationType`.
- Paint/observadores: `firstPaint`, `fcp`, `lcp` y `cls` (PerformanceObserver con `buffered:true`). Si una entrada no existe o el observador no reporta, queda `available:false`/`valid:false` con `reason`; no se inventa un cero.
- `inp` siempre queda `available:false`, `valid:false`, `value:null`, `reason:"no interaction"`: esta slice no mide interacciones y no fabrica INP.
- Heap: `jsHeapUsed`/`jsHeapTotal` solo si `performance.memory` existe; es una API Chrome-only, no estándar.
- Entorno: DPR, viewport, `visibilityState`, `hardwareConcurrency`, `deviceMemory` (si existe) y tipo de navegación.
- Recursos: `resources.summary` reutiliza el inventario F26 y `resources.entries` añade tiempos de `performance.getEntriesByType('resource')` (duración, transfer/encoded/decoded, iniciador, protocolo y render-blocking). URLs redactadas, límite aplicado y `truncated`/`total` explícitos.

Errores tipados: `INVALID_METRIC_SCOPE` para un scope desconocido, `INVALID_ARGUMENT` para límites fuera de rango y `METRICS_UNAVAILABLE` si el documento o las APIs de Performance no pueden aportar datos. `inspect` de MCP expone `metrics` con `scope`/`limit`/`since`; el resto de consumidores puede usar CLI/protocolo directo. No hay red externa, CDP ni CrUX en esta slice.

CrUX de campo (F34):

```json
{"id":"21","method":"crux","params":{"url":"https://example.com/page","formFactor":"PHONE","metrics":["largest_contentful_paint"]}}
{"id":"22","method":"crux","params":{"origin":"https://example.com","formFactor":"DESKTOP"}}
{"id":"23","method":"crux","params":{"url":"http://127.0.0.1:3000/","allowInternal":true}}
```

`crux` consulta datos de campo de CrUX para una URL u origen público; no es per-space y no se mezcla con `metrics` locales. Requiere `url` xor `origin`; `formFactor` es `PHONE` (default), `DESKTOP` o `TABLET`; `metrics` es una lista acotada de nombres snake_case. La API key se lee **solo** de `NAUTAZ_CRUX_API_KEY`, se envía en la cabecera `X-Goog-Api-Key` y nunca se devuelve ni se registra. El endpoint por defecto es `https://chromeuxreport.googleapis.com/v1/records:queryRecord`; `NAUTAZ_CRUX_URL` existe únicamente para pruebas con un mock local.

Privacidad y errores: por defecto se rechazan `localhost`, loopback, rangos privados/link-local, `.local` y esquemas no HTTP(S) con `CRUX_INTERNAL_URL`; `allowInternal:true` es una excepción explícita que puede enviar esa URL a Google. Las query strings forman parte de la URL de consulta y pueden enviarse a CrUX; no se envían cabeceras de página ni cookies. `CRUX_NO_API_KEY`, `CRUX_NO_DATA` (404/sin métricas), `CRUX_QUOTA` (429), `CRUX_UNAVAILABLE` (5xx/timeout) y `CRUX_INVALID_RESPONSE` son errores tipados. El cliente HTTP es `ureq` 3.4.2 con rustls y JSON, sin shell-out; timeout global de 10 s y cuerpo de respuesta acotado.

La respuesta declara `fieldData:true`, `source:"crux"`, `cached` y `collectionPeriod`; `record.metrics` conserva histogramas/percentiles/fractions normalizados y acotados. La caché es solo memoria, con TTL de 1 h y capacidad 64; `cached:true` indica reutilización. Una consulta exitosa no bloquea el message loop de CEF (se ejecuta en un worker y se bombea el motor mientras espera), aunque el protocolo es secuencial. No hay tool MCP de CrUX; usar CLI/protocolo directo.

Recursos, consola y assets:

```json
{"id":"12","method":"resources","params":{"space":"ID","limit":50,"type":"script","summaryOnly":true}}
{"id":"13","method":"console","params":{"space":"ID","level":"error","limit":50}}
{"id":"14","method":"assets","params":{"space":"ID"}}
```

`resources` devuelve el inventario CEF con URLs redactadas, status/MIME/cabeceras de caché, bytes/duración observados y `dropped`; no guarda cuerpos ni cookies. `console` devuelve mensajes de página con nivel/fuente/línea y mensajes truncados; `clear:true` vacía el buffer sin lease. `assets` devuelve solo conteos/bytes/tipos, nunca el código inline. `since` usa el reloj monotónico del proceso y `cursor` es un offset de paginación.

Teclado (`--features cef-engine`): `type` inserta en el foco, `fill` reemplaza el campo enfocado, `clear` lo vacía y `press` envía una tecla con nombre o un acorde:

```json
{"id":"6","method":"type","params":{"space":"ID","text":"hola"}}
{"id":"7","method":"press","params":{"space":"ID","key":"Enter"}}
{"id":"8","method":"fill","params":{"space":"ID","text":"mundo"}}
{"id":"9","method":"clear","params":{"space":"ID"}}
```

`type` y `fill` rechazan caracteres de control ASCII (`\r`, `\t`, `\n`, C0 y DEL) con `error.code = "USE_PRESS"`; usan el mismo límite de 10 000 bytes. Una tecla desconocida devuelve `INVALID_KEY`.

`click`, `type`, `fill` y `clear` devuelven `target` con `tag`, `role`, `name`, `ref`, `rect` y `editable`, además de `focus.before`/`focus.after`. `click` sin elemento accionable devuelve `NO_TARGET` y no envía el evento; `type`/`fill`/`clear` sin campo editable devuelven `NO_FOCUS` y no envían input. `press` acepta cualquier foco (incluso ninguno). `ref` es informativo: no es una referencia estable ni accionable de F22.

Navegación (`status` y `space.list`): `navigationId` (monotónico), `requestedUrl` (último `navigate`), `url` final, `title`, `canGoBack`, `canGoForward`, `navigationEvents` acotados (`start`/`commit`/`finish`/`fail`) y `redirects` acotados.

```json
{"id":"10","method":"back","params":{"space":"ID"}}
{"id":"11","method":"forward","params":{"space":"ID"}}
{"id":"12","method":"reload","params":{"space":"ID"}}
{"id":"13","method":"status","params":{"space":"ID"}}
```

Observación y espera:

```json
{"id":"14","method":"snapshot","params":{"space":"ID","scope":"#section","role":"textbox","limit":50,"maxDepth":8,"includeValues":false}}
{"id":"15","method":"wait","params":{"space":"ID","condition":{"kind":"role","role":"textbox","name":"Value"},"timeoutMs":5000}}
{"id":"16","method":"act","params":{"space":"ID","action":{"kind":"fill","text":"hola"},"wait":{"kind":"selector","selector":"#result"},"timeoutMs":5000,"include":{"snapshot":true,"screenshot":true}}}
```

`snapshot` devuelve `derivation:"dom-js"` (no AX nativo), `count`, `total`, `truncated`, `nextCursor`, `revision`, `navigationId` y `nodes`; `ref` es la referencia accionable (`rN`) y `path` la ruta DOM informativa. Cada nodo puede traer `frame` (cadena de iframes, p. ej. `iframe#same`) y `shadow:true` cuando vive en un shadow root abierto. Los valores están omitidos por defecto y los campos sensibles se redactan siempre. `wait` soporta `load`, `domReady`, `selector`, `text`, `role`+`name`, `url` y `all`; `response`/`networkQuiet` devuelven `UNSUPPORTED_CONDITION`. `act` devuelve `action`, `wait`, `status`, `frameGeneration`, `navigationId` y `snapshot`/`screenshot` opcionales; un timeout es `ACT_TIMEOUT`. Su acción `click` acepta `ref`+`revision` o `x`/`y`, y `action.result.target` trae el elemento golpeado.

Refs y acciones por referencia:

```json
{"id":"17","method":"snapshot","params":{"space":"ID","limit":20}}
{"id":"18","method":"click","params":{"space":"ID","ref":"r7","revision":0}}
{"id":"19","method":"select","params":{"space":"ID","ref":"r8","revision":0,"value":"b"}}
{"id":"20","method":"scrollTo","params":{"space":"ID","edge":"bottom"}}
{"id":"21","method":"wheel","params":{"space":"ID","x":400,"y":300,"deltaY":-120}}
{"id":"22","method":"act","params":{"space":"ID","action":{"kind":"click","ref":"r7","revision":0},"wait":{"kind":"text","text":"Saved"},"timeoutMs":5000,"include":{"snapshot":true}}}
```

Una ref sigue valiendo mientras su elemento siga conectado al mismo documento (spec 007); una ref de otra navegación, de un elemento eliminado o reemplazado, desconocida o, con `revision`, de una revisión anterior devuelve `STALE_REFERENCE` y no envía input. Las refs funcionan dentro de iframes same-origin y shadow roots abiertos; un iframe cross-origin no se enumera y un shadow root cerrado no se lee. `select` dispara `input`+`change` (no es el popup nativo). `scrollTo`/`scrollBy` usan Y positivo = abajo y devuelven métricas; `scroll` legado usa rueda con Y positivo = arriba y queda deprecado. `click` acepta `button`/`clickCount`/`modifiers`; existen `mouseMove`, `wheel`, `hover` y `drag`. Touch no está expuesto: CEF tiene `SendTouchEvent`, pero la entrega a eventos DOM táctiles en OSR no está validada.

Perfil: por defecto cada proceso crea un perfil temporal único y lo borra al cerrar. Para conservar datos:

```bash
NAUTAZ_PROFILE=$HOME/.local/share/nautaz-profile ./target/debug/nautaz
./target/debug/nautaz --profile $HOME/.local/share/nautaz-profile
```

`capabilities` devuelve `profileMode` y `profileName` (sin ruta completa). Un segundo proceso con el mismo perfil persistente falla con `PROFILE_BUSY: Profile <ruta> is already in use (pid=...)`; no se elimina un lock stale si el propietario sigue vivo. El lock file `.nautaz-profile.lock` puede quedar tras un cierre limpio, pero el lock OS ya no está tomado y el siguiente proceso lo reutiliza.

Daemon y CLI (Linux/Unix):

```bash
./target/debug/nautaz serve --socket /tmp/nautaz.sock --profile ~/.local/share/nautaz-profile
./target/debug/nautaz cli capabilities --socket /tmp/nautaz.sock
./target/debug/nautaz cli space.create '{"viewport":{"width":1280,"height":800}}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli shutdown --socket /tmp/nautaz.sock
./target/debug/nautaz mcp --socket /tmp/nautaz.sock
```

Sin `--socket`, ambos usan `$XDG_RUNTIME_DIR/nautaz/nautaz.sock` (fallback privado en temp). `serve` conserva los espacios entre llamadas, acepta y lee cada conexión en un listener thread y ejecuta los comandos no-cancel en el hilo UI; `cancel` se responde en el listener y mantiene stdout limpio; `cli` no inicializa CEF ni requiere display y sale 0 solo si `ok:true`. Un socket vivo da `SOCKET_BUSY`; uno stale da `SOCKET_STALE` y debe retirarse explícitamente.

Cancelación prioritaria (F37):
```json
{"id":"24","method":"cancel","params":{"space":"ID","reason":"user stop"}}
{"id":"25","method":"cancel","params":{}}
```
`cancel` es un comando de control, no per-space obligatorio y no está lease-gated. Sin `space` incrementa la generación global; con `space` solo la de ese espacio. Una operación larga captura su generación al empezar y aborta con `CANCELLED` cuando cambia; `plan` usa `PLAN_CANCELLED` dentro de `planError`. La respuesta `cancel` es `{cancelled:true,generation,globalGeneration,space?}`. `wait` devuelve el error con `cancelledAt`; `act` añade `effectsMayHaveApplied`/`actionCompleted`; `plan` añade `completedSteps`/`stoppedAt`/`effectsMayHaveApplied` y no ejecuta pasos posteriores. Una operación posterior captura la generación nueva y funciona normalmente. En el daemon, el listener thread acepta/lee y responde `cancel` sin esperar al hilo UI; `--service` por stdin es best-effort porque no existe un listener separado. El servidor MCP es secuencial y no puede leer `notifications/cancelled` durante un `tools/call`; no reenvía cancelación, usar CLI/protocolo paralelo.

Gherkin nativo (F32):
```bash
./target/debug/nautaz gherkin examples/features/login.feature \
  --socket /tmp/nautaz.sock --base-url http://127.0.0.1:8080 \
  --secret PASSWORD=... --allow-console-error expected-console-error \
  --tags @smoke --tags '~@skip' --json-report report.json --junit report.xml
```
`nautaz gherkin` usa el parser oficial `gherkin` 0.16, no inicializa CEF, no necesita display y conecta al daemon por el mismo socket que `cli`. El runner implementa un subconjunto tipado: espacio limpio, fixture/navegación, fill por nombre accesible, fill de secreto, click de botón/elemento por nombre accesible, type, press, wait de texto/URL, espera local, screenshot y comprobación de errores de consola. Background, Scenario Outline con Examples, reglas, tags y hook Before/AfterScenario (crear/cerrar espacio) están soportados; no hay hooks shell arbitrarios.

`--tags` repetido es AND; comas dentro de un flag son OR; `~@tag` excluye. `--secret NAME=VALUE` y `NAUTAZ_SECRET_<NAME>` cubren secretos; nunca se escriben en stdout, JSON, JUnit ni logs. `--base-url` es necesario para pasos de fixture/rutas relativas; se espera un fixture server local externo. `--json-report` y `--junit` incluyen feature/scenario/step, estado, duración, tags y errores. Salida 0 si todo pasa, 1 si falla un escenario/paso, 2 para error de parseo/configuración. El parser acepta Gherkin completo, pero el runner solo ejecuta este vocabulario finito; un paso desconocido o ambiguo falla con `UNKNOWN_STEP`/`AMBIGUOUS_STEP`. No se inventan pasos ni resultados.

Leases opt-in para varios agentes:

```json
{"id":"1","method":"space.claim","params":{"space":"ID","owner":"agent-a","ttlMs":30000}}
{"id":"2","method":"navigate","params":{"space":"ID","url":"https://example.com","lease":"TOKEN"}}
{"id":"3","method":"space.release","params":{"space":"ID","lease":"TOKEN"}}
```

Sin lease activo los comandos mutadores funcionan como antes. Con lease activo, un mutador sin token da `LEASE_REQUIRED`, uno con token incorrecto `LEASE_MISMATCH` y un segundo claim `LEASE_BUSY`. `status`/`space.list` muestran `leaseOwner`/`leaseExpiresAt` (nunca el token); TTL por defecto 30000 ms, máximo 300000. Lecturas como `status`, `snapshot`, `wait` y `screenshot` no requieren lease.

Planes tipados (F19):

```json
{"id":"1","method":"plan","params":{
  "space":"ID","deadlineMs":15000,"stopOnError":true,
  "variables":{"user":"agent@example.test","base":"http://localhost:3000"},
  "steps":[
    {"op":"navigate","url":"${base}/login"},
    {"op":"wait","condition":{"kind":"role","role":"textbox","name":"Correo"}},
    {"op":"fill","text":"${user}"},
    {"op":"press","key":"Enter"},
    {"op":"wait","condition":{"kind":"url","url":"/welcome"}},
    {"op":"snapshot","limit":50,"as":"page"}
  ]
}}
```

1–64 pasos, `deadlineMs` 1–120000 (default 15000), variables string e interpolación `${name}` de una sola pasada (sin eval). `as` guarda el resultado JSON del paso (máx 64 KiB). El resultado trae `completed`, `stoppedAt` (0-based), `steps[]`, `failedSteps`, `variables` y `planError`; `ok:true` solo indica que el plan se ejecutó, hay que mirar `completed`. `stopOnError:true` corta en el primer fallo; `false` continúa. `act` no es un paso de plan (se evita la recursión); usar las ops equivalentes.

MCP stdio (F17):

```bash
./target/debug/nautaz serve --socket /tmp/nautaz.sock
# En otra terminal; no necesita DISPLAY
./target/debug/nautaz mcp --socket /tmp/nautaz.sock
```

Ejemplo de una llamada (una línea JSON por mensaje):

```json
{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"observe","arguments":{"action":"status","space":"ID"}}}
```

La respuesta es `{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"{...}"}],"isError":false}}`; el cliente debe leer el JSON interno de `text`. El cliente MCP envía JSON-RPC 2.0 por líneas. `initialize` responde con la versión documentada `2025-11-25`, `tools/list` devuelve cinco tools (`workspace`, `observe`, `act`, `run`, `inspect`) y `tools/call` reenvía al daemon. `workspace` crea/lista/cierra/consulta espacios; `observe` cubre snapshot/wait/status/screenshot (incluidos los modos F30 viewport/fullPage/element/clip, cursor y formato PNG); `act` cubre navegación, teclado, ratón y scroll; `run` ejecuta un plan F19; `inspect` expone capabilities/status/eventos de navegación/información de perfil segura y resúmenes de `resources`/`console`/`assets`. `act` reenvía comandos directos cuando la acción necesita `ref`/revisión/botones/modificadores, reutilizando las mismas implementaciones del motor; no hay lógica de acción duplicada. Los errores del daemon se devuelven como `isError:true` dentro del resultado MCP, no como un fallo de framing. El servidor MCP es secuencial: mientras un `tools/call` está bloqueado no puede leer un `notifications/cancelled`; no reenvía cancelación y la cancelación real se hace con `nautaz cli cancel` desde otro proceso. No hay streaming ni CDP/eval.

### Actualización S2 Slice H (Linux, 2026-10-21)

- F17 `nautaz mcp [--socket PATH]`: servidor MCP JSON-RPC 2.0 por stdin/stdout que reenvía al daemon `serve` por el socket Unix. No inicializa CEF ni necesita `DISPLAY`; el proceso solo escribe respuestas JSON-RPC en stdout y logs a stderr.
- `initialize` responde `protocolVersion: "2025-11-25"`, `capabilities.tools.listChanged: false` y `serverInfo` (`nautaz`, versión del crate). `notifications/initialized` y `notifications/cancelled` no responden; el servidor sigue aceptando peticiones. `ping` devuelve `{}`. Métodos desconocidos → `-32601`; parámetros inválidos o tool desconocida → `-32602`; JSON malformado → `-32700`.
- `tools/list` expone exactamente cinco tools con JSON Schema finito y `additionalProperties:false`: `workspace` (create/list/close/status), `observe` (snapshot/wait/status/screenshot con F30), `act` (click/type/fill/clear/press/select/hover/drag/mouseMove/wheel/scroll/scrollTo/scrollBy/navigate/back/forward/reload), `run` (plan tipado) e `inspect` (capabilities/status/navigation/profile-safe/resources-summary/console/assets). No hay CDP, eval ni JS arbitrario.
- `tools/call` reutiliza el cliente/socket de `src/cli.rs` y devuelve `content:[{type:"text",text:"<json>"}]`; los errores del daemon (`NO_TARGET`, `LEASE_*`, etc.) vuelven con `isError:true` y el código en el texto. Cada llamada abre una conexión al daemon (una petición por conexión) y conserva el id de la petición MCP. El servidor MCP es secuencial: no puede procesar `notifications/cancelled` mientras un `tools/call` está en vuelo; no hay forward de cancelación. Usar `nautaz cli cancel` desde otro proceso; un notification recibido en reposo es no-op.
- `cargo test --locked`: **58 pruebas aprobadas en Slice H**. `examples/e2e_s2_mcp.py`: **33/33** con CEF real en Xephyr `:9` y `nautaz mcp` sin `DISPLAY` (initialize, tools/list, workspace, act navigate/click/fill/press, observe wait/snapshot/status/screenshot, run, inspect status/navigation/capabilities/profile/resources/console/assets, error, cancelación y shutdown). `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F26/F28 (red/consola), F29 (responsive), F30 (capturas avanzadas), F55 y touch OSR. S2 sigue en ejecución.

### Actualización S2 Slice I (Linux, 2026-10-21)

- F30 `screenshot` conserva `viewport` como modo por defecto y añade `fullPage`, `element` y `clip`. `min_generation` (y el alias `minGeneration`) solo se acepta en `viewport`; los demás modos lo rechazan con `INVALID_ARGUMENT`. `cursor` es `false` por defecto; si es `true` se compone la flecha del agente (color de acción `CANAL` y borde `SAL`, sin etiqueta) en el punto actual y se devuelve `cursorIncluded:true` cuando algún píxel entró en la imagen.
- `element` requiere `ref` accionable F22 y `revision` opcional; hace `scrollIntoView`, espera un frame fresco si cambió el scroll y recorta el rect exacto. Si el rect no cabe en el viewport devuelve `CAPTURE_ELEMENT_CLIPPED` con rect y viewport (no recorta en silencio); un rect vacío devuelve `CAPTURE_ELEMENT_EMPTY`.
- `clip` recorta el último frame de viewport; coordenadas negativas o tamaño cero dan `INVALID_CAPTURE_CLIP` y un rect fuera del frame da `CAPTURE_CLIP_OUT_OF_BOUNDS`. `fullPage` lee métricas por JS, hace tiles con scroll, espera un frame pintado por tile, cose en un PNG, restaura el scroll original y devuelve `scrollRestored`, `truncated:false`, `tileCount` y el `frameGeneration` del último tile. `element` deja la página desplazada al elemento.
- Límites: 8192 px por lado y 16 777 216 píxeles totales; al excederlos se devuelve `CAPTURE_TOO_LARGE` con las dimensiones calculadas antes de asignar el canvas. `format` solo acepta `png`; `jpeg`/`webp` (y cualquier otro) devuelven `UNSUPPORTED_FORMAT`. Los PNG siguen en `NAUTAZ_ARTIFACTS` o `artifacts/`.
- `cargo test --locked`: **63 pruebas aprobadas**. `examples/e2e_s2_capture.py`: **13/13** en Xephyr `:9` (viewport legacy, cursor false/true, clip, element por ref, stale ref, fullPage con dimensiones 1000x2200, restauración de scroll, contenido del target, `CAPTURE_TOO_LARGE`, jpeg rechazado y clip inválido). `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Límites de fullPage: páginas con `position:fixed`/`sticky` pueden repetir el elemento en cada tile; contenido lazy que aparece al hacer scroll puede quedar incompleto o repetido; no se promete una captura idéntica a un render único del documento. El modo element no tilea: si el elemento excede el viewport devuelve un error preciso. La captura sigue siendo síncrona y no hay video ni exportación de secretos.
- Pendientes: F26/F28 (red/consola), F29 (responsive), F55 y touch OSR. S2 sigue en ejecución.

### Actualización S2 Slice J (Linux, 2026-10-21)

- F26 `resources`: inventario por espacio de peticiones observadas con `RequestHandler::resource_request_handler` y `ResourceRequestHandler` (`on_resource_redirect`, `on_resource_response`, `on_resource_load_complete`). Registra id CEF, URL redactada, método, tipo CEF, MIME, status, error, initiator, inicio monotónico, duración, bytes recibidos, `cache-control`/`expires`/`age`, redirects (máx. 16) y pista main-frame. Buffer de 2000 con `dropped`. No guarda cuerpos, cookies ni cabeceras arbitrarias.
- Filtros `resources`: `since` (timestamp monotónico), `cursor` (offset), `limit` 1–500, `type` (tipo CEF), `status`, `urlContains`, `summaryOnly`; respuesta con `records`/`summary`, `count`, `total`, `uniqueUrls`, `dropped`, `nextCursor`, `truncated`. Summary por tipo, MIME, clase de status, errores, bytes y duración.
- F27 `assets`: probe DOM que devuelve `inlineScripts` (count, bytes y tipos classic/module/importmap), `inlineStyles` (count/bytes), `stylesheetLinks`, `inlineCssImports` y `totalInlineBytes`; nunca vuelca el código inline.
- F28 `console`: mensajes de `DisplayHandler::on_console_message` (excluye probes internos), buffer de 500 con `dropped`, nivel/fuente/línea/mensaje truncado a 2000 bytes, filtros `level`/`since`/`limit` y `clear` (sin lease; no es mutación de página). `console.error` se captura; los secretos obvios se redactan.
- Redacción: valores de query sensibles (`token`, `key`, `password`, `secret`, `auth`, `email`, `session`, `code`, `cookie`), Bearer tokens y `password=`/`token:` en consola. No se guardan bodies/cookies. Las URLs/valores largos están acotados.
- Límites CEF observados: `on_resource_load_complete` no llegó para varios XHR/fetch en esta build (quedan `completed:false`, sin bytes/duración); `on_resource_redirect` está cableado pero no entregó filas para los redirects del fixture; los errores JS no capturados por `console.error` pueden llegar o no según la build (en la última corrida sí llegó `uncaught-boom`). Se documenta la cobertura variable; no se inventan datos.
- `cargo test --locked`: **69 pruebas aprobadas**. `examples/e2e_s2_observability.py`: **16/16** en Xephyr `:9` (CSS/JS/imagen/fetch/404/inline, summary/unique/filtros/paginación, redacción, cabeceras, consola y assets). `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F24 (iframes/OOPIF/shadow DOM), F29 (responsive), F31 (grabación), F35 (downloads/uploads), F36 (dialogs/popups), F38 (replay), touch OSR, paridad Windows/macOS y gates/benchmarks. F26/F28 tienen cobertura de inventario CEF, no timing DevTools completo.

### Actualización S2 Slice K (Linux, 2026-10-21)

- F29 `emulation` por espacio: `dpr` (0.5–4.0), `userAgent`, `acceptLanguage`, `timezone`, `colorScheme` (`light`/`dark`), `reducedMotion` (`reduce`/`no-preference`) y `touch` (bool), más `reset`. Requiere lease cuando hay lease activo, igual que otras mutaciones de espacio.
- Aplicación con DevTools/CEF (`Emulation.setDeviceMetricsOverride`, `setUserAgentOverride`, `setLocaleOverride`, `setTimezoneOverride`, `setEmulatedMedia`, `setTouchEmulationEnabled` y `Network.setExtraHTTPHeaders` cuando solo se emula idioma). Las operaciones se asientan durante ~100 ms y persisten en navegación; se verifican `navigator.userAgent`, `navigator.language`, `Intl.DateTimeFormat`, `matchMedia`, `ontouchstart`, `devicePixelRatio`/dimensiones y headers reales.
- `status` incluye `emulation` con los valores aplicados; `capabilities` incluye `emulation.supported`. `reset:true` limpia los overrides; no se acepta junto a campos. Errores tipados: `INVALID_EMULATION` para valores/reset inválidos y `UNSUPPORTED_EMULATION` si CEF rechaza un método DevTools.
- `cargo test --locked`: **72 pruebas aprobadas**. `examples/e2e_s2_emulation.py`: **17/17** en Xephyr `:9` (UA/header, navegador/idioma, timezone, dark/reduced, touch, DPR 2 con viewport 800x600, cursor, caps, aislamiento por espacio, persistencia, reset y error tipado). Todos los campos solicitados quedaron soportados en esta build Linux/CEF; no hay campos parciales declarados en la evidencia.
- `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; observability 16/16; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Pendientes: F24 (iframes/OOPIF/shadow DOM), F31 (grabación), F35 (downloads/uploads), F36 (dialogs/popups), F38 (replay), touch OSR, paridad Windows/macOS y gates/benchmarks.

### Actualización S2 Slice L (Linux, 2026-10-21)

- F55 `consent` es opt-in por comando; por defecto no hay detección, aceptación, ocultación ni clic automático de banners. Cada llamada exige `action` (`reject`/`accept`) y exactamente un target: `ref` F22 (+`revision` opcional), `selector` o `text` visible exacto. `accept` exige `acceptMarketing:true`; si falta devuelve `CONSENT_MARKETING_NOT_CONFIRMED` sin tocar la página.
- El target debe ser un `button`, un `a[href]` o `[role=button]` visible y habilitado. Selector/text ambiguos o no accionables devuelven `INVALID_CONSENT_TARGET`; ausentes, `CONSENT_TARGET_NOT_FOUND`. El clic se hace con `element.click()` DOM, sin coordenadas.
- `status` expone `consentEvents` (máx. 32; `consentEventsDropped`) con timestamp monotónico, action, target, URL, navigationId y result. La política es por espacio y el comando está lease-gated.
- `cargo test --locked`: **75 pruebas en el corte de Slice L; 78 con Slice M**. `examples/e2e_s2_consent.py`: **12/12** en Xephyr `:9` (default off, reject, accept sin/con marketing, selector/text/ref, solución de no accionables, ambigüedad/ausencia, lease y buffer). `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; observability 16/16; emulation 17/17; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Límites: no hay MCP tool de consentimiento (usar CLI/protocolo directo); no se acepta marketing sin confirmación explícita; no se oculta nada sin comando; el target debe ser DOM accionable y visible, no AX nativo.
- Pendientes: F24 (iframes/OOPIF/shadow DOM), F31 (grabación), F35 (downloads/uploads), F36 (dialogs/popups), F38 (replay), touch OSR, paridad Windows/macOS y gates/benchmarks.

### Actualización S2 Slice M (Linux, 2026-10-21)

- F33 `metrics` por espacio: `scope` `page`/`resources`/`all`, `limit` 1–500 para entradas de recursos y `since` por `startTime`. La respuesta distingue `lab:true` de `fieldData:false` y no consulta red externa ni CrUX.
- Navegación desde `PerformanceNavigationTiming` (TTFB, DOMContentLoaded, load, transfer/encoded/decoded, protocolo y tipo); paint desde `PerformancePaintTiming`; LCP/CLS desde `PerformanceObserver` con `buffered:true`. Si no hay entrada/observación, el metric queda inválido con motivo; `cls:0` solo es válido si el observador reportó.
- `inp` se publica como no disponible con `reason:"no interaction"`; no se ejecuta ninguna interacción en la prueba ni se fabrica un valor. `performance.memory` se marca como Chrome-only y solo aparece si existe.
- Recursos: summary F26 + `PerformanceResourceTiming` acotado; los nombres se redactan. `scope:page` omite recursos, `scope:resources` devuelve solo recursos, y `truncated`/`total`/`limit` hacen visible el recorte.
- `cargo test --locked`: **78 pruebas en el corte de Slice M; 83 con Slice N**. `examples/e2e_s2_metrics.py`: **21/21** en Xephyr `:9` (fixture CSS/JS retardado/fetch, sin interacción; navegación, FCP/LCP/CLS, INP, entorno, heap, recursos, límites, scope, `since`, redacción y errores tipados). `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; observability 16/16; emulation 17/17; consent 12/12; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Límites: las métricas son de laboratorio y de la página actual; no son CWV de campo ni sustituyen CrUX. INP no está implementado (siempre no disponible). LCP/CLS dependen de que el observador buffered de esta build entregue entradas; si no, se reporta inválido. El timing de recursos es del API de Performance, no del buffer CEF; puede no coincidir con `resources` ni incluir peticiones fuera del documento. `inspect` MCP reenvía `metrics`, pero no hay tool MCP dedicada.

### Actualización S2 Slice N (Linux, 2026-10-21)

- F34 `crux` por URL u origen público: `url` xor `origin`, `formFactor` PHONE/DESKTOP/TABLET, `metrics` opcional acotado y `allowInternal` opt-in. No es per-space; no se mezcla con las métricas locales y declara `fieldData:true`/`source:"crux"`.
- Guard de privacidad: se rechazan localhost, loopback, IPv4/IPv6 privadas/link-local, `.local` y esquemas no HTTP(S) con `CRUX_INTERNAL_URL`; `allowInternal:true` permite la excepción y documenta que la URL puede enviarse a Google. Las query strings de la URL de consulta pueden enviarse; no se envían cookies ni cabeceras de la página.
- Clave y endpoint: solo `NAUTAZ_CRUX_API_KEY`; cabecera `X-Goog-Api-Key`; nunca en resultado, body ni logs. Endpoint por defecto de Google; `NAUTAZ_CRUX_URL` solo para mock local. Cliente `ureq` 3.4.2 (rustls+json), timeout 10 s, respuesta limitada a 256 KiB, sin curl ni shell-out.
- Respuesta: `collectionPeriod`, `record.metrics` con percentiles/histogram/fractions normalizados y acotados, `urlNormalizationDetails` si existe, `cached`. Caché en memoria TTL 1 h/capacidad 64, sin disco. Errores `CRUX_NO_API_KEY`/`CRUX_NO_DATA`/`CRUX_QUOTA`/`CRUX_UNAVAILABLE`/`CRUX_INVALID_RESPONSE`/`CRUX_INTERNAL_URL`.
- `cargo test --locked`: **83 pruebas aprobadas** (80 core + 3 theme). `examples/e2e_s2_crux.py`: **15/15** con mock local y key dummy (success URL/origin, header, body, cache, internal guard/allow, no-data, quota, unavailable, malformed, no key); ninguna llamada a Google. `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; observability 16/16; emulation 17/17; consent 12/12; metrics 21/21; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Límites: CrUX es dato de campo agregado por Google, no una medición de la sesión local; no hay period/collectionPeriod selector propio ni tool MCP. La caché se pierde al cerrar el proceso y no se comparte entre procesos. El guard es por hostname/IP literal, no resuelve DNS; un hostname público que resuelva a una IP privada no se detecta. La consulta es secuencial en el protocolo aunque el HTTP corre en worker y el message loop de CEF sigue bombeando.

### Actualización S2 Slice O (Linux, 2026-10-21)

- F37 `cancel` prioritario: listener thread separado del hilo CEF acepta y lee conexiones; los comandos no-cancel se encolan al UI, `cancel` se responde directamente con `{cancelled:true,generation,globalGeneration,space?}`. Generaciones por espacio/global; cada operación captura token, no hay booleano pegajoso y una operación posterior funciona.
- Integración: `wait` (incluido `all`), espera/frame fresco de `act` y `plan` entre pasos y en waits comprueban la generación; el probe de waits usa timeout de 300 ms y el aborto medido quedó en ~0.05 s (wait), ~0.09 s (plan) y ~0.10 s (act) desde `cancel`. `cancel` no requiere lease.
- Semántica parcial: `wait` devuelve `CANCELLED` con `cancelledAt`; `act` devuelve `CANCELLED` con `effectsMayHaveApplied`/`actionCompleted` cuando el clic pudo aplicarse; `plan` devuelve `ok:true` de transporte, `cancelled:true`, `completedSteps`, `stoppedAt`, `effectsMayHaveApplied` y `planError.code:"PLAN_CANCELLED"`, sin ejecutar pasos posteriores. El efecto del clic se verificó en la página después de cancelar.
- `cargo test --locked`: **87 pruebas aprobadas** (84 core + 3 theme). `examples/e2e_s2_cancel.py`: **13/13** con dos clientes CLI y Xephyr `:9` (cancel prompt, wait/act/plan, lease, no sticky y shutdown). `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; observability 16/16; emulation 17/17; consent 12/12; metrics 21/21; crux 15/15; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Límites: `--service` stdin no tiene listener separado; un `cancel` enviado por ese canal espera detrás del comando UI y es best-effort. MCP no reenvía `notifications/cancelled` porque su loop es secuencial; usar `nautaz cli cancel` desde otro proceso. Un `cancel` es cooperativo en los puntos de comprobación; no interrumpe una syscall/probe que ya esté dentro del límite de 300 ms. El protocolo sigue siendo secuencial para comandos no-cancel.

### Actualización S2 Slice P (Linux, 2026-10-21)

- F32 `nautaz gherkin <feature-file>`: subcomando nativo que conecta al daemon por el socket existente, sin CEF/display. Parser oficial `gherkin` 0.16.0; pasos tipados en español con alias inglés, secretos por flag/env, `--base-url`, tags, Background, Scenario Outline/Examples, reglas y hooks Before/AfterScenario (espacio limpio/cierre).
- Vocabulario ejecutado: espacio limpio, fixture/navegación, fill por nombre accesible con ref/revisión, fill secreto, click de botón/elemento por nombre accesible, type, press, wait de texto/URL, espera local, screenshot y comprobación de console errors con allowlist. Elemento ausente/ambiguo falla de forma precisa; no se usan coordenadas.
- Informes: stdout humano; `--json-report` con feature/scenario/step, estado, duración, tags y errores; `--junit` XML con testsuite/testcase, tags, system-out y failure escapado. Exit 0/1/2. Secretos redactados en salida y reports; nunca en logs.
- `cargo test --locked`: **91 pruebas aprobadas** (88 core + 3 theme). `examples/e2e_s2_gherkin.py`: **14/14** con fixture local, daemon/Xephyr, feature español con Background/Outline/secreto, reportes y fallo/parseo; `e2e_s2.py` 153/153; profiles 21/21; cli 30/30; plan 12/12; mcp 33/33; capture 13/13; observability 16/16; emulation 17/17; consent 12/12; metrics 21/21; crux 15/15; cancel 13/13; `smoke.py` OK; `e2e_s1.py` 26/26 con puntero X parkeado.
- Límites: el parser oficial soporta Gherkin completo, pero el runner solo ejecuta el vocabulario listado; no hay shell hooks ni pasos arbitrarios. `--tags` es un subconjunto: AND entre flags, OR por comas, `~@tag` excluye. Las rutas de screenshots van a artifacts y no se incluyen como detalle en JSON/JUnit. La conexión es una petición por paso al daemon; no hay streaming.

## E2E sin interrumpir

Los E2E usan `--service` y no abren ventana. Ejecutarlos sobre el display actual, sin `--xephyr`:

```bash
export DISPLAY=${DISPLAY:-:1}
python3 examples/e2e_s2.py $PWD/target/debug/nautaz
python3 examples/e2e_s2_cancel.py $PWD/target/debug/nautaz
```

No usar `--xephyr` en tests automáticos: Xephyr abre una ventana negra visible y puede robar foco/cursor. Xephyr queda reservado a inspección visual manual. Para aislamiento sin ventana, usar Xvfb si está instalado.

## Smoke real preparado

```bash
python3 examples/smoke.py /ruta/absoluta/nautaz
python3 examples/smoke.py /ruta/absoluta/nautaz --desktop
```

El script levanta un fixture local y mantiene un único proceso de navegador. Revisa lifecycle, creación/cierre y PNG; el efecto del input se confirma por callback de la página, no por píxeles. Ver S1 para el resto del gate.

Prueba de teclado S2 (Slice A):

```bash
export LD_LIBRARY_PATH=$PWD/target/debug
python3 examples/e2e_s2.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_profiles.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_cli.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_plan.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_mcp.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_capture.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_observability.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_emulation.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_consent.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_metrics.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_crux.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_cancel.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_gherkin.py $PWD/target/debug/nautaz --xephyr :9
python3 examples/e2e_s2_dialogs.py $PWD/target/debug/nautaz   # solo display existente, sin --xephyr
python3 examples/e2e_s2_files.py $PWD/target/debug/nautaz     # solo display existente, sin --xephyr
python3 examples/e2e_s2_frames.py $PWD/target/debug/nautaz    # solo display existente, sin --xephyr
python3 examples/e2e_s2_evidence.py $PWD/target/debug/nautaz  # solo display existente, sin --xephyr
python3 examples/e2e_s2_touch.py $PWD/target/debug/nautaz     # F23 touch OSR; solo display existente, sin --xephyr
python3 examples/e2e_s2_recording.py $PWD/target/debug/nautaz # requiere --features cef-engine,recording y ffprobe; sin --xephyr
```

Levanta un fixture local (formularios, `/one`, `/two`, `/redirect`, `/nested`, `/delayed`, `/act`, `/controls`), usa un proceso `--service` y verifica teclado, navegación, target/foco, refs/revisión, snapshot/redacción/paginación, select/hover/drag, scroll, ratón completo, esperas y `act`: **171 comprobaciones**. `--xephyr` arranca un X privado y lo cierra al terminar; también acepta `--display` para usar uno existente. El directorio de sesión, logs y PID quedan bajo `/tmp/nautaz-e2e-s2-<pid>` y se eliminan si la prueba pasa. `examples/e2e_s2_profiles.py` añade **21 comprobaciones** de perfiles (dos instancias temporales aisladas, persistente, `PROFILE_BUSY`, lock stale, limpieza y `NAUTAZ_PROFILE`). `examples/e2e_s2_cli.py` añade **30 comprobaciones** de daemon/CLI/leases (socket 0600/padre 0700, CLI sin display, reutilización de espacio, `LEASE_*`, socket vivo/stale, shutdown y limpieza). `examples/e2e_s2_plan.py` añade **12 comprobaciones** de planes (variables, `as`, stop/continue, `PLAN_TIMEOUT`, lease y 65 pasos). `examples/e2e_s2_mcp.py` añade **33 comprobaciones** de MCP stdio (initialize, cinco tools, workspace, act, observe, run, inspect, errores, cancelación y shutdown con `DISPLAY` ausente). `examples/e2e_s2_capture.py` añade **13 comprobaciones** de capturas (viewport legacy, cursor, clip, element, stale ref, fullPage con contenido y restauración, bounds y formato). `examples/e2e_s2_observability.py` añade **16 comprobaciones** de recursos/consola/assets (red, tipos, 404, caché, filtros, paginación, redacción, consola y límites). `examples/e2e_s2_emulation.py` añade **17 comprobaciones** de emulación (UA/header, idioma, timezone, dark/reduced, touch, DPR, cursor, capabilities, aislamiento y reset). `examples/e2e_s2_consent.py` añade **12 comprobaciones** de consentimiento (default off, reject/accept, marketing, targets y límites). `examples/e2e_s2_metrics.py` añade **21 comprobaciones** de métricas locales (navegación/paint/LCP/CLS, INP no disponible, entorno, heap Chrome-only, recursos, límites, scope, `since` y redacción). `examples/e2e_s2_crux.py` añade **15 comprobaciones** de CrUX (URL/origen, body, cabecera, caché, guard interno/allow, no-data, quota, unavailable, malformed y falta de key) contra un mock local, sin llamada real. `examples/e2e_s2_cancel.py` añade **13 comprobaciones** de cancelación con dos clientes CLI (respuesta prompt, wait/act/plan abortados, semántica parcial, lease, generación no pegajosa y shutdown). `examples/e2e_s2_gherkin.py` añade **14 comprobaciones** del runner Gherkin (feature español con Background/Outline/secreto, reports JSON/JUnit, tags, screenshot, allowlist de consola, fallo y parseo).

## Diseño del código

- `crates/nautaz-protocol/`: contrato JSON (53 comandos), `StatusView`, validación, límites, snapshot/wait/act/plan, buffers acotados, captura pura, emulación, métricas, consentimiento y modelo CrUX. Sin CEF, sin `ureq`, sin `gherkin`.
- `crates/nautaz-runtime/`: puerto `BrowserEngine`, daemon y transporte (Unix + stdin), espacios y leases (`spaces`), cancelación, perfiles, CrUX (feature `crux`) y modo diagnóstico. Sin CEF ni UI.
- `crates/nautaz-theme/`: tokens semánticos Nautaz (claro/oscuro), paleta documentada y contraste WCAG; compartido por CEF y desktop.
- `crates/nautaz-interfaces/`: CLI, cliente del socket, MCP stdio y runner Gherkin; features `mcp`/`gherkin`.
- `crates/nautaz-cef/`: CEF, callbacks de carga/render/cierre, políticas, input, PNG, cancelación cooperativa e implementación de `BrowserEngine`.
- `crates/nautaz-desktop/`: marco Nautaz en egui/wgpu: Manrope, símbolo Paso, workspace de observación (spec 012: cabecera, lista lateral, paneles compactos con favicon y seguridad, divisores; spec 014: pestañas SEO/Rendimiento y panel de preferencias) y cursor propio por espacio.
- `src/lib.rs`: fachada del crate raíz; reexporta `nautaz-protocol`, `nautaz-runtime`, `nautaz-theme` y `nautaz-interfaces`. Las pruebas raíz viven en `src/tests.rs`.
- `src/main.rs`: punto de entrada; composición, selección de features y modo diagnóstico.
- `examples/`: clientes Python (`smoke.py`, `e2e_s1.py`, `e2e_s2.py`, `e2e_s2_profiles.py`, `e2e_s2_cli.py`, `e2e_s2_plan.py`, `e2e_s2_mcp.py`, `e2e_s2_capture.py`, `e2e_s2_observability.py`, `e2e_s2_emulation.py`, `e2e_s2_consent.py`, `e2e_s2_metrics.py`, `e2e_s2_crux.py`, `e2e_s2_cancel.py`, `e2e_s2_gherkin.py`) y features de ejemplo en `examples/features/`, driver persistente (`session_driver.py` + `send.sh`) e instrucciones operativas para agentes.
- `skills/nautaz-browser/`: skill distribuible para controlar Nautaz desde un agente (Claude Code u otros): `SKILL.md`, referencia de los 53 comandos (con una receta de diagnóstico `console` → `resources` → `activity` → `meta` → `metrics`), MCP, CLI/daemon, Gherkin ES/EN, testing, errores y recetas; `scripts/check_examples.py` valida todos los ejemplos contra el protocolo. Instalación en `skills/nautaz-browser/README.md`. `.agents/skills/nautaz-browser` enlaza aquí.
- `.agents/skills/nautaz-brand/SKILL.md`: reglas de marca, naming, tokens y checklist para agentes.
- `.agents/skills/nautaz-specs/SKILL.md`: reglas de specs, numeración, carpetas de estado y TDD obligatorio.
- `docs/operacion-y-evidencia.md`: documentación operativa y evidencia de S1 (no es una spec).
- `specs/`: specs activas; `specs/done/` cerradas; `specs/backlog/` pendientes o ideas. Índice en `specs/README.md`.
- `.github/workflows/ci.yml`: tests core por SO y chequeo de tipos CEF Linux; no afirma E2E nativo.

## Limitaciones a resolver primero

`type` inserta texto en el foco y rechaza controles; `fill` reemplaza el campo enfocado y `clear` lo vacía; `press` envía teclas con nombre y acordes. `click`/`type`/`fill`/`clear` devuelven target y foco reales, `status` expone `navigationId`, URL final, título y eventos, y `snapshot`/`wait`/`act` cubren observación, esperas y acción+observación. `ref` es una referencia accionable (`rN`) ligada al elemento y su documento (`revision` opcional = modo estricto); `path` es la ruta DOM informativa. Select/hover/drag y ratón completo están implementados; `act` `click` acepta `ref`+`revision` o coordenadas, mientras `type`/`fill`/`press`/`clear` siguen usando el foco. El snapshot es DOM/JS, no AX nativo: recorre iframes same-origin y shadow roots abiertos; los frames cross-origin/OOPIF se incluyen solo con `crossOriginFrames:true` (probe propio por frame, emparejado heurístico con su `<iframe>`, geometría sin recortes/transformaciones; `screenshot` element y `consent` rechazan refs de frame con `UNSUPPORTED_FRAME`); no lee shadow roots cerrados y no incluye zoom/DPR. `fullPage` está implementado por tiles y no promete identidad con un render único; fixed/sticky/lazy-load pueden repetir u omitir contenido. El modo element no tilea: falla con `CAPTURE_ELEMENT_CLIPPED` si el elemento no cabe. `resources` no guarda bodies/cookies y redacta query; `console` trunca a 2000 bytes y `assets` solo devuelve conteos. Touch no se expone: CEF tiene `SendTouchEvent`, pero la entrega a eventos DOM táctiles en OSR no está validada. `resources` es un inventario CEF, no DevTools: en esta build varios XHR/fetch no reciben `on_resource_load_complete` (sin bytes/duración), y los redirects del fixture no entregaron `on_resource_redirect`; los errores JS no capturados pueden no llegar por `on_console_message` (en la última corrida sí llegó uno). `response`/`networkQuiet` siguen sin implementarse como condiciones de `wait`. La geometría/foco/snapshot se obtienen con un probe JS de página, no con la API DOM de CEF (render-process only); si el probe no puede ejecutarse (documento no listo o `console` interceptado) se devuelve `PROBE_FAILED` en vez de inventar datos. Los popups nativos están bloqueados y las superficies OSR (por ejemplo selects) no están compuestas: `select` es un evento DOM, no el popup nativo. El `scroll` legado mantiene Y positivo = arriba y está deprecado; usar `scrollTo`/`scrollBy` (Y positivo = abajo). CEF puede cuantizar la rueda (por ejemplo -120 → -100) y descartar `deltaX` si no hay overflow horizontal; la respuesta refleja lo solicitado, el evento DOM lo entregado. La emulación F29 usa DevTools porque esta build de CEF no expone `SetDeviceScaleFactor` en BrowserHost; DPR se aplica como override de métricas y requiere un pequeño asentamiento antes de navegar. Todos los campos solicitados funcionaron en esta build Linux/CEF, pero una build sin DevTools devolvería `UNSUPPORTED_EMULATION` en vez de simular. La emulación no está expuesta como tool MCP. `consent` tampoco tiene tool MCP: es un comando directo, no hay auto-detección y `accept` siempre exige `acceptMarketing:true`. Los perfiles temporales se limpian en cierre limpio y con SIGTERM/SIGINT/SIGHUP; un proceso matado con SIGKILL puede dejar su directorio temporal (no se borran directorios ajenos al arrancar). El lock de perfil es un lock OS con PID en `.nautaz-profile.lock`: un fichero residual no bloquea, un propietario vivo sí. El daemon `serve` es Unix/Linux primero (Windows/macOS devuelven gate), usa un listener thread para aceptar/leer conexiones y no usa TCP; `cli` necesita el socket correcto y un daemon vivo. Un socket stale se informa y no se borra automáticamente. Los leases son opt-in y no sustituyen aislamiento de proceso ni autenticación: el token solo lo ve el claimer y no debe registrarse. Los planes no tienen ramas, bucles ni `act` como paso; el cliente debe mirar `completed`/`planError` y `ok:true` solo confirma que el plan se ejecutó. No hay reintentos ocultos de mutaciones. Las variables son string, no se expanden recursivamente y `as` está limitado a 64 KiB. El servidor MCP es secuencial, sin streaming; requiere un daemon vivo y una petición por conexión. No procesa `notifications/cancelled` mientras un `tools/call` está en vuelo; no reenvía cancelación (usar `nautaz cli cancel`). Los errores del daemon viajan como `isError:true`, no como errores JSON-RPC. No hay CDP ni eval. El pump periódico y PNG síncrono no son la estrategia de rendimiento final.

Errores y comportamiento añadidos por los gates S2: `TARGET_OBSCURED` (clic/hover/drag por ref cuyo punto lo tapa otro elemento; `details.obscuredBy` trae ref/role/name/path y no se envía input), `RENDERER_CRASHED` (renderer muerto: `phase:"crashed"`, fallo inmediato de probes/`wait`/`press`; `navigate`/`reload` recuperan) y `actionApplied:true` en errores de `act` posteriores a enviar la acción. `act` sin `wait` devuelve `wait.stable` (`false` si se aceptó el frame por el límite de asentamiento de 1 s). Los targets de `type`/`fill` marcan `sensitive:true` en campos sensibles; ese texto y las variables de `plan` con nombre sensible se redactan por valor en toda salida. `cancel` no libera el lease: es un canal sin autenticar y liberar el lease permitiría a cualquier cliente quitárselo al dueño; el dueño libera con `space.release` justo después del `CANCELLED`.

S2 está cerrada (spec [003](../specs/done/003-control-e2e-observabilidad.md) en `done/`): F16–F38 y F49–F55 implementados y los gates S2 pasan. Para continuar: ejecución real en Windows/macOS y `source-build` de libvpx en CI (spec 004); las refs estables ante mutaciones (G1/E2) quedaron cerradas en la spec 007. El slice Linux de la spec 004 (headless nativo sin DISPLAY/Xvfb, servicio, recuperación, retención y perf) está verificado; Bootstrap Windows/macOS puede adelantarse. Mantener las decisiones de arquitectura y publicar resultados de medición antes de afirmar mejoras sobre otros productos.

## Licencia del proyecto

Código original entregado como proyecto privado (`publish=false`), sin imponer una licencia open source. El propietario debe definir términos de venta. Las dependencias y binarios de terceros conservan sus propias licencias y notices; ver ADR-11. No se incluyen binaries de Chromium ni copias de código de ego-lite en este paquete.
