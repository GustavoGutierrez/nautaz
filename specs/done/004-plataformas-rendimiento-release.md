# 004 — S3 Linux: headless, servicio, rendimiento y release

> **Estado:** done — 2026-12-08 — cerrado el alcance Linux verificado: headless, servicio, recuperación, retención, benchmark de recursos, empaquetado base y actualización firmada local. Evidencia: `e2e_s3_linux.py` 46 PASS / 0 FAIL / 1 GAP (perfil temporal después de SIGKILL), `e2e_s2.py --headless` 171/171 y `e2e_s3_update.py` 29/29. Los pendientes de F39, F46 y F48 pasan a la [048](../backlog/048-seguimiento-linux-release-y-benchmark.md); se mantienen las separaciones previas a la [028](028-windows-y-macos.md) y la [020](../backlog/020-perfiles-de-sesion-persistentes.md).

## Resultado esperado

Distribución autocontenida para Ubuntu y servicio Linux sin escritorio del usuario. El agente controla el mismo contrato en todos los modos. Windows y macOS siguen en la [spec 028](028-windows-y-macos.md) (separada el 2026-12-06). CEF está incluido en el producto; no se descarga un Chrome externo en cada ejecución.

## Partes de la spec

- **Parte A — núcleo Linux verificado.** Servicio, headless nativo, recuperación y retención (F42–F44 y F47); latencia, CPU y memoria (F48).
- **Parte B — distribución Linux verificada.** Paquetes base y smoke local/en contenedores (F39), SBOM, licencias y auditoría, y núcleo local de actualización firmada y rollback (F46).

**Seguimiento del 2026-12-08:** la validación de escritorio en Ubuntu limpio, el canal de actualizaciones firmado y las métricas ampliadas de tareas no se dan por verificadas; pasan a la [048](../backlog/048-seguimiento-linux-release-y-benchmark.md).

**División del 2026-12-06:** F40 (Windows desktop), F41 (macOS desktop), la parte Windows/macOS de F46, firma de código y notarización, las filas Windows/macOS/ARM64 de la matriz de plataformas, las texturas compartidas D3D/IOSurface/Metal, el workflow `platforms` y la paridad de transporte de Slice X pasaron a la [028](028-windows-y-macos.md). F45 (perfiles persistentes opt-in) pasó a la [020](../backlog/020-perfiles-de-sesion-persistentes.md).

## Alcance / no alcance

**Alcance verificado:**

- Headless nativo en Linux sin `DISPLAY`, `WAYLAND_DISPLAY` ni Xvfb, con sandbox activo y como usuario no-root.
- Selección del modo por flag (`--headless`), entorno (`NAUTAZ_HEADLESS`) y autodetección; `capabilities.display` informa el modo.
- `serve` y `--service` sin observador: misma API y evidencia que con display.
- Aislamiento de un crash del renderer por espacio y recreación.
- Cuotas de disco para capturas, grabaciones y evidencia; retención opt-in del directorio de artefactos; cierre sin procesos huérfanos tras `shutdown`, SIGTERM o la muerte del padre.
- Harness reproducible de latencia por comando, CPU y RSS por árbol de procesos, headless frente a display.
- Paquete base Linux con smoke local y en contenedores, auditoría de distribución y actualización firmada local con rollback.

**No alcance:**

- Windows/macOS: ejecución real, firma, notarización e instaladores (spec [028](028-windows-y-macos.md)).
- F45 perfiles persistentes opt-in (spec [020](../backlog/020-perfiles-de-sesion-persistentes.md)).
- Ozone Wayland: no se verifica; una sesión solo Wayland resuelve a headless.
- Ventana desktop (egui) sin display: requiere `DISPLAY` y falla con `DISPLAY_REQUIRED`.
- Poda automática: la retención solo se ejecuta con `nautaz artifacts prune`.
- Validación del escritorio Ubuntu en una máquina o VM limpia, publicación firmada y benchmark ampliado (tokens, éxito y fidelidad): [048](../backlog/048-seguimiento-linux-release-y-benchmark.md).
- Optimización del event loop (`on_schedule_message_pump_work`), dirty rects y zero-copy: se miden antes de tocarse.

## Dependencias y supuestos

- CEF fijado: crate `cef = "=154.5.0"` (`154.5.0+154.0.34`), binario `cef_binary_154.0.34+g14c5a08+chromium-154.0.8037.98_linux64_minimal`, Linux 6.8 x86_64.
- El sandbox de Linux funciona como usuario no-root con user namespaces (el `chrome-sandbox` no es setuid). Si una distribución los desactiva, el sandbox falla de forma explícita; nunca se pasa `--no-sandbox`.
- La spec 003 (S2) aporta el contrato; los E2E S2 son la regresión.

## Requerimientos

| ID | Requerimiento | Gate verificable | Parte | Estado |
| --- | --- | --- | --- | --- |
| F39 | Paquete base Ubuntu | Bundle reproducible y smoke local y en contenedores con sandbox activo | B | verificado para el paquete base; escritorio en Ubuntu limpio y AppArmor real en la [048](../backlog/048-seguimiento-linux-release-y-benchmark.md) |
| F40 | Windows desktop | Bootstrap sandbox CEF, input sin foco global, empaquetado y actualización | — | movido a la [028](028-windows-y-macos.md) (2026-12-06) |
| F41 | macOS desktop | App/helper bundles, NSApplication, sandbox configurado, firma/notarización | — | movido a la [028](028-windows-y-macos.md) (2026-12-06) |
| F42 | Linux servicio | Sin observador; misma API y evidencia que desktop | A | verificado (serve y `--service`) |
| F43 | Linux headless nativo | Ejecutar sin DISPLAY ni WAYLAND_DISPLAY ni Xvfb; renderer/sandbox/PNG/E2E correctos | A | verificado |
| F44 | Recuperación | Renderer crash afecta espacio correspondiente; reporta error y permite recrear | A | verificado |
| F45 | Perfiles persistentes opt-in | Cifrado de secretos del SO, locking, exportación autorizada y versión de perfil | — | movido a la [020](../backlog/020-perfiles-de-sesion-persistentes.md) (2026-12-06; locking ya existe por F53) |
| F46 | Actualización firmada local | Verificar firma y artefacto, aplicar y hacer rollback | B | núcleo Linux verificado; canal de publicación en la [048](../backlog/048-seguimiento-linux-release-y-benchmark.md), Windows/macOS en la [028](028-windows-y-macos.md) |
| F47 | Limpieza y retención | Cuotas de memoria/disco/frames, cierre sin procesos huérfanos | A | verificado en disco y procesos; ver límites |
| F48 | Benchmark base reproducible | Reporte de latencia, CPU y RSS/PSS con corpus y scripts | A | verificado para recursos; tokens, éxito y fidelidad en la [048](../backlog/048-seguimiento-linux-release-y-benchmark.md) |

## Criterios de aceptación — Parte A

- [x] **F43-1** Sin `DISPLAY`/`WAYLAND_DISPLAY`/Xvfb, `serve` y `--service` arrancan, y `capabilities.display.mode` es `headless` (`source:"auto"`); `--headless` y `NAUTAZ_HEADLESS=1` lo fuerzan; `NAUTAZ_HEADLESS=0` sin display falla con `DISPLAY_REQUIRED`.
- [x] **F43-2** Ningún proceso del árbol abre un socket X11/Wayland; ningún helper corre con `--no-sandbox` o `--single-process`; los renderers tienen seccomp-bpf (`Seccomp: 2`) y PID namespace propio; no se ejecuta como root.
- [x] **F43-3** Se renderizan CSS, canvas 2D y fuentes (píxeles comprobados en el PNG); la captura tiene el tamaño del viewport; input, `snapshot` y `wait` funcionan; WebGL está disponible por SwiftShader.
- [x] **F43-4** `e2e_s2.py` pasa completo en headless y con display.
- [x] **F42-1** `nautaz cli` contra el daemon headless funciona; la API es la misma en los dos modos (misma suite S2).
- [x] **F44-1** Con dos espacios, matar un renderer deja en `crashed` solo su espacio; ese espacio da `RENDERER_CRASHED`, el otro sigue `loaded` y responde a probes; `navigate` recupera el espacio y un espacio cerrado se puede recrear; el daemon sobrevive.
- [x] **F47-1** Cuotas de disco: `screenshot`, `act` con captura, `plan` con captura, `evidence export`/`start captureFrames` y `record start` (que reserva su `maxBytes`) devuelven `QUOTA_EXCEEDED` con `scope`/`usedBytes`/`limitBytes` sin llegar al motor.
- [x] **F47-2** `nautaz artifacts usage|prune` (opt-in, sin daemon) poda por edad y por tamaño, el más antiguo primero, por unidades (captura, grabación con sidecar, bundle de evidencia), protege lo modificado hace menos de 60 s, admite `--dry-run` y nunca toca `downloads/` ni `uploads/` ni sigue symlinks.
- [x] **F47-3** Sin procesos huérfanos tras `shutdown`, SIGTERM (salida 0, perfil temporal y socket borrados) y la muerte del padre de `--service` (EOF en stdin); tras SIGKILL del navegador tampoco quedan helpers.
- [x] **F48-1** `bench/perf.py` mide latencia por comando (RTT y motor), CPU y RSS/PSS del árbol, headless frente a display, 1 y 4 espacios, con fallos incluidos y JSON reproducible.

## Criterios de aceptación — Parte B (alcance cerrado)

- [x] **F39-base** Bundle y `.deb` reproducibles al reempaquetar el mismo binario; smoke local y en contenedores Ubuntu 22.04/24.04 con el sandbox activo bajo las condiciones registradas. No demuestra AppArmor ni escritorio en Ubuntu limpio.
- [x] **F46-local** Verificación de firma y del artefacto, instalación y rollback con bundles reales y claves de prueba; no demuestra publicación firmada.
- [x] **Distribución base** SBOM e informe de licencias generados y `cargo deny` en verde en la verificación registrada.

## TDD

Lógica crítica con TDD (tests en el mismo cambio que la implementación; se comprobó que fallan con mutaciones del código: orden de poda invertido, `>=`→`>` en la cuota y autodetección invertida dan 6 tests en rojo):

1. `display::f43_flag_wins_over_env_and_env_values_parse`, `f43_auto_uses_display_when_x_is_present_and_headless_otherwise`, `f43_explicit_requests_and_desktop_ui_are_checked`, `f43_headless_switches_never_disable_the_sandbox`.
2. `retention::f47_quota_policy_defaults_env_and_errors`, `f47_quota_rejects_writes_at_or_over_the_limit`, `f47_quota_reserves_the_recording_budget_and_zero_is_unlimited`, `f47_prune_by_age_keeps_recent_and_guarded_units`, `f47_prune_by_size_deletes_oldest_first_until_it_fits`, `f47_prune_without_limits_deletes_nothing`, `f47_scan_groups_units_and_ignores_downloads_uploads_and_symlinks`.
3. `host::f47_artifact_write_classifies_disk_writers`, `f47_host_engine_refuses_writes_over_quota_without_calling_the_engine`.
4. `artifacts::f47_artifacts_prune_requires_an_explicit_limit` y `--headless` en `f16_serve_and_cli_argument_parsing`.

El resto (bootstrap CEF, señales, aislamiento) se valida con E2E real.

## Progreso

| Fecha | Trabajo | Estado | Evidencia |
| --- | --- | --- | --- |
| 2026-11-14 | Promoción a activa; división Parte A (Linux) / Parte B (Windows/macOS/release) | hecho | Esta spec |
| 2026-11-14 | F43 headless nativo | verificado | Sin flags CEF falla: `Missing X server or $DISPLAY` en `ozone_platform_x11`. Con `--ozone-platform=headless` arranca, pero ANGLE/EGL intenta abrir X y el proceso GPU sale en bucle; con `--use-angle=swiftshader` no hay errores. Ambos switches se añaden en `OnBeforeCommandLineProcessing` (`HostApp`); Chromium los propaga a los helpers. `e2e_s3_linux.py` sección F43 17/17; `e2e_s2.py --headless` 171/171; `smoke.py` headless PASS |
| 2026-11-14 | F42 servicio sin observador | verificado | `serve`/`--service` headless con la misma suite S2 (171/171) y `nautaz cli` (1/1 en `e2e_s3_linux.py`); `capabilities.display`/`artifacts` añadidos por `HostEngine` en los dos transportes |
| 2026-11-14 | F44 aislamiento de crash | verificado | `e2e_s3_linux.py` sección F44 8/8 con dos espacios (y un tercero abierto) |
| 2026-11-14 | F47 cuotas, retención y huérfanos | verificado con 1 GAP | `e2e_s3_linux.py` secciones F47 20/20 + 1 GAP (SIGKILL deja el perfil temporal) |
| 2026-11-14 | F48 latencia/CPU/RSS | parcial | `bench/perf.py`, `bench/results/2026-11-14-s3-perf.json`, [resultados](../../docs/benchmarks-s3-perf.md) |
| 2026-11-14 | F46 núcleo: crate `nautaz-update` y `nautaz update keygen\|manifest\|sign\|verify\|apply\|rollback\|status` | verificado en Linux | TDD: 18 tests en rojo con `todo!()` antes de implementar y 11 más para el install; 35 tests en verde. `cargo mutants` sobre policy/manifest/version/artifact: 92 mutantes, 76 detectados, 13 inviables, 3 sin detectar (2 equivalentes; el tercero añadió el test `1.0.0-0`, y version.rs queda 26/26). `e2e_s3_update.py` 29/29 con bundles reales y claves generadas en la prueba |
| 2026-11-14 | Defecto F46 hallado por el E2E | corregido | `apply` lanzado desde el bundle viejo heredaba `LD_LIBRARY_PATH=<viejo>/lib/nautaz` y un 0.3.0 sin `libcef.so` pasaba el health check. Test de regresión `f46_health_check_does_not_inherit_the_old_bundle_library_path` (rojo antes del arreglo) |
| 2026-11-14 | F39 bundle y `.deb` (`scripts/package-linux.sh`) | parcial | `tar.gz` 187,6 MB y `.deb` 187,4 MB; reempaquetar el mismo commit da bytes idénticos. `smoke-linux-package.sh` 10/10; `e2e_s3_linux.py` con el lanzador empaquetado y sin `LD_LIBRARY_PATH`: 46 PASS / 0 FAIL / 1 GAP; contenedores `ubuntu:24.04` y `ubuntu:22.04` (`seccomp=unconfined`, usuario sin privilegios): 6/6 cada uno; con el seccomp por defecto de Docker Chromium aborta en vez de correr sin sandbox (2/6, esperado) |
| 2026-11-14 | Defecto F39 hallado en 24.04 | corregido | `libasound2` virtual resuelto con `liboss4-salsa-asound2` (`undefined symbol: snd_device_name_get_hint`); `Depends` con los nombres `t64` primero |
| 2026-11-14 | Distribución: SBOM, licencias y CVE | verificado en local | `scripts/third_party.py`: CycloneDX 1.5 determinista (159 componentes, 149 crates + CEF, Chromium, libvpx, libwebm) e informe con 114 textos de licencia; `scripts/audit.sh` (`cargo deny` 0.20.2): advisories, bans, licenses y sources ok tras actualizar `clipboard-win` 5.4.1 (yanked) y documentar `RUSTSEC-2026-0192` (solo `desktop`) |
| 2026-11-14 | CI: `release-linux`, `platforms` (Windows/macOS/Ubuntu), `supply-chain`, `libvpx-source-build` | sin ejecutar | `actionlint` y `shellcheck` sin errores en local; ningún workflow se ha ejecutado en GitHub (`platforms` sigue en la 028 desde 2026-12-06) |
| 2026-12-06 | División: Windows/macOS (F40, F41, F46 Windows/macOS, firma/notarización, `platforms`, Slice X) a la [028](028-windows-y-macos.md); F45 a la [020](../backlog/020-perfiles-de-sesion-persistentes.md) | hecho | Regla 6 de `nautaz-specs`; en la 004 quedan resto de F39, canal de F46 y resto de F48 |
| 2026-12-08 | Cierre del alcance Linux verificado; resto de F39/F46/F48 separado | hecho | [048](../backlog/048-seguimiento-linux-release-y-benchmark.md); sin nueva ejecución de runtime para este cambio documental |

## Evidencia (Parte A)

Commits en la rama `spec004-linux`; binario `cargo build --locked --features cef-engine` (debug).

- `cargo test --locked`: 183 = 93 raíz + 2 arquitectura + 3 contrato + 13 interfaces + 20 protocolo + 49 runtime + 3 theme (nuevos: 13 runtime, 1 interfaces). `cargo check --locked --features cef-check,desktop` pasa.
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_linux.py $PWD/target/debug/nautaz`: **46 PASS / 0 FAIL / 1 GAP**.
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2.py $PWD/target/debug/nautaz --headless`: **171/171**.
- Regresión con display (`DISPLAY=:0`, sin Xephyr): `e2e_s2.py` 171/171, `smoke.py` PASS; `e2e_s2_cli.py` 30/30, `e2e_s2_evidence.py` 21/21 y `e2e_s2_capture.py` 13/13 (estos tres sobre el binario previo al `cargo fmt`, mismo código).
- WebGL headless: `ANGLE (Google, Vulkan 1.3.0 (SwiftShader Device (Subzero)), SwiftShader driver)`.
- Rendimiento (`bench/perf.py --runs 3 --spaces 1,4`, 8 páginas del corpus, 1280×800): latencias iguales en los dos modos (`screenshot` ~165 ms, `snapshot` 6–10 ms, `status` 0,6 ms de mediana); headless usa ~50 % más CPU (3,6 s frente a 2,4 s con 1 espacio; 14,0 s frente a 9,4 s con 4) por el GL por software; RSS pico similar (~932 MB con 1 espacio; 1423 frente a 1365 MB con 4). Fallos incluidos: 3 clics por corrida y espacio (`TARGET_OBSCURED` en `/consent`, `STALE_REFERENCE` en `/app`, `COMMAND_ERROR` en `/long`), idénticos en los dos modos.

### Límites conocidos (Parte A)

- El modo desktop (egui) no pasa por `HostEngine`: sin cuotas de disco ni `capabilities.display` en ese modo.
- La cuota se comprueba antes de cada escritura: una sola escritura puede superarla en su propio tamaño (las grabaciones reservan `maxBytes`). `plan` solo se comprueba si contiene una captura. Las descargas siguen con su cuota F35 propia.
- SIGKILL del navegador no puede borrar el perfil temporal (GAP registrado); los helpers sí terminan.
- Cuotas de memoria/frames: siguen siendo los límites acotados existentes (frame más nuevo, `maxFrames`/`maxFrameBytes` de evidencia, cola de grabación de 4 frames); no se añadió una cuota global de RAM.
- En headless solo se ejecutaron `e2e_s2.py`, `smoke.py` y `e2e_s3_linux.py`; el resto de E2E S2 (MCP, Gherkin, grabación, etc.) no se ha corrido en headless.
- Sesiones solo Wayland usan headless; la ventana desktop requiere X11.

## Evidencia (Parte B, Linux)

Rama `spec004-release`; binario `cargo build --release --locked --features cef-engine,recording`. Guía: [docs/release-linux.md](../../docs/release-linux.md).

- `cargo test --locked`: 223 = 98 raíz + 2 arquitectura + 3 contrato + 13 interfaces + 20 protocolo + 49 runtime + 3 theme + 35 update.
- `scripts/package-linux.sh --features cef-engine,recording`: `nautaz-0.1.0-linux-x86_64.tar.gz` y `nautaz_0.1.0_amd64.deb`; `libcef.so` con `strip --strip-debug` (1,45 GB → 465 MB).
- `env -u DISPLAY -u WAYLAND_DISPLAY scripts/smoke-linux-package.sh <tar.gz>`: 10 PASS / 0 FAIL (checksums, sin setuid, SBOM, licencias, `nautaz-healthcheck`, `smoke.py` con el lanzador y entorno vacío).
- `e2e_s3_linux.py` contra `bin/nautaz` del bundle extraído, sin `LD_LIBRARY_PATH`: 46 PASS / 0 FAIL / 1 GAP (el mismo GAP de SIGKILL).
- `scripts/smoke-linux-docker.sh`: `ubuntu:24.04` 6/6 y `ubuntu:22.04` 6/6 (`.deb` por apt con `Depends` y `tar.gz`); con `--seccomp default`, 2/6 y Chromium aborta (helper SUID mal configurado en el `tar.gz`; zygote sin `CAP_SYS_ADMIN` en el `.deb`).
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_update.py <tar.gz>`: 29 PASS / 0 FAIL.
- `scripts/audit.sh`: `advisories ok, bans ok, licenses ok, sources ok`; 149 crates con metadato de licencia.

### Límites conocidos (Parte B, Linux)

- Los contenedores comparten el kernel del host (22.04, `apparmor_restrict_unprivileged_userns=0`) y no tienen AppArmor: no prueban la restricción de 24.04 ni el perfil del `postinst`. Tampoco hay escritorio X11/Wayland.
- Reproducibilidad comprobada al reempaquetar el mismo binario en el mismo commit; el binario Rust entre máquinas no.
- El manifiesto F46 no caduca; el canal de publicación y la custodia de la clave real no existen todavía.
- El layout de actualización con symlinks es solo Unix.

## Riesgos y seguimiento

- **GL por software en headless.** SwiftShader cuesta ~50 % más CPU. Decidir si se prueba `--use-angle=vulkan` con GPU real o EGL sin X (surfaceless) en una máquina con GPU disponible.
- **User namespaces.** Distribuciones que los restringen (AppArmor de Ubuntu 24.04 para binarios no confinados) pueden romper el sandbox; el paquete Linux de la Parte B debe declararlo o instalar `chrome-sandbox` setuid.
- **Cuota por defecto.** 2 GiB total / 1 GiB grabaciones / 512 MiB evidencia (spec 019, 2026-12-06: 6 GiB / 4 GiB para que quepa una grabación de 2 h); ajustable por `NAUTAZ_QUOTA_*_BYTES` (`0` = sin límite).
- **Seguimiento de Linux:** los requisitos de escritorio Ubuntu, canal firmado y benchmark ampliado quedan en la [048](../backlog/048-seguimiento-linux-release-y-benchmark.md).

## Matriz de plataformas (plan original)

| Plataforma | Primer target | Bloqueo en código S1 | Trabajo para habilitar |
| --- | --- | --- | --- |
| Ubuntu 24.04 x86_64 | Primero | Runtime no probado | SDK CEF + dependencias, loader, sandbox, display, smoke |

Las filas Windows 11 x86_64, macOS Apple Silicon/Intel y ARM64 están en la [spec 028](028-windows-y-macos.md).

No basta con que Rust compile para otro target. Los archivos CEF, sandbox, helpers y event loops cambian por plataforma. No eliminar los errores explícitos de S1 antes de completar pruebas nativas.

## PoC obligatorio de headless

1. Fijar versión exacta CEF/Chromium, commit del binding y plataforma.
2. Crear browser offscreen en servicio, sin compositor UI.
3. Probar lanzamiento en proceso no-root sin variables DISPLAY/WAYLAND_DISPLAY. Investigar opciones Ozone/headless soportadas por esa distribución: no asumir que un flag de Chrome funciona igual en CEF.
4. Verificar sandbox activo y límites de recursos; navegar fixture con JS/CSS/fuentes/canvas/WebGL según capacidades.
5. Obtener screenshot, input, AX, red, video y métricas; comparar con modo desktop. Documentar diferencias de GPU/visibility/timing.
6. Si no funciona, mantener backend Linux+Xvfb como fallback explícito y abrir decisión entre ajustar integración CEF o construir un target headless Chromium empotrado propio. No sustituir silenciosamente por Chrome del sistema.

**Resultado del PoC (2026-11-14, Linux x86_64, CEF 154.0.34/Chromium 154.0.8037.98):** pasa. El browser offscreen arranca sin `DISPLAY`/`WAYLAND_DISPLAY`/Xvfb con `--ozone-platform=headless` y `--use-angle=swiftshader`, sandbox activo y no-root; captura, input, snapshot, `wait`, canvas, fuentes y WebGL (SwiftShader) funcionan y `e2e_s2.py` pasa 171/171 en headless. Diferencia medida frente a display: ~50 % más CPU por GL por software, latencias y RSS similares. No probado en headless: vídeo (feature `recording`) y AX nativo (el snapshot es DOM). Evidencia en la sección "Evidencia (Parte A)".

El release que anuncie “headless nativo” queda bloqueado si este PoC falla. Un servicio sin monitor con Xvfb puede distribuirse como modo alternativo identificado, pero no satisface por sí solo ese término.

## Optimización por evidencia (plan original)

### Event loop y scheduling

S1 sondea periódicamente. Reemplazarlo por integración de `on_schedule_message_pump_work` con deadlines monotónicos y wake del event loop; fairness entre UI/control/render. Sin busy loop permanente y sin sleeps arbitrarios de larga duración. El comando `cancel` debe tener prioridad. Medir cola, tiempo de ejecución y tiempo total por separado.

Para N espacios: cuotas de concurrencia; espacios en medición no se suspenden automáticamente; previews de mosaicos fuera de vista sí pueden reducirse sin modificar el viewport. Suspensión explícita debe advertir que afecta JS/timers/mediciones y no es válida durante una prueba temporal.

### Render y memoria

Primero asegurar corrección del pipeline CPU BGRA. Instrumentar copias por frame y bytes/s. A 1280×800, un frame de cuatro bytes/píxel ocupa 4.096.000 bytes antes de compresión; ocho espacios a 30 fps exceden 983 MB/s si se copian todos completos una vez. No confundir menor tamaño PNG con menor coste del framebuffer.

Optimizar dirty rectangles, reutilizar buffers y evitar BGRA→RGBA en cada presentación si el compositor admite BGRA. Luego importar texturas compartidas con los mecanismos disponibles en Linux según CEF/wgpu (D3D e IOSurface/Metal: [028](028-windows-y-macos.md)). Validar synchronization fences, ownership y cierre; nunca reutilizar handles expirados. No afirmar zero-copy hasta instrumentar las copias reales.

El frame más nuevo reemplaza pendientes. Grabación necesita otra cola bounded y política explícita de dropping; no puede bloquear el hilo CEF. PNG/video y escritura van a workers con snapshots de datos inmutables. No retener el mutex del estado durante encoding o I/O.

### Motor mínimo

No desactivar por defecto JS, imágenes, CSS, fuentes, WebGL, accesibilidad, site isolation o sandbox para mejorar números. Modos de bloqueo de recursos son opt-in y se etiquetan como semánticamente distintos. Mantener builds debug/release separados. Auditar flags y el runtime distribuido con pruebas de funcionalidades.

Construcción custom de Chromium/CEF solo si el perfil demuestra un ahorro material que compensa seguridad/mantenimiento. ADR adicional debe indicar componente eliminado, bytes/RSS/latencia ganados, webs afectadas, actualización upstream y tests que detectan regresiones.

## Rendimiento y metodología (plan original)

Usar los presupuestos de `001-arquitectura.md`; primero medir baseline, después fijar gates definitivos. Corpus mínimo:

- HTML estático, formulario React controlado, SPA con router, tabla 1000 filas.
- Iframe cross-origin y OOPIF, shadow DOM abierto, canvas, redirecciones, errores TLS.
- Streaming/WebSocket, heavy JS, WebGL y fonts.
- 1/4/8 espacios; resize/DPR; CPU-only y GPU cuando esté soportado.

Comparar versiones del mismo producto antes/después y, si procede, herramientas externas con mismo modelo, mismo presupuesto, misma tarea y criterio de éxito. Incluir fallos, reintentos y flaky rate. No llamar “mejor que ego-lite” a una inferencia sobre arquitectura.

| Métrica | Definición |
| --- | --- |
| Control latency | Recepción→aceptación motor, con cola aparte |
| Visual latency | Acción→frame presentado del efecto observado |
| End-to-end | Solicitud de negocio→aserción cumplida |
| Memoria | RSS por proceso y agregado; PSS cuando disponible; GPU aparte |
| CPU | Tiempo de CPU acumulado / ventana; normalización documentada |
| Tokens | Tokenizer/modelo exactos, catálogo/skill/input/output/imágenes incluidos |
| Éxito | Aserciones independientes; no autocalificación del agente |
| Estabilidad | Repeticiones por tarea y tasa de fallo; intervalo de confianza |

## Diseño UI (plan original)

Mosaico de observación, sin controles de navegador en tarjetas. Paleta neutra cálida, grafito y verde de estado, contraste legible, tipografía del sistema o licenciada. Jerarquía: espacio/tarea, fase, viewport, superficie y error contextual. Nada de degradados obligatorios ni morado ornamental.

Compositor conserva aspect ratio, permite foco visual de un espacio y vuelve a mosaico; no cambia el foco de input de la página por observar. Estado loading/failed/recording visible sin depender solo de color. Escalado HiDPI correcto, textos de UI localizables y navegación accesible en controles de la aplicación. El cursor del agente mantiene coordenadas CSS; transformar para DPR/zoom/escala de tarjeta. Preview debe mostrar antigüedad si deja de actualizar.

La fidelidad E2E compara solo contenido de página con su configuración declarada. Las sombras, títulos y cursor de la UI no forman parte de screenshot de página salvo exportación explícita.

## Distribución y comercialización (plan original)

- Fijar versiones y guardar lockfile, checksums del SDK y manifest del bundle; no descargar dependencias arbitrarias en startup del cliente.
- Generar SBOM SPDX/CycloneDX de crates, SDK, recursos y codecs. Revisar licencias directas/transitivas; conservar notices.
- Documentar licencia del código propio y de assets/font. Que un SDK permita venta no elimina condiciones de terceros.
- Windows/macOS (firma, instalador, notarización): [spec 028](028-windows-y-macos.md).
- Linux: paquete/bundle con dependencias del SO declaradas; sandbox funcional como usuario no-root.
- Política CVE: seguimiento Chromium/CEF, severidad, plazo de actualización definido por el equipo, test de regresión y rollback.
- Artefactos con retención configurable; no telemetría de páginas/credenciales por defecto. Logs de diagnóstico opt-in y redactados.

## Casos de uso de aceptación (plan original)

**UC12 instalación:** máquina sin Chrome instala el producto, crea espacio, navega y captura sin descarga de navegador externo. **UC13 servidor:** CI sin escritorio ejecuta suite, devuelve reports y termina sin procesos huérfanos. **UC14 upgrade:** nueva versión verifica firma y conserva perfil opt-in compatible; rollback manejado. **UC15 saturación:** al exceder cuotas devuelve BUSY/RESOURCE_LIMIT y mantiene UI/control responsivos.

## Secuencia incremental (plan original)

1. Cerrar gate S1 en Linux, sandbox y smoke real.
2. Integrar scheduler/observación semántica S2; el bootstrap Windows/macOS sigue en la [028](028-windows-y-macos.md).
3. Resolver headless nativo antes de prometer soporte servidor sin display.
4. Completar Gherkin, grabación, métricas y MCP por lotes de funcionalidades.
5. Medir corpus; optimizar bottlenecks, no reescribir componentes sin evidencia.
6. Firmar/empacar, validar en máquinas limpias y publicar únicamente capacidades comprobadas.
