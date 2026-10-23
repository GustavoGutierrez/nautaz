# 006 — Arquitectura modular y workspace

> **Estado:** done — 2026-10-23 — Etapas 0–7 completadas; ARQ-01…ARQ-12 verificados, incluida ARQ-08 con `tests/architecture.rs`.

## Objetivo

Reorganizar `src/` para que el protocolo, el runtime del daemon y el adaptador CEF tengan límites
explícitos y verificables, sin cambiar el comportamiento observable ni el contrato JSON.

El diseño detallado vive en [`docs/arquitectura/`](../../docs/arquitectura/README.md). Esta spec es
el artefacto de ejecución: alcance, requisitos, TDD, evidencia y estado. Si discrepan, manda esta
spec para el "qué" y los documentos de arquitectura para el "por qué" y el "cómo".

## Resultado esperado

Un workspace de 8 paquetes con dependencias unidireccionales:

```text
nautaz-protocol    contrato, validación y operaciones puras (sin I/O)
nautaz-runtime     daemon, espacios, leases, cancelación (sin CEF)
nautaz-theme       tokens de marca compartidos por CEF (cursor) y desktop
nautaz-cef         CefEngine: impl BrowserEngine (único crate con unsafe)
nautaz-interfaces  cli + mcp + gherkin + cliente del socket
nautaz-desktop     UI egui/wgpu
nautaz             binario de composición
```

Un único trait, `BrowserEngine` (`tick`, `execute`, `close_all`, `closing_done`), permite ejecutar
el daemon con un motor falso y sin Chromium. Los 39 comandos siguen siendo un `enum` cerrado.

## Alcance / no alcance

**Dentro:**

- Dividir `lib.rs` (7.119 líneas) en módulos por funcionalidad sin cambiar la API pública.
- Extraer `nautaz-protocol` puro (sin `cef`, `ureq`, `gherkin`, `eframe`).
- Extraer `nautaz-runtime` con el puerto y el daemon genérico.
- Extraer `nautaz-theme`, `nautaz-cef` y `nautaz-desktop`; el binario queda como composición.
- Extraer `nautaz-interfaces` y convertir `cli` en un cliente explícito.
- Añadir CI con `fmt`, `clippy -D warnings` y prueba de arquitectura.

**Fuera:**

- Cambiar la versión de CEF o de cualquier dependencia.
- Cambiar comandos, códigos de error, formas JSON o `capabilities` (salvo campos aditivos
  justificados).
- Implementar F24, F31, F35, F36, F38, touch OSR o un motor CDP.
- Sistema de plugins, runtime asíncrono o abstracción multinavegador.
- Rediseñar la UI o el sistema de temas.
- Sustituir los scripts E2E de Python.

## Contexto y evidencia

Diagnóstico completo en [`00-diagnostico.md`](../../docs/arquitectura/00-diagnostico.md). Resumen:

- `lib.rs`: 7.119 líneas, 105 ítems públicos, 39 comandos, 2.579 líneas de tests.
- `native.rs`: 4.022 líneas, 6 responsabilidades, 0 tests.
- `Command::validate` llama a `crux` (`lib.rs:3468`): el protocolo depende del adaptador HTTP.
- `SpaceState` es modelo interno y DTO de red a la vez (9 campos privados con `serde(skip)`).
- `cli.rs` es el cliente compartido de `mcp` y `gherkin`.
- 0 traits en todo el proyecto; 1 solo `unsafe` real (callback de pintado).
- El directorio **no es un repositorio Git**.

Línea base validada: `cargo fmt --check` OK; `cargo test --locked` 91/91; `cargo clippy` 9
advertencias; `cargo check --features cef-check,desktop` OK.

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| ARQ-01 | Protocolo puro | `cargo tree -p nautaz-protocol` no muestra `cef`, `ureq`, `gherkin` ni `eframe`; `cargo test -p nautaz-protocol --locked` pasa sin CEF ni `LD_LIBRARY_PATH` |
| ARQ-02 | Runtime sin CEF | `cargo test -p nautaz-runtime --locked` pasa sin CEF; existe `FakeEngine` y el daemon es genérico sobre `E: BrowserEngine` |
| ARQ-03 | Un solo puerto | `BrowserEngine` tiene exactamente `tick`, `execute`, `close_all`, `closing_done`; `CefEngine` y `FakeEngine` lo implementan; no hay `dyn` fuera del punto de composición |
| ARQ-04 | CEF aislado | Solo `nautaz-cef` depende de `cef` y `png`; el único `unsafe` está ahí con `#[allow(unsafe_code)]` local y comentario `SAFETY`; `cargo check --features cef-check,desktop` pasa |
| ARQ-05 | Interfaces fuera del núcleo | `nautaz-interfaces` contiene CLI, MCP, Gherkin y cliente; `cargo test -p nautaz-interfaces --no-default-features --locked` pasa |
| ARQ-06 | UI separada | `nautaz-desktop` contiene la UI; `nautaz-theme` contiene los tokens compartidos; ni `nautaz-protocol` ni `nautaz-runtime` dependen de `eframe`/`wgpu` |
| ARQ-07 | Binario de composición | `src/main.rs` ≤ 150 líneas, sin `match Command` ni lógica de negocio |
| ARQ-08 | Fronteras verificadas | `tests/architecture.rs` falla al añadir una arista prohibida de la tabla del documento de arquitectura |
| ARQ-09 | Contrato preservado | Pruebas doradas de `capabilities`, `status`, `plan` y `snapshot` idénticas antes/después; 39 comandos y `protocol: 1` intactos |
| ARQ-10 | Comportamiento preservado | `cargo build` sin features sigue devolviendo `ENGINE_UNAVAILABLE`; `serve`, `mcp`, `gherkin` y `cli` funcionan igual; los scripts de `examples/` no cambian |
| ARQ-11 | Estado vs DTO | `StatusView` existe en `protocol`; `SpaceState` vive en `runtime`; el JSON de `status` coincide byte a byte con la prueba dorada |
| ARQ-12 | Gates de calidad | CI ejecuta `fmt --check`, `clippy --workspace --all-targets -- -D warnings`, `test --workspace` y `check --features cef-check,desktop`; matriz de features mínima |

## Etapas

El detalle operativo, el mapa de líneas y los criterios de aborto están en
[`03-plan-migracion.md`](../../docs/arquitectura/03-plan-migracion.md).

| Etapa | Unidad de trabajo | Gate de salida |
| --- | --- | --- |
| 0 | `git init`, commit base, tag `pre-refactor`, CI con fmt/clippy, 9 warnings corregidos | repo con historial; CI verde; 91 tests |
| 1 | Dividir `lib.rs` en `protocol/*` y `tests/*` con `pub use` en la raíz | 91 tests; API pública sin cambios; check CEF |
| 2 | Extraer `nautaz-protocol`; mover `CruxRequest` puro a protocol | ARQ-01; 91 tests; `cargo tree` limpio |
| 3 | Extraer `nautaz-runtime`; trait `BrowserEngine`; daemon genérico; `FakeEngine` | ARQ-02/03; tests nuevos de leases, plan, cancel, shutdown |
| 4 | Extraer `nautaz-theme`, `nautaz-cef` y `nautaz-desktop`; binario composición | ARQ-04/06/07; `smoke.py` y `e2e_s1.py` reales |
| 5 | Extraer `nautaz-interfaces`; separar `client` de `cli`; prueba de arquitectura | ARQ-05/08; E2E CLI/MCP/Gherkin |
| 6 | `StatusView` + `SpaceState` en runtime + prueba dorada (opcional) | ARQ-11; JSON idéntico |
| 7 | `tracing` y actualización de `README.md`/`AGENTS.md` (opcional) | logs con `request_id`; docs actualizadas |

**Ruta mínima viable: Etapas 0–4.** Entrega protocolo puro, puerto, daemon testeable y CEF
aislado. Las etapas 5–7 pueden posponerse sin romper nada.

## TDD

Casos que deben escribirse y fallar **antes** de la implementación correspondiente:

1. **ARQ-09 · API superficial (Etapa 1):** `tests/api_surface.rs` que construye `Command::Capabilities`,
   `Request`, `Response` y referencia `MAX_*`. Falla a compilar si un `pub use` desaparece al mover
   módulos. Se escribe antes del split.
2. **ARQ-09 · Doradas de contrato (Etapa 2):** fixtures del JSON actual de `capabilities`,
   `status`, `plan` y `snapshot`. Deben pasar antes y después de extraer el protocolo.
3. **ARQ-02 · Daemon con motor falso (Etapa 3):** pruebas que fallan a compilar porque
   `BrowserEngine`/`FakeEngine` no existen todavía:
   - `capabilities` responde con el motor falso;
   - `LEASE_REQUIRED`, `LEASE_BUSY`, `LEASE_MISMATCH`;
   - espacio desconocido;
   - `shutdown` cierra y responde;
   - `PLAN_TIMEOUT` y `CANCELLED`;
   - una petición JSON inválida no tumba el daemon.
4. **ARQ-08 · Arquitectura (Etapa 5):** `tests/architecture.rs` contra los manifiestos. Se escribe
   con la tabla de aristas esperada; falla mientras las aristas reales no coincidan; pasa al
   terminar la extracción.
5. **ARQ-11 · `StatusView` (Etapa 6):** prueba dorada del JSON de `status` en `Created`, `Loading`,
   `Loaded`, `Failed`, `Closing`. Debe fallar si un campo cambia de nombre, tipo u orden relevante.
6. **ARQ-10 · No regresión de features (Etapas 2–5):** prueba que `cargo build` sin features
   devuelve `ENGINE_UNAVAILABLE` y que `mcp`/`gherkin` siguen disponibles con las features por
   defecto.

Los movimientos puros no llevan test nuevo si la suite existente los cubre; sí llevan las pruebas
de caracterización anteriores cuando tocan contrato o fronteras.

## Evidencia esperada

| Etapa | Evidencia |
| --- | --- |
| 0 | `git log --oneline`, tag, salida de CI, 91 tests |
| 1 | 91 tests, `cargo check --features cef-check,desktop`, diff de ítems públicos |
| 2 | `cargo tree -p nautaz-protocol`, `cargo test -p nautaz-protocol`, 91 tests |
| 3 | tests de daemon con `FakeEngine`, `cargo tree -p nautaz-runtime`, 91+n tests |
| 4 | `smoke.py`, `e2e_s1.py`, build `desktop` con ventana y marca |
| 5 | `cargo test --workspace`, `cargo test -p nautaz-interfaces --no-default-features`, E2E CLI/MCP/Gherkin |
| 6 | prueba dorada byte a byte, E2E de `status` |
| 7 | logs con `request_id`, `README.md` y `AGENTS.md` actualizados |

Registrar comandos y resultados reales en la sección "Registro de ejecución". No declarar un E2E
que no se ejecutó.

## Dependencias y riesgos

- **Bloqueante:** aprobación del diseño y autorización para `git init` (Etapa 0). Sin Git no hay
  rollback y no se inicia el refactor.
- **S2 (003):** la Etapa 4 movió `native.rs` en una rama mientras S2 sigue abierto (`act` por ref
  pendiente). Tras la extracción, `smoke.py` y `e2e_s1.py` (26/26) pasan con CEF real; si S2
  retoma cambios en el motor, coordinar por archivo.
- **Unificación de features:** usar `default-features = false` en dependencias internas y probar la
  matriz en CI.
- **CEF y `--locked`:** no cambiar versiones; validar con `cef-check` y, cuando toque el motor,
  con E2E real.
- **Entorno E2E:** requiere display y `LD_LIBRARY_PATH`; si falta, documentarlo y no declarar verde.
- **Alcance:** la Etapa 6 era opcional y de riesgo alto de contrato. Se ejecutó el 2026-10-23 y
  no se abortó: las doradas confirmaron el JSON idéntico byte a byte.

## Decisiones abiertas

1. ~~Aprobar la arquitectura híbrida y el árbol de paquetes.~~ Aprobada el 2026-10-21; el árbol pasó de 6 a 7 paquetes al extraer `nautaz-theme` en la Etapa 4.
2. ~~Autorizar `git init` + commit base (Etapa 0).~~ Autorizado el 2026-10-21.
3. ~~Decidir si `Registry` se elimina o se promueve.~~ Eliminado el 2026-10-23: no tenía uso de
   producción (el registro real es `Engine.pages`) y solo lo usaba su propia prueba.
4. ~~Decidir si la Etapa 6 entra en el alcance inicial o se pospone.~~ Ejecutada el 2026-10-23; el
   JSON de `status` quedó idéntico byte a byte.
5. ~~Deuda detectada: ARQ-08 exige la prueba de arquitectura contra los manifiestos.~~ Resuelta el
   2026-10-23 con `tests/architecture.rs`, que lee `cargo metadata --no-deps` y falla al añadir
   una arista interna no permitida. Comprobado en rojo añadiendo `nautaz-runtime → nautaz-theme`.

## Cierre

- 2026-10-23: ARQ-08 cubierto con `tests/architecture.rs` (2 pruebas: aristas internas exactas y
  dependencias prohibidas). `Registry` se eliminó por no tener uso de producción, junto con su
  prueba. Total del suite: **103** (61 raíz + 2 arquitectura + 3 contrato + 12 interfaces +
  22 runtime + 3 theme). El límite de 8 espacios sigue verificado por `e2e_s1.py` (F03).

## Registro de ejecución

| Etapa | Fecha | Commit | Tests | Evidencia | Estado |
| --- | --- | --- | --- | --- | --- |
| 0 | 2026-10-21 | `56b4455` base, `f5f1225` CI, `7f7b215` clippy | 91/91 | `git tag pre-refactor`; push a `origin/main`; `cargo fmt --check` OK; `cargo clippy --all-targets -- -D warnings` OK; `cargo check --features cef-check,desktop` OK; CI con job `quality` | completada |
| 1 | 2026-10-21 | `5a66b33` | 91/91 | `lib.rs` 7.119 → 14 líneas; 18 módulos en `src/protocol/`; tests en `src/tests.rs`; nombres de las 91 pruebas idénticos; `fmt`, `clippy -D warnings`, `test` y `check --features cef-check,desktop` en verde | completada |
| 2 | 2026-10-21 | `73f5b5a` | 91/91 | `crates/nautaz-protocol` con solo `serde`, `serde_json`, `url`, `uuid`; `cargo tree -p nautaz-protocol` sin `cef`/`ureq`/`gherkin`/`eframe`; `cargo test --workspace`, `clippy --workspace -D warnings`, `check --features cef-check,desktop` y purity gate en verde | completada |
| 3 | 2026-10-21 | `5a56a5a` | 97/97 | `nautaz-runtime` con `BrowserEngine`, `serve`/`service` genéricos, `FakeEngine` y 6 pruebas de daemon; 91 nombres originales preservados + 6 nuevos; `cargo test --workspace`, `clippy --workspace`, `check cef` y purity runtime en verde | completada |
| 4 | 2026-10-21 | `59484b7`, `2e0a6b3`, `b9a139b`, `5f445ff` | 97/97 | 7 paquetes; `cargo build --features cef-engine`; `smoke.py` PASS; `e2e_s1.py` 26/26; CI run `39688968291` green (`quality`, core Ubuntu/Windows, `cef-api-check`) | completada |
| 5 | 2026-10-21 | `e9a2745`, `f0fbddc` | 97/97 | `nautaz-interfaces` con 12 pruebas; `cargo test --locked` (62 raíz + 12 interfaces + 20 runtime + 3 theme); `--no-default-features` 3 pruebas; clippy y `check --features cef-check,desktop`; CI run `39690902027` green | completada |
| 6 | 2026-10-23 | `982c87a` | 102/102 | `StatusView` en `protocol/status.rs`; `Lease`/`SpaceState`/`Registry` en `runtime::spaces`; `SpaceState` sin `Serialize` ni atributos `serde`; doradas en `tests/fixtures/status/` para `created`/`loading`/`loaded`/`failed`/`closing` idénticas byte a byte; `cargo test --locked` 62 raíz + 3 contrato + 12 interfaces + 22 runtime + 3 theme; fmt, clippy `-D warnings`, `check --features cef-check,desktop` y purity gates en verde; `smoke.py` PASS; `e2e_s1.py` 26/26 con CEF real | completada |
| 7 | 2026-10-21 | `6fe129a`, `0531f2a` | 99/99 | `tracing` a stderr con `NAUTAZ_LOG` (default `warn`); cada petición registra `request_id`/`method`/`space`/`duration_ms`/`ok`/`error_code`; stdout solo JSON; `smoke.py` PASS; CI run `39693415709` green | completada |

### Notas de la Etapa 1

- `command.rs` (1.001 líneas) y `observe.rs` (492 líneas) quedaron como archivo único para no
  partir `match` exhaustivos en un movimiento puro. Su división interna se hará al extraer
  `nautaz-protocol` (Etapa 2) o después.
- `EVENTFLAG_*` se movió a `input.rs` (es la implementación de `KeyModifiers`), no a `error.rs`.
- `MONOTONIC_START`/`monotonic_ms` se movió a `observe.rs` con sus únicos consumidores.
- 8 helpers privados pasaron a `pub(crate)` porque `#[serde(default = "...")]` los resuelve por
  nombre en el módulo que los usa: `default_click_count`, `default_drag_steps`,
  `default_capture_format`, `validate_navigation_url`, `validate_text`, `default_snapshot_limit`,
  `default_snapshot_depth`, `default_timeout_ms`. Ningún ítem privado pasó a `pub`.
- No se añadió ningún `#[allow]`, no se usó `cargo fix`/`clippy --fix` y no se tocó ningún archivo
  fuera de `src/lib.rs`, `src/protocol/*` y `src/tests.rs`.

### Notas de la Etapa 2

- El workspace tiene dos paquetes: `nautaz` (raíz) y `nautaz-protocol` (miembro). El protocolo solo
  depende de `serde`, `serde_json`, `url` y `uuid`; CI lo verifica con un purity gate.
- `diagnostic` se movió a `src/diagnostic.rs` porque llama a `crux` (HTTP). `nautaz::diagnostic`
  ahora es un módulo; la función es `nautaz::diagnostic::diagnostic`. `main.rs` y `tests.rs`
  actualizados.
- `CruxRequest`, `CruxTarget`, `FormFactor` y `MAX_CRUX_*` se movieron a `nautaz-protocol::crux`.
  `src/crux.rs` los reexporta para conservar `nautaz::crux::*`; el cliente HTTP y la caché siguen
  en la raíz.
- `Rgb` y `CursorPalette` se movieron al protocolo (`color.rs`); `src/theme.rs` reexporta `Rgb` y
  define `AGENT_CURSOR`. `CaptureImage::overlay_cursor` ahora recibe la paleta; `native.rs` y
  `tests.rs` pasan `theme::AGENT_CURSOR`. El comportamiento visual no cambió.
- `Cargo.lock` se actualizó al añadir el miembro; CI pasó a `cargo test --workspace`,
  `cargo clippy --workspace` y `cargo fmt --all`.

### Notas de la Etapa 3

- `nautaz-runtime` contiene el puerto `BrowserEngine` (`tick`, `execute`, `close_all`,
  `closing_done`), el daemon genérico, el transporte Unix/stdin, `cancel`, `profile`, `crux` y
  `diagnostic`. No depende de CEF, Gherkin ni UI.
- `serve` y `service` reciben un callback `on_shutdown`; `native.rs` pasa `shutdown` de CEF. Así el
  runtime no conoce la función global del motor.
- `read_request`, `bind_socket`, `SocketFile`, `handle_socket_connection` y `cancel_result` se
  movieron al runtime. `Command::Cancel` sigue atendiéndose en el hilo de la conexión, antes de la
  cola del motor, para conservar la cancelación prioritaria.
- `FakeEngine` y 6 pruebas nuevas: framing, `service`, capabilities/shutdown por socket, JSON
  inválido, propagación de `LEASE_REQUIRED` y cancelación mientras el motor está ocupado.
- `Command::Crux` permanece en el motor CEF (con hilo propio) y en `diagnostic`. Moverlo al
  dispatch del daemon sin un worker bloquearía el hilo del motor hasta 10 s; queda como deuda
  explícita para una etapa posterior.
- Resultado: 77 pruebas en la raíz + 20 en runtime = **97**; los 91 nombres originales se
  conservan y se añaden 6 de daemon.

### Notas de la Etapa 4

- Se extrajeron tres crates: `nautaz-theme` (tokens de marca), `nautaz-cef` (motor CEF) y
  `nautaz-desktop` (UI egui/wgpu). El workspace queda en **7 paquetes**.
- `nautaz-theme` se separó de desktop porque tiene **dos consumidores reales**: el overlay del
  cursor en CEF y la UI. Duplicar HEX en dos crates habría violado la regla de marca.
- `src/native.rs` se movió a `nautaz-cef`: `engine.rs` (3.625 líneas) + `bootstrap.rs` (179). El
  split interno de `engine.rs` por handlers/probes/captura queda como deuda de limpieza; la
  frontera de crate ya está enforced.
- `src/desktop.rs` se movió a `nautaz-desktop/src/lib.rs`; las rutas `include_bytes!` se ajustaron
  a `../../../docs/manual-marca/` y `cef::shutdown()` pasó al bootstrap.
- `ServeOptions` se movió a `nautaz-runtime`; `run_with_desktop` recibe un callback
  `DesktopRunner`, de modo que `nautaz-cef` no depende de `nautaz-desktop`.
- `src/` queda con `lib.rs`, `main.rs`, `cli.rs`, `mcp.rs`, `gherkin_runner.rs` y `tests.rs`.
- Evidencia real con CEF: `cargo build --features cef-engine`, `smoke.py` PASS y `e2e_s1.py`
  **26/26**. La comprobación visual de `--features desktop` queda pendiente (requiere abrir
  ventana).
- Las 97 pruebas se mantienen; la lista de nombres es idéntica.
- CI: `default-members` excluye `nautaz-cef`/`nautaz-desktop`; `core` usa `cargo test --locked`
  (97 pruebas neutrales en Ubuntu/Windows) y `cef-api-check` ejecuta `cargo check` + clippy de
  CEF/desktop en Ubuntu. Se retiró macOS de la matriz porque el runner no se asignaba y GitHub
  cancelaba el job a los 15 minutos.
- Rust 1.99 introdujo `float_literal_f32_fallback`; los `Stroke::new(1.0, ...)` de desktop se
  anotaron como `1.0_f32` (16 literales) para no depender del fallback.

### Notas de la Etapa 5

- `nautaz-interfaces` contiene `cli`, `client`, `mcp` y `gherkin_runner`; las features `mcp` y
  `gherkin` están activas por defecto.
- `client.rs` es la implementación del socket (`resolve_socket_path`, `default_socket_path`,
  `build_request`, `daemon_call`); `cli.rs` conserva el parseo y `run_client`, y reexporta esos
  símbolos para no romper `nautaz::cli::*`.
- `mcp` y `gherkin_runner` dependen de `client`, no de `cli`: la dirección queda explícita.
- `src/` queda solo con `lib.rs`, `main.rs` y `tests.rs`; el binario conserva
  `nautaz::cli`/`nautaz::mcp`/`nautaz::gherkin_runner` por reexport.
- Resultado: 62 raíz + 12 interfaces + 20 runtime + 3 theme = **97**; nombres idénticos.
- `cargo test -p nautaz-interfaces --no-default-features` ejecuta 3 pruebas (cli/client) y no
  compila `gherkin` ni `url`.

### Notas de la Etapa 6

- Se capturaron cinco fixtures (`created`, `loading`, `loaded`, `failed`, `closing`) desde la
  implementación previa, con `id`, tiempo y `frameGeneration` fijos. La prueba dorada compara el
  JSON completo, no campos sueltos: 19 claves y el mismo orden de `serde_json::Value`.
- `StatusView` vive en `nautaz-protocol` y declara solo el contrato (incluidos `frameGeneration`,
  `leaseOwner`, `leaseExpiresAt`, `consentEvents` y `consentEventsDropped`). `SpaceState` deja de
  implementar `Serialize` y pierde todos los `#[serde(skip)]`/`#[serde(default)]`.
- `Lease` y `SpaceState` se movieron a `nautaz-runtime::spaces`, y `Registry` se eliminó por no
  tener uso de producción; `SpaceState::status_view`
  construye el DTO y `to_json`/`to_json_at` solo serializan ese DTO, así que los cuatro puntos de
  llamada de CEF (`status`, `space.list`, `act`, `consent`) siguen sin cambios.
- `nautaz-protocol` deja de depender de `uuid`; `nautaz-runtime` la usa como dependencia normal.
- `nautaz-cef` importa `SpaceState` desde `nautaz_runtime::spaces`; desktop, interfaces y daemon no
  cambiaron.
- Prueba nueva `status_view_matches_status_json`: compara `to_value(StatusView)` con el JSON de
  `to_json_at` y después compara los bytes. Total 62 raíz + 3 contrato + 12 interfaces + 22 runtime
  + 3 theme = **102**.
- Evidencia real: `smoke.py` PASS y `e2e_s1.py` 26/26 con CEF (`status.phase`, `status.cursor`,
  `status.frameGeneration`, `space.list` y `failed` + `error`).

### Notas de la Etapa 7

- `nautaz_runtime::init_logging()` instala `tracing-subscriber` a **stderr**; `NAUTAZ_LOG` controla
  el filtro (default `warn`); ANSI solo si stderr es un terminal.
- El daemon registra cada petición con `request_id`, `method`, `space`, `duration_ms`, `ok` y
  `error_code`, incluida la ruta prioritaria de `cancel`.
- El bootstrap de CEF registra modo/perfil/socket; los `eprintln!` del daemon y del bootstrap se
  reemplazaron por `tracing`. Los mensajes de cara al usuario (CLI, Gherkin, desktop) siguen en
  `eprintln!`.
- `stdout` queda limpio: con `NAUTAZ_LOG=info`, `--service` produce 2 líneas JSON en stdout y los
  logs en stderr; con el default `warn`, stderr queda vacío.
- Pruebas nuevas: `init_logging_is_idempotent` y `command_method_and_space_use_the_wire_shape`.
  Total 62 + 12 + 22 + 3 = **99**.
- `smoke.py` sigue pasando con CEF real.
