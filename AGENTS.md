# AGENTS.md

Nautaz Browser: navegador integrado para coding agents. Host en Rust, Chromium vía CEF, mosaico nativo con egui/wgpu. Etapa actual: S1 y S2 cerradas en Linux; S3 (spec 004) en curso con el slice Linux verificado: headless nativo, servicio, recuperación, retención y perf (S2: spec 003 en `done/`; `act` por ref, iframes same-origin y cross-origin/OOPIF, shadow DOM abierto, dialogs/popups, descargas/uploads, replay de evidencia, grabación WebM, touch OSR y gates S2 en verde); sigue S3/plataformas (004); refs estables ante mutaciones (007) cerrada. Empezar por `README.md`; separa lo implementado de lo pendiente.

Ramas: el desarrollo va en `develop` (push a `develop` no ejecuta CI); solo un PR `develop`→`main` valida y empaqueta, y al fusionarlo se publica el release (`docs/release-linux.md`, "Flujo de ramas y releases"). Build local para probar: `scripts/build-local-linux.sh`.

## Mapa del código

- `crates/nautaz-protocol/src/`: contrato JSON (49 comandos), `StatusView`, validación, límites, snapshot/wait/act/plan, validez de refs (`refs.rs`, spec 007), buffers acotados, captura pura, emulación, métricas, consentimiento, timeline de evidencia F38, modelo de grabación F31 y modelo CrUX puro. Sin CEF, sin `ureq`, sin `gherkin`.
- `crates/nautaz-runtime/src/`: puerto `BrowserEngine`, daemon y transporte (Unix socket, Named Pipe Windows, stdin), espacios y leases (`spaces.rs`), cancelación por generaciones, perfiles, cliente CrUX (feature `crux`), modo diagnóstico y logging (`NAUTAZ_LOG`); spec 004: `display.rs` (modo headless/display), `retention.rs` (cuotas y poda), `host.rs` (`HostEngine`: cuotas + `capabilities.display`) y `signals.rs` (SIGTERM ordenado). Sin CEF, Gherkin ni UI.
- `crates/nautaz-theme/src/`: tokens semánticos de marca, paleta documentada y contraste WCAG; compartido por el overlay CEF y la UI.
- `crates/nautaz-interfaces/src/`: CLI (`cli`), cliente del socket (`client`), MCP stdio (`mcp`) y runner Gherkin (`gherkin_runner`); features `mcp`/`gherkin`.
- `crates/nautaz-cef/src/`: motor CEF (`engine.rs` + `bootstrap.rs`), callbacks, probes, input, captura, DevTools e implementación de `BrowserEngine`. Solo con `cef-engine`. `recording.rs`: grabación F31 (worker libvpx/libwebm), activa solo con la feature `recording`.
- `crates/nautaz-update/src/`: F46 (spec 004) actualizaciones firmadas sin red: manifiesto `nautaz.update/v1` firmado con ed25519, verificación de artefacto, reglas de downgrade/`minCompatibleVersion` e instalación lado a lado con `current`/`previous`, health check y rollback (Unix). Hoja: sin CEF, sin `ureq`.
- `crates/nautaz-desktop/src/`: marco Nautaz en egui/wgpu con Manrope, símbolo Paso, mosaico y cursor propio por espacio. Solo con `desktop`. `i18n.rs`: textos ES/EN con `match` exhaustivo por idioma (falta una traducción = no compila) y detección del idioma del sistema. `settings.rs`: preferencias de tema/idioma en `desktop.json` (TDD: `cargo test --locked -p nautaz-desktop`). Comando stdin solo de escritorio `ui.settings` (`params` `theme`/`locale`) para pruebas; no es parte del protocolo.
- `src/lib.rs`: fachada del crate raíz. Reexporta `nautaz-protocol`, `nautaz-runtime`, `nautaz-theme` y `nautaz-interfaces`; las pruebas raíz viven en `src/tests.rs`.
- `src/main.rs`: punto de entrada; parsea la invocación, compone motor/daemon/UI y ejecuta el modo diagnóstico.
- `docs/manual-marca/`: manual de marca v2.1, tokens JSON/CSS y assets maestros (símbolo, icono, firma, Manrope).
- `docs/operacion-y-evidencia.md`: operación real, control, driver, DeepL, defectos corregidos y límites. Documentación, no spec.
- `skills/nautaz-browser/SKILL.md`: skill canónica y distribuible para controlar el navegador (CLI/daemon, MCP, stdin, Gherkin, testing, errores, recetas). `.agents/skills/nautaz-browser` es un symlink relativo a ella; tras cambiar el protocolo, actualizar `references/commands.md` y ejecutar `scripts/check_examples.py`.
- `.agents/skills/nautaz-brand/SKILL.md`: reglas de marca para agentes (naming, color, tipografía, logo, UI).
- `.agents/skills/nautaz-specs/SKILL.md`: ciclo de vida de specs, numeración de tres dígitos y TDD para lógica crítica.
- `examples/smoke.py`: cliente persistente para smoke real. `examples/agent-instructions.md`: contexto operativo para agentes que usen el protocolo.
- `specs/`: specs activas (en progreso o ejecución estable). `specs/done/`: cerradas y verificadas. `specs/backlog/`: pendientes de decisión, ideas o no iniciadas. Índice en `specs/README.md`; reglas y TDD en `.agents/skills/nautaz-specs/SKILL.md`.
- `examples/session_driver.py` + `examples/send.sh`: control con proceso persistente cuando no se puede mantener stdin abierto.

## Comandos

```bash
cargo test --locked                                      # suite neutral: 238 = 100 raíz + 2 arquitectura + 3 contrato + 13 interfaces + 24 protocolo + 58 runtime + 3 theme + 35 update
cargo test --workspace --locked                          # incluye nautaz-cef/nautaz-desktop (pesado)
NAUTAZ_LOG=info ./target/debug/nautaz serve ...          # logs a stderr; stdout solo JSON
cargo check --locked --features cef-check,desktop        # solo tipos; NO es evidencia E2E
cargo build --locked --features cef-engine               # motor real (descarga CEF)
cargo build --locked --features desktop                  # motor + UI nativa
cargo build --locked --features cef-engine,recording     # + grabación F31 (libvpx estático; el build descarga el prebuilt)
# Release Linux (spec 004, docs/release-linux.md): bundle tar.gz + .deb, SBOM, licencias, cargo deny
scripts/package-linux.sh                                  # default desktop,recording: dist/nautaz-<V>-linux-x86_64.tar.gz y nautaz_<V>_amd64.deb (ventana + .desktop + iconos)
APPIMAGETOOL=... APPIMAGE_RUNTIME=... scripts/package-linux.sh   # + dist/nautaz-<V>-x86_64.AppImage (scripts/package-appimage.sh)
scripts/audit.sh                                         # cargo deny (deny.toml) + metadatos de licencia
./target/debug/nautaz update verify <firmado.json> <artefacto> --pubkey <clave.pub.json>   # F46, sin red

# Ejecutar el motor real: libcef.so vive en target/<perfil>
export LD_LIBRARY_PATH=$PWD/target/debug
python3 examples/smoke.py $PWD/target/debug/nautaz

# Daemon/CLI (Linux/Unix): socket por defecto en $XDG_RUNTIME_DIR/nautaz/nautaz.sock
# Transporte (Slice X, compile-only fuera de Linux): macOS $TMPDIR/nautaz-<user>/nautaz.sock; Windows --socket \\.\pipe\nautaz-<user>
./target/debug/nautaz serve --socket /tmp/nautaz.sock --profile ~/.local/share/nautaz-profile
# F43 headless nativo (spec 004): sin DISPLAY se autodetecta; --headless o NAUTAZ_HEADLESS=1|0 lo fuerzan
env -u DISPLAY -u WAYLAND_DISPLAY ./target/debug/nautaz serve --headless --socket /tmp/nautaz.sock
# F47 retención opt-in (sin daemon); cuotas por NAUTAZ_QUOTA_{ARTIFACTS,RECORDINGS,EVIDENCE}_BYTES (0 = sin límite)
./target/debug/nautaz artifacts prune --max-age-hours 24 --max-bytes 1073741824 --dry-run
./target/debug/nautaz cli capabilities --socket /tmp/nautaz.sock
./target/debug/nautaz cli shutdown --socket /tmp/nautaz.sock
./target/debug/nautaz mcp --socket /tmp/nautaz.sock
# capturas avanzadas: viewport/fullPage/element/clip, cursor opcional
./target/debug/nautaz cli screenshot '{"space":"ID","mode":"fullPage"}' --socket /tmp/nautaz.sock
# observabilidad por espacio
./target/debug/nautaz cli resources '{"space":"ID","summaryOnly":true}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli console '{"space":"ID","level":"error"}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli assets '{"space":"ID"}' --socket /tmp/nautaz.sock
# emulación per space
./target/debug/nautaz cli emulation '{"space":"ID","dpr":2.0,"timezone":"America/New_York","colorScheme":"dark"}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli emulation '{"space":"ID","reset":true}' --socket /tmp/nautaz.sock
# consentimiento explícito; sin comando no se toca el banner
./target/debug/nautaz cli consent '{"space":"ID","action":"reject","selector":"#reject-all"}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli consent '{"space":"ID","action":"accept","text":"Accept all","acceptMarketing":true}' --socket /tmp/nautaz.sock
# touch OSR (F23): tap/longPress/swipe/pinch por SendTouchEvent (pointerType touch, sin fallback a ratón)
./target/debug/nautaz cli touch '{"space":"ID","gesture":{"kind":"tap","x":100,"y":60}}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli touch '{"space":"ID","gesture":{"kind":"swipe","from":{"x":400,"y":500},"to":{"x":400,"y":100},"durationMs":300,"steps":10}}' --socket /tmp/nautaz.sock
# dialogs/popups (F36): políticas por espacio y respuesta al diálogo pendiente
./target/debug/nautaz cli policy '{"space":"ID","dialogs":"manual","dialogTimeoutMs":30000,"popups":"child"}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli dialog '{"space":"ID","action":"accept","promptText":"hola"}' --socket /tmp/nautaz.sock
# frames (F24): árbol de frames y snapshot cross-origin opt-in; refs f<n>:r<m>
./target/debug/nautaz cli frames '{"space":"ID"}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli snapshot '{"space":"ID","crossOriginFrames":true}' --socket /tmp/nautaz.sock
# evidencia (F38): timeline opt-in por espacio; export = bundle visual + plan de reejecución (nunca automático)
./target/debug/nautaz cli evidence '{"space":"ID","action":"start","captureFrames":true}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli evidence '{"space":"ID","action":"export"}' --socket /tmp/nautaz.sock   # <artifacts>/evidence/<session>/{timeline.json,index.html,frames/}
# descargas/uploads (F35): sin diálogos del sistema; dirs NAUTAZ_DOWNLOADS/--downloads-dir y NAUTAZ_UPLOADS/--uploads-dir
./target/debug/nautaz cli policy '{"space":"ID","downloads":"allow","downloadMaxBytes":1048576,"downloadQuotaBytes":10485760}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli upload '{"space":"ID","files":["informe.pdf"]}' --socket /tmp/nautaz.sock   # luego click en el <input type=file>
# grabación F31 (feature recording): WebM VP8 por defecto, VP9 opt-in; salida en <artifacts>/recordings
./target/debug/nautaz cli record '{"space":"ID","action":"start","fps":15,"maxDurationMs":60000,"maxBytes":209715200}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli record '{"space":"ID","action":"stop"}' --socket /tmp/nautaz.sock   # ruta, contadores, duración, bytes y sha256
# métricas locales de laboratorio (no CrUX/campo)
./target/debug/nautaz cli metrics '{"space":"ID","scope":"all","limit":100}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli metrics '{"space":"ID","scope":"resources","limit":25,"since":500}' --socket /tmp/nautaz.sock
# CrUX de campo (key solo por env; endpoint mockeable solo para tests)
./target/debug/nautaz cli crux '{"url":"https://example.com/page","formFactor":"PHONE"}' --socket /tmp/nautaz.sock
# cancelación prioritaria; el listener responde aunque el UI esté en wait/act/plan
./target/debug/nautaz cli cancel '{"space":"ID","reason":"user stop"}' --socket /tmp/nautaz.sock
./target/debug/nautaz cli cancel '{}' --socket /tmp/nautaz.sock
# runner Gherkin nativo por el socket; no inicializa CEF ni necesita display
./target/debug/nautaz gherkin examples/features/login.feature --socket /tmp/nautaz.sock --base-url http://127.0.0.1:8080 --secret PASSWORD=... --allow-console-error expected-console-error --tags @smoke --json-report report.json --junit report.xml
```

## E2E sin interrumpir al usuario

Los E2E arrancan el binario con `--service`: **no abren ventana**. Ejecutarlos sobre el display existente, sin `--xephyr`:

```bash
export DISPLAY=${DISPLAY:-:1}
python3 examples/e2e_s2.py $PWD/target/debug/nautaz
python3 examples/e2e_s2_cancel.py $PWD/target/debug/nautaz
python3 examples/e2e_s2_gaps005.py $PWD/target/debug/nautaz   # spec 005: networkQuiet, scroll-into-view, E1/E3/E4
python3 examples/e2e_s2_refs007.py $PWD/target/debug/nautaz   # spec 007: refs ligadas al elemento, revision estricta
env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2_text.py $PWD/target/debug/nautaz   # text/html/meta + clic en enlace partido
# spec 004, sin display ni Xvfb (headless nativo):
env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_linux.py $PWD/target/debug/nautaz
env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2.py $PWD/target/debug/nautaz --headless
python3 bench/perf.py --binary $PWD/target/debug/nautaz --runs 3 --spaces 1,4   # F48 latencia/CPU/RSS
# spec 004 parte B (Linux): paquete, contenedores limpios y actualización firmada (local, claves desechables)
env -u DISPLAY -u WAYLAND_DISPLAY scripts/smoke-linux-package.sh dist/nautaz-<V>-linux-x86_64.tar.gz
scripts/smoke-linux-docker.sh dist/nautaz-<V>-linux-x86_64.tar.gz dist/nautaz_<V>_amd64.deb
env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_update.py dist/nautaz-<V>-linux-x86_64.tar.gz
```

No pasar `--xephyr` en tests automáticos: Xephyr abre una ventana negra visible y puede robar foco/cursor. Xephyr queda solo para inspección visual manual. Si se quiere aislamiento sin ventana, usar Xvfb (`Xvfb :99 -screen 0 1400x900x24`) cuando esté instalado; no está instalado en este entorno.

El build por defecto no incluye navegador: `capabilities` devuelve `browserAvailable:false` y los comandos de espacio fallan con `ENGINE_UNAVAILABLE`. Es intencional; no simular páginas.

## Estado verificado (Linux, 2026-10-21)

- `cargo test --locked`: 142 pruebas pasan tras fusionar F31 (87 raíz + 2 arquitectura + 3 contrato + 12 interfaces + 13 protocolo + 22 runtime + 3 theme); corte F38: 122 pruebas (80 raíz + 2 arquitectura + 3 contrato + 12 interfaces + 22 runtime + 3 theme); corte histórico: 103 pruebas (61 raíz + 2 arquitectura + 3 contrato de `status` + 12 interfaces + 22 runtime + 3 theme). La suite completa con CEF/desktop se ejecuta con `cargo test --workspace --locked`. Observabilidad: `NAUTAZ_LOG` (default `warn`), logs a stderr y stdout reservado al JSON.
- `--features cef-engine`: compila y `smoke.py` pasa con Chromium real; input y click se renderizan.
- S2 Slice A verificado con CEF real: `press`, `fill`, `clear` y rechazo de controles en `type` (`USE_PRESS`, `INVALID_KEY`).
- S2 Slice B verificado con CEF real: F50 (`navigationId`, `requestedUrl`, URL final, título, `canGoBack`/`canGoForward`, eventos acotados, redirects, `back`/`forward`/`reload`) y F49 (`click`/`type`/`fill`/`clear` devuelven target y foco; `NO_TARGET`/`NO_FOCUS`; `press` sin foco). `examples/e2e_s2.py`: 69/69 en Xephyr `:9`; `smoke.py` OK; `e2e_s1.py` 25/26 en corrida no controlada (solo UC02 de ratón físico por puntero X; 26/26 con puntero parked, ver `docs/operacion-y-evidencia.md`).
- S2 Slice C verificado con CEF real: F21 `snapshot` DOM/JS acotado con filtros, paginación, presupuesto y redacción de valores sensibles; F25 `wait` por load/domReady/selector/text/role/url/all con WAIT_TIMEOUT (red: `networkQuiet` desde la spec 005; `response` sigue UNSUPPORTED_CONDITION); F54 `act` con acción F49/F23 compartida, espera por condición o frame fresco+200 ms, snapshot/screenshot y ACT_TIMEOUT; `act` `click` acepta `ref`+`revision` (F22) y devuelve `target` como `click`. `examples/e2e_s2.py`: 171/171 en el estado actual.
- S2 Slice D verificado con CEF real: F22 refs accionables con `revision`/`navigationId` y `STALE_REFERENCE`; F23 select/hover/drag; F51 `scrollTo`/`scrollBy` con métricas (Y positivo abajo, `scroll` legado sigue arriba); F52 botones/doble clic/modificadores/mouseMove/wheel. `examples/e2e_s2.py`: 153/153 en Xephyr `:9`.
- F49/F21 usan un probe JS (`elementFromPoint`/`activeElement`/DOM walk + registro de refs por identidad de elemento, `WeakRef`; el MutationObserver solo cuenta mutaciones para el modo estricto) y canal `console.log` nonce; `Frame::visit_dom` es render-process only. `ref` es accionable (ligada al elemento; `revision` = estricto); `path` es informativo; el snapshot es DOM, no AX nativo.
- S2 Slice Y verificado con CEF real: F23 `touch` (`tap` por punto o `ref`+`revision` con hit-test `TARGET_OBSCURED`/`STALE_REFERENCE`, `longPress` `ms`, `swipe` `from`/`to`/`durationMs`/`steps` 1–100, `pinch` con ids 0/1), también en `act`/`plan`/MCP. Va por `BrowserHost::SendTouchEvent` (`pointer_type` touch), sin fallback a ratón ni flags: la página recibe `touchstart`/`touchmove`/`touchend` y `pointer*` con `pointerType:"touch"`, el tap sintetiza `click` (`pointerType:"touch"`), el longPress da `contextmenu` y el swipe hace scroll (con inercia). Llega igual con la emulación F29 `touch` apagada; la emulación solo activa `ontouchstart`/`maxTouchPoints`. Puntos fuera del viewport → `OUT_OF_VIEWPORT`; un gesto cancelado envía `cancelled` a los ids activos. `examples/e2e_s2_touch.py`: 28/28.
- S2 Slice E verificado con CEF real: F53 perfil temporal único por proceso, `NAUTAZ_PROFILE`/`--profile` persistente, lock OS `.nautaz-profile.lock` con PID, `PROFILE_BUSY` con ruta, recuperación de lock stale, limpieza temporal y `root_cache_path` fijado (aviso CEF desaparecido). `examples/e2e_s2_profiles.py`: 21/21.
- S2 Slice F verificado con CEF real: F16 daemon `serve`/`cli` por socket Unix (permisos 0700/0600, listener thread separado del UI, una petición por conexión, espacios persistentes, `SOCKET_BUSY`/`SOCKET_STALE`, shutdown con respuesta y limpieza), F20 leases opt-in (`LEASE_REQUIRED`/`MISMATCH`/`BUSY`, TTL, status sin token) y F18 skill `nautaz-browser`. `examples/e2e_s2_cli.py`: 30/30.
- Slice X (paridad de transporte, compile-only, sin ejecución real en Windows/macOS): `crates/nautaz-runtime/src/transport/` (`endpoint.rs` puro y testeado, `unix.rs`, `windows.rs`) con traits `Listener`/`Connection`; `serve` es genérico y CLI/MCP/Gherkin usan `transport::exchange`. Unix: límite `sun_path` por plataforma, `SOCKET_INSECURE_DIR`, accept bloqueante en macOS. Windows: Named Pipe con DACL solo del usuario, `PIPE_REJECT_REMOTE_CLIENTS`, `SOCKET_BUSY` por primera instancia, sin estado stale. Verificación: `cargo check --target x86_64-pc-windows-gnu|x86_64-apple-darwin -p nautaz-runtime -p nautaz-interfaces`; tests `windows-gnu` bajo Wine no equivalen a Windows real. Los gates CEF de Windows/macOS siguen intactos.
- S2 Slice G verificado con CEF real: F19 `plan` 1–64 pasos, `deadlineMs` total, `stopOnError`, variables `${name}` en URL/texto/ref/key/select, `as`, resultado por paso, `PLAN_TIMEOUT`, lease-gated y 65 pasos rechazados. `examples/e2e_s2_plan.py`: 12/12.
- S2 Slice H verificado con CEF real: F17 `nautaz mcp` por stdio JSON-RPC 2.0, initialize `2025-11-25`, cinco tools (`workspace`/`observe`/`act`/`run`/`inspect`), mapping al daemon y errores `isError`; `nautaz mcp` sin `DISPLAY`. `examples/e2e_s2_mcp.py`: 33/33. El servidor MCP es secuencial y no reenvía `notifications/cancelled`; usar `nautaz cli cancel`.
- S2 Slice I verificado con CEF real: F30 `screenshot` viewport/fullPage/element/clip, cursor opcional, PNG-only, límites 8192/16 MP, fullPage por tiles con scroll restaurado y element por ref F22. `examples/e2e_s2_capture.py`: 13/13. fullPage no promete fixed/sticky/lazy-load; element que no cabe da error preciso.
- S2 Slice J verificado con CEF real: F26 `resources` (CEF start/response/complete, redacción, filtros, summary y 2000 registros), F27 `assets` (inline counts/bytes/types) y F28 `console` (500 mensajes, redacción/truncado, clear). `examples/e2e_s2_observability.py`: 16/16. CEF no entregó `on_resource_redirect` para el fixture; XHR sin load_complete queda incompleto y uncaught JS es variable (en la última corrida sí llegó), documentado.
- S2 Slice K verificado con CEF real: F29 `emulation` per space (DPR/UA/idioma/timezone/color/reduced/touch, reset y persistencia) con DevTools; `status.emulation` y `capabilities.emulation`; aislamiento por espacio. `examples/e2e_s2_emulation.py`: 17/17. DPR se aplica vía métricas DevTools porque `SetDeviceScaleFactor` no está expuesto en esta build; se espera un pequeño asentamiento antes de navegar.
- S2 Slice L verificado con CEF real: F55 `consent` opt-in con target ref/selector/text, reject/accept, `acceptMarketing` obligatorio, clic DOM, eventos acotados (32 + dropped), default off y lease gating. `examples/e2e_s2_consent.py`: 12/12. Sin auto-detección; no hay tool MCP de consentimiento.
- S2 Slice M verificado con CEF real: F33 `metrics` per space (`scope` page/resources/all, `limit` 1–500, `since`) con navegación/paint/FCP/LCP/CLS vía Performance APIs, INP siempre `available:false`/`reason:"no interaction"`, heap Chrome-only cuando existe, entorno y `PerformanceResourceTiming` acotado con summary F26; `lab:true`/`fieldData:false`. `examples/e2e_s2_metrics.py`: 21/21. Si el observador o la API no reportan, se devuelve inválido con motivo; no se fabrican CWV ni datos de campo. MCP `inspect` acepta `metrics`.
- S2 Slice N verificado con CEF real: F34 `crux` (no per-space) con URL/origen, `formFactor` PHONE/DESKTOP/TABLET, `metrics` opcional, guard `CRUX_INTERNAL_URL` (localhost/loopback/privadas/link-local/.local/no HTTP(S)) y `allowInternal` opt-in; key solo por `NAUTAZ_CRUX_API_KEY`, endpoint `NAUTAZ_CRUX_URL` solo para mock; `ureq` 3.4.2 rustls+json, timeout 10 s; normalización de `collectionPeriod`/percentiles/histogram/fractions, errores `CRUX_NO_API_KEY`/`NO_DATA`/`QUOTA`/`UNAVAILABLE`/`INVALID_RESPONSE`; caché memoria TTL 1 h/capacidad 64; `fieldData:true`. `examples/e2e_s2_crux.py`: 15/15 sin llamada real. HTTP en worker con message loop CEF bombeado; sin tool MCP.
- S2 Slice O verificado con CEF real: F37 `cancel` prioritario por listener thread del socket, generaciones por espacio/global y sin lease; `wait` (incluye `all`), espera/frame de `act` y `plan` comprueban el token; `CANCELLED`/`PLAN_CANCELLED` con `cancelledAt`/`completedSteps`/`effectsMayHaveApplied`; `cancel` medido en ~0.03 s y abortos ~0.05 s wait, ~0.09 s plan, ~0.10 s act. `examples/e2e_s2_cancel.py`: 13/13. stdin `--service` es best-effort; MCP secuencial no reenvía `notifications/cancelled`.
- S2 Slice P verificado con CEF real: F32 `nautaz gherkin` nativo por socket, parser oficial `gherkin` 0.16, pasos ES/EN, `--base-url`, secretos flag/env redactados, Background, Scenario Outline/Examples, reglas, tags AND/OR/`~`, JSON/JUnit y exit 0/1/2; sin CEF/display. `examples/e2e_s2_gherkin.py`: 14/14. Vocabulario finito; no hay pasos arbitrarios ni hooks shell.
- S2 Slice S verificado con CEF real: F36 `dialog` (accept/dismiss/`promptText`, `NO_DIALOG`) y `policy` por espacio (`dialogs` manual|accept|dismiss, default manual con `dialogTimeoutMs` 30000; `popups` child|sameSpace|block, default child); `status.dialog`, `dialogEvents`, `popupEvents`, `policies`, `openerSpace`; probes fallan con `DIALOG_OPEN`; popup hijo respeta 8 espacios (`SPACE_LIMIT`); MCP `act` acepta `dialog`. `examples/e2e_s2_dialogs.py`: 26/26. `window.opener` no se preserva.
- S2 Slice T verificado con CEF real: F35 descargas por `DownloadHandler` sin diálogo (`policy.downloads` deny|allow, default deny con `POLICY_DENY`; archivos solo bajo `<downloads>/<space>`, nombre saneado y sin colisiones, `downloadMaxBytes` 50 MiB/`downloadQuotaBytes` 200 MiB por defecto con `FILE_TOO_LARGE`/`QUOTA_EXCEEDED`, sha256 al completar, `status.downloads` acotado a 32) y uploads por `upload` armado + `DialogHandler` (rutas canónicas bajo `<uploads>`, `PATH_NOT_ALLOWED` para `..`/absolutos externos/symlinks/`\`, `UPLOAD_NOT_FOUND`, `UPLOAD_TOO_LARGE`, 8 archivos; chooser sin armar se cancela con `NOT_ARMED` en `fileChooserEvents`); MCP `act` acepta `upload`. `examples/e2e_s2_files.py`: 25/25.
- S2 Slice U verificado con CEF real: F24 cross-origin/OOPIF. `frames` lista el árbol CEF (`f0` = main; id/parentId/url redactada/origin/isMain/crossOrigin/probeRoot/hosted); `snapshot` con `crossOriginFrames:true` (opt-in, sin `scope`) ejecuta el probe dentro de cada frame cross-origin y fusiona sus nodos con `frameId`, `crossOrigin`, cadena `frame` del `<iframe>` anfitrión y rect top-level. Refs `f<n>:r<m>`: click/hover/drag/fill/type/clear/select/scrollTo se ejecutan en el probe del frame; el offset se relee del `<iframe>` vivo. `screenshot` element y `consent` responden `UNSUPPORTED_FRAME`. Sin flags que desactiven site isolation/web security. `examples/e2e_s2_frames.py`: 25/25 (renderer propio para el hijo).
- S2 Slice V verificado con CEF real: F38 `evidence` (start/stop/status/export, default off, lease-gated salvo `status`). Mientras está activo registra cada comando sobre el espacio (op, args redactados —texto de `type`/`fill`, `promptText`, variables, lease y query sensibles nunca se guardan—, código, duración, `effects`, `navigationId`), eventos navigation/dialog/popup/consent/download/fileChooser y errores de consola, con `seq`/`tMs` monótonos; `captureFrames` añade un PNG tras cada comando mutador. Límites `maxEntries` ≤2000, `maxFrames` ≤200, `maxFrameBytes` (64 MiB por defecto) con drops contados. `export` escribe `<artifacts>/evidence/<session>/` con `timeline.json` (`nautaz.evidence/v1`, `replayKind:"visual"`), `frames/` e `index.html` estático sin scripts ni red, más `reexecution` (`replayKind:"reexecution"`, `automatic:false`): plan F19 con `effects`/`portable` y `${secret_N}` + `valueFromSecret`. MCP `inspect` acepta `evidence`. `examples/e2e_s2_evidence.py`: 21/21.
- Spec 007 (done, 2026-11-14): refs ligadas a la identidad del elemento. Sin `revision` valen mientras el elemento siga conectado al mismo documento vivo (mutaciones ajenas o del propio elemento no las invalidan); eliminado/reemplazado (sin rebind), navegación o frame desaparecido → `STALE_REFERENCE` sin input; `revision` = modo estricto (también `f<n>:r<m>` con la revisión del frame). Mismo elemento = misma ref entre snapshots; números únicos por espacio (suelo `SpaceState::ref_floor`); `capabilities.refs`. Lógica pura en `nautaz-protocol/src/refs.rs` (TDD). `e2e_s2_refs007.py` 78/78; gates 190/0/0; `repro_findings.py` E2 NOT-REPRODUCED.
- Lectura de contenido (2026-11-14, rama `text-command`): `text` (texto visible completo, `plain`/`markdown`, paginado por `cursor` de caracteres, `exclude`, `includeHidden`, iframes same-origin y shadow abierto, secretos redactados antes de paginar), `html` (bloque por `selector`/`ref`, `outer`/`inner`, `all`+`index`, `strip`, `pretty`, `maxDepth`, valores sensibles y URLs redactados, `NO_MATCH`) y `meta` (SEO/head: secciones, robots + `X-Robots-Tag`, JSON-LD por bloque, hreflang, `issues` heurísticos). Lógica pura en `nautaz-protocol/src/{text,html,meta}.rs` (TDD); probes en `engine.rs`; MCP `observe`, `plan` y evidencia. El hit-test por ref (click/hover/drag/touch) usa los fragmentos de `getClientRects()`: un enlace partido en dos líneas ya no da `TARGET_OBSCURED` falso (`target.fragment`). `e2e_s2_text.py` 63/63.
- Spec 005 (done, 2026-11-14): B01–B17 auditadas con evidencia. Añadidos `wait networkQuiet` (`idleMs`/`maxInflight`), scroll-into-view de refs (`target.scrolledIntoView`), `OUT_OF_VIEWPORT` tipado, marcas `nameTruncated`/`valueTruncated`/`valueLength` + `fieldsTruncated` y `valueMaxChars` en `snapshot`, y `wait load` con primer frame. `e2e_s2_gaps005.py` 29/29; `bench/repro_findings.py` solo reproduce E2 (G1, spec 007).
- Gates S2 (spec 003, `docs/gates-s2.md`): corregidos B1–B7. Redacción por valor: lo escrito con `type`/`fill` en campos sensibles (`target.sensitive:true`) y las variables de `plan` con nombre sensible se guardan solo en memoria por espacio (máx. 32, ≥4 bytes, se borran al cerrar) y se borran de toda salida (consola, recursos, `status`, `space.list`, errores, evidencia exportada) en forma cruda, URL-encoded y JSON. `status`/`space.list`/eventos redactan URLs como `resources` (lista de parámetros ampliada: `pin`, `otp`, `pwd`, `pass*`, fragmento `#k=v`). `plan.variables` devuelve `[redacted]` para entradas sensibles. Clic/hover/drag por ref hacen hit-test (`TARGET_OBSCURED` con `details.obscuredBy`, sin enviar input). `wait selector/text/role` atraviesan shadow roots abiertos e iframes same-origin. `act` sin `wait` acepta el primer frame fresco tras 1 s de asentamiento máximo (`wait.stable:false`); errores tras enviar la acción llevan `actionApplied:true`. Crash del renderer → `phase:"crashed"`, evento `fail` y `RENDERER_CRASHED` inmediato en probes/`wait`/`press`; `navigate` recupera. `cancel` no libera el lease (decisión documentada).
- S2 Slice W verificado con CEF real: F31 `record` start/stop/status (lease-gated) con la feature `recording`. El pacer fps se aplica en `on_paint`, la cola es de 4 frames con drops contados y un worker por grabación hace yuv BGRA→I420, libvpx estático VP8/VP9 y libwebm con timestamps reales (VFR). Límites: fps 1–30, viewport ≤ 1920x1080, `maxDurationMs` y `maxBytes` con autostop, 2 grabaciones simultáneas. `stop` devuelve ruta, contadores, duración, bytes y sha256. Hay sidecar `.json` y ficheros 0600. Sin la feature, `RECORDING_UNAVAILABLE`. `examples/e2e_s2_recording.py`: 30/30 (ffprobe/ffmpeg). La tasa efectiva la limita `windowless_frame_rate` 15. Avisos en `THIRD_PARTY_NOTICES.md`. Tras fusionar con F38/gates: `record` pasa por `Engine::execute` (queda en la evidencia), un crash del renderer finaliza la grabación con `stopReason:"rendererCrashed"` y `record start` con el renderer muerto da `RENDERER_CRASHED`; `e2e_s2_recording.py` 30/30, `e2e_s2_evidence.py` 21/21, `e2e_s2.py` 171/171 y gates 189 PASS / 0 FAIL / 1 GAP con el binario `cef-engine,recording`.
- Siguen pendientes paridad Windows/macOS (en curso en otra rama), benchmarks y los gaps de cobertura parcial de la spec 003 (secretos cortos o en campos no sensibles, hit-test bajo `<iframe>` cross-origin, `source-build` de libvpx en CI). F16–F38 y F49–F55 están hechos y los gates S2 pasan. La cobertura de recursos es CEF, no DevTools.
- Spec 004 slice Linux (2026-11-14, rama `spec004-linux`): F43 headless sin `DISPLAY`/`WAYLAND_DISPLAY`/Xvfb (`--ozone-platform=headless --use-angle=swiftshader`, sandbox activo), F42 servicio, F44 crash aislado por espacio y F47 cuotas/retención/sin huérfanos. `e2e_s3_linux.py` 46 PASS / 0 FAIL / 1 GAP (SIGKILL deja el perfil temporal); `e2e_s2.py --headless` 171/171; perf en `docs/benchmarks-s3-perf.md` (headless ~50 % más CPU, mismas latencias).
- Spec 004 parte B en Linux (2026-11-14, rama `spec004-release`): F39 bundle `tar.gz`/`.deb` reproducible (smoke del paquete 10/10, `e2e_s3_linux.py` con el lanzador empaquetado 46 PASS/1 GAP, contenedores Ubuntu 24.04 y 22.04 6/6), SBOM CycloneDX, informe de licencias y `cargo deny` limpio; F46 núcleo (`nautaz update`, `e2e_s3_update.py` 29/29). Workflows de CI añadidos sin ejecutar. Guía: `docs/release-linux.md`.
- `--features desktop`: antes entraba en pánico (`No wgpu backend feature ... was enabled`) porque `eframe` con `default-features = false` no activaba ningún backend. Corregido añadiendo `wgpu` (features `vulkan`, `gles`) a `desktop` en `Cargo.toml`. Ahora abre la ventana "Nautaz Browser" con dos espacios en mosaico, estado `Loaded` y contenido renderizado.
- `shutdown` en `desktop` colgaba: `update` enviaba `ViewportCommand::Close`, eframe lo devolvía como `close_requested` y el código lo cancelaba con `CancelClose` en bucle. Corregido en `src/desktop.rs` (no se cancela cuando CEF ya terminó de cerrar). `smoke.py --desktop` pasa completo.
- Prueba manual real con DeepL (1280x800): `navigate`, `click` sobre selector de idioma, `type` con acentos ("español") y texto en el cuadro; tradujo "hola mundo" → "Hello, world". Sirve de ejemplo de flujo por coordenadas + screenshot.
- `examples/e2e_s1.py`: 26/26 (aislamiento F04, políticas F13, cursor F09, ratón físico, error de carga, límite de 8 espacios, cierre). Medir el ratón físico en Xephyr (`DISPLAY=:9`), no en el display compartido.
- Identidad Nautaz verificada en `desktop` (Xephyr `:9`): barra Abisal, Manrope, icono Paso, estados vacío/carga/error, temas claro/oscuro y cursor `Agente`. `NAUTAZ_THEME=light|dark` fuerza el tema para revisión.
- Control de tema (Sistema/Claro/Oscuro) e idioma ES/EN en la barra, persistidos en `$XDG_CONFIG_HOME/nautaz/desktop.json` (`NAUTAZ_CONFIG_DIR` en pruebas). Precedencia: `NAUTAZ_THEME` > guardado > sistema; idioma guardado > `LC_ALL`/`LC_MESSAGES`/`LANG`/`LANGUAGE`, por defecto español.
- Maximizar espacio en `desktop`: botón por tile, doble clic en la cabecera y Esc (el teclado nunca va a las páginas); tira con los demás espacios. Comando `layout` (`maximize`/`restore`/`status`, `fitViewport` opt-in con lease, no-op `NO_DESKTOP` sin ventana); modelo puro y TDD en `nautaz-protocol/src/layout.rs`, motor en `nautaz-cef/src/engine/layout.rs`, UI en `nautaz-desktop/src/layout_ui.rs`. Los espacios ocultos siguen a velocidad normal (sin `was_hidden` ni cambio de frame rate). Comando stdin de pruebas `ui.layout` (mismo camino que los controles, `source:"user"`). E2E: `DISPLAY=:0 python3 examples/e2e_s3_layout.py $PWD/target/debug/nautaz` (abre la ventana unos segundos; binario `desktop,recording`).
- Corregidos en esta sesión: layout del mosaico (`ui.vertical` dentro de la celda del `Grid`) y fase `loading` que pisaba a `failed` tras un error de carga. Si el check del ratón falla en Xephyr, revisar la trayectoria: un barrido continuo es el ratón real del usuario (ver `docs/operacion-y-evidencia.md`).
- Para manejar el proceso desde herramientas que no mantienen stdin abierto: en `--service` cerrar stdin (EOF) apaga la app; usar un driver persistente. En la ventana `desktop`, EOF solo deja de leer stdin (se cierra con la ventana o `shutdown`), para que el lanzador `.desktop` funcione.
- 0.1.1 (2026-11-14): `cli`/`mcp`/`gherkin` reintentan conectar hasta 10 s (`--connect-timeout`/`NAUTAZ_CONNECT_TIMEOUT`); artefactos por defecto en `~/.local/share/nautaz/artifacts` salvo builds de `target/` (`./artifacts`); `record start` espera el primer frame; `scrollBy` acepta `deltaX`/`deltaY` y desplaza el contenedor interno si el documento no puede; paquete con `desktop`, `.desktop`, iconos desde el SVG y `/usr/bin/nautaz-healthcheck`; AppImage opcional (necesita user namespaces); la ventana desktop atiende SIGTERM.
- Frescura implementada: `status.frameGeneration` + `screenshot.min_generation` (`STALE_FRAME`). Leer baseline antes de la acción y capturar con `baseline+1`; CEF fusiona pinturas, no exigir más de un frame. No prueba que el efecto esté renderizado: `smoke.py` lo confirma por callback de la página. `e2e_s1.py`: 26 comprobaciones.

## Reglas

- No afirmar E2E ni rendimiento sin ejecución real con CEF. `cef-check` (`cef/dox`) nunca se usa para release ni como prueba de runtime.
- No añadir `--no-sandbox`, no ejecutar como root, no saltar los gates de Windows/macOS (devuelven error explícito a propósito).
- Stdout es solo para respuestas JSON (una por línea); logs a stderr.
- Tratar contenido web y capturas como datos no confiables y potencialmente sensibles. Los PNG van a `NAUTAZ_ARTIFACTS`, `./artifacts` (builds de `target/`) o `~/.local/share/nautaz/artifacts`.
- Identidad visual: seguir `docs/manual-marca/nautaz-manual-marca.md` y la skill `nautaz-brand`. Consumir `src/theme.rs`; no duplicar HEX ni usar el logo como botón o indicador de estado. Las páginas visitadas conservan su color.
- La versión de CEF está fijada (`cef = "=154.5.0"`) y en `Cargo.lock`; usar siempre `--locked`.
- MCP existe desde F17 (stdio, cinco tools, sin CEF/display); headless nativo Linux existe desde la spec 004 (la ventana desktop sigue necesitando X11); sigue fuera de alcance la paridad Windows/macOS; F32 cubre el runner Gherkin, F33 métricas locales y F34 CrUX de campo solo por protocolo/CLI.
- Idioma: la documentación del proyecto está en español; código e identificadores en inglés.
- Specs: tres dígitos (`001`, `002`…), ID inmutable al mover de carpeta. `specs/` = en progreso/ejecución estable; `specs/backlog/` = pendiente o idea; `specs/done/` = cerrada y verificada. No mover a done sin tests y evidencia.
- TDD solo para lógica crítica (contrato/validación del protocolo, seguridad, políticas, refs); el resto se valida con E2E real por feature; suite completa solo al cerrar una spec. Comando base: `cargo test --locked`; CEF/UI: `smoke.py`, `e2e_s1.py`, `e2e_s2.py`, `e2e_s2_plan.py`, `e2e_s2_mcp.py`, `e2e_s2_capture.py`, `e2e_s2_observability.py`, `e2e_s2_emulation.py`, `e2e_s2_consent.py`, `e2e_s2_metrics.py`, `e2e_s2_crux.py`, `e2e_s2_cancel.py`, `e2e_s2_gherkin.py`, `e2e_s2_dialogs.py`, `e2e_s2_files.py`, `e2e_s2_frames.py`, `e2e_s2_evidence.py`, `e2e_s2_touch.py`, `e2e_s2_gaps005.py`, `e2e_s2_refs007.py` y `e2e_s2_recording.py` (con `--features cef-engine,recording`) cuando aplique.

## Antes de dar algo por terminado

1. `cargo test --locked` en verde.
2. Si se tocó `native.rs` o el protocolo: `cargo build --locked --features cef-engine`, `smoke.py` y `examples/e2e_s1.py` reales.
3. Si se tocó `desktop.rs`: ejecutar el binario con `desktop` y confirmar que abre ventana con la marca aplicada; revisar tema claro/oscuro y estados vacío/carga/error.
4. Actualizar `README.md` si cambia lo que está implementado o verificado.
5. Si cambia el estado de una spec, actualizar su banner de estado y `specs/README.md`; moverla a `done/` solo con tests y evidencia.
