# 03 · Plan de migración

> Principio: **cada etapa termina en verde y se puede revertir con un commit**. No se mezcla
> movimiento estructural con cambio de comportamiento. La funcionalidad, el JSON y los códigos de
> error se preservan en todas las etapas.

## 0. Qué se preserva (contrato de no regresión)

- Nombres y formas JSON de los 39 comandos y de `Response`.
- Códigos de error existentes y su `message`.
- `protocol: 1` y el contenido de `capabilities` (salvo campos aditivos).
- Features públicas: `cef-engine`, `cef-check`, `desktop`; se añaden `mcp` y `gherkin` con
  `default = true` para no cambiar el comportamiento de `cargo build`.
- Rutas de artefactos: el binario sigue en `target/debug/nautaz`; los scripts de `examples/` no
  cambian.
- CEF `=154.5.0` y `Cargo.lock` con `--locked` hasta que una etapa lo justifique explícitamente.
- Los 91 tests actuales deben seguir pasando en cada etapa.

## 1. Etapas

### Etapa 0 · Red de seguridad (S, ~0,5 día)

**Objetivo:** poder revertir y detectar regresiones antes de mover una línea.

Acciones:

1. `git init` en la raíz; verificar que `.gitignore` cubre `/target/`, `/artifacts/`, `*.log`,
   `/.atl/`.
2. Commit base `chore: baseline before architecture refactor` y tag `pre-refactor`.
3. Añadir a CI (`.github/workflows/ci.yml`):
   - `cargo fmt --check`
   - `cargo clippy --workspace --all-targets --locked -- -D warnings`
   - mantener `cargo test --locked`
4. Corregir las 9 advertencias de clippy en un commit separado
   (`refactor: fix clippy warnings before restructure`).
5. Añadir `[workspace.lints]` cuando exista workspace; mientras tanto, `[lints]` en el paquete
   actual.

**Validación:** `cargo fmt --check`, `cargo clippy --all-targets --locked -- -D warnings`,
`cargo test --locked`, `cargo check --locked --features cef-check,desktop`.

**Salida:** repo con historial, CI con gates, 91 tests verdes, clippy limpio.

---

### Etapa 1 · Dividir `lib.rs` en módulos por funcionalidad (M, ~1–1,5 días)

**Objetivo:** eliminar el módulo Dios sin cambiar la API pública ni el comportamiento.

Se mantiene **un solo crate**. `lib.rs` queda como fachada de ~60 líneas con `mod` + `pub use`,
de modo que `nautaz::Command`, `nautaz::MAX_SPACES`, etc. siguen resolviendo igual.

Mapa de movimiento (líneas de la línea base):

| Rango actual | Destino | Contenido |
|---|---|---|
| 1–52 | `protocol/limits.rs` + `lib.rs` | imports y `MAX_*` |
| 53–260 | `protocol/error.rs` | `CommandError`, `unix_time_ms` |
| 263–435 | `protocol/input.rs` | `KeyModifiers`, `NamedKey`, `KeyChord`, parseo |
| 436–630 | `protocol/snapshot.rs` | `Snapshot*`, matching, presupuesto, redacción |
| 631–753 | `protocol/wait.rs` | `UrlMatchMode`, `WaitCondition` |
| 754–852 | `protocol/act.rs` | `ActAction`, `ActInclude`, `MouseButton`, `ScrollEdge`, `DragPoint` |
| 853–1631 | `protocol/plan.rs` | `PlanStep` + implementación |
| 1632–1755 | `protocol/plan.rs` | variables, interpolación, deadline, `should_stop_plan` |
| 1756–1998 | `protocol/observe/resources.rs` | `ResourceRecord/Query/Buffer` |
| 1999–2100 | `protocol/observe/console.rs` | `ConsoleMessage/Buffer` |
| 2101–2238 | `protocol/observe/redaction.rs` + `mime.rs` | redacción de URL/consola, `mime_family` |
| 2239–2322 | `protocol/consent.rs` | `ConsentEvent`, `ConsentTimeline`, validación |
| 2323–2433 | `protocol/metrics.rs` | `Metric*`, scope, `bound_resource_entries` |
| 2434–2571 | `protocol/emulation.rs` | `EmulationState`, validación, merge |
| 2572–2824 | `protocol/capture.rs` | `Capture*`, stitch, cursor |
| 2825–2847 | `protocol/command/mod.rs` | `Viewport` |
| 2848–3243 | `protocol/command/*` | `enum Command` (se parte por dominio) |
| 3244–3728 | `protocol/command/mod.rs` | `impl Command` (validate + helpers) |
| 3729–3822 | `protocol/command/mod.rs` | defaults de serde |
| 3823–3877 | `protocol/request.rs` | `Request`, `Response`, `respond` |
| 3878–3990 | `protocol/status.rs` | `Phase`, `NavigationEvent`, `SpaceState` (temporal) |
| 3990–4390 | `protocol/status.rs` | `impl SpaceState` |
| 4391–4455 | `protocol/status.rs` | `Registry` (se elimina aquí o en Etapa 3), `Frame` (se muda en Etapa 4) |
| 4456–4523 | `protocol/probes.rs` | validación de probes (puro) |
| 4524–4540 | `protocol/diagnostic.rs` | `diagnostic()` (temporal hasta Etapa 3) |
| 4541–fin | `src/tests/*` | pruebas fuera de línea con `#[path]` |

Reglas de la etapa:

- Las pruebas se mueven con su módulo, no se reescriben.
- `Registry` se elimina si sigue sin uso de producción (hoy solo lo usa su test).
- No se introduce ningún trait.
- No se toca `native.rs`, `cli.rs`, `mcp.rs`, `gherkin_runner.rs`, `crux.rs`, `profile.rs`.
- `cargo test` debe reportar exactamente 91 pruebas.

**Validación:** fmt, clippy, `cargo test --locked` (91), `cargo check --features cef-check,desktop`.

**Rollback:** `git revert` del commit de la etapa.

---

### Etapa 2 · Extraer `nautaz-protocol` (M, ~1 día)

**Objetivo:** que el contrato compile sin CEF, sin red y sin Gherkin.

Acciones:

1. Crear `crates/nautaz-protocol` con `serde`, `serde_json`, `url`, `uuid`.
2. Mover `protocol/*` completo. `Command::validate` deja de llamar a `crux`:
   - mover `CruxRequest`, `CruxTarget` y el guard de URL a `protocol/crux.rs` (puro);
   - la ejecución HTTP queda pendiente para `runtime::crux`.
3. En el paquete raíz, `pub use nautaz_protocol::*;` para conservar `nautaz::Command`, etc.
4. Eliminar `Registry` si aún existe.
5. `cargo tree -p nautaz-protocol` no debe mostrar `cef`, `ureq`, `gherkin`, `eframe`.

**Nota de compatibilidad:** el crate raíz sigue llamándose `nautaz` y su `lib.rs` reexporta el
protocolo. Los imports `nautaz::...` de `native.rs`, `desktop.rs`, `cli.rs`, `mcp.rs` y
`gherkin_runner.rs` no cambian en esta etapa.

**Validación:** 91 tests; `cargo test -p nautaz-protocol` sin CEF; `cargo check --features
cef-check,desktop`; `cargo tree` limpio.

---

### Etapa 3 · Extraer `nautaz-runtime` e introducir el puerto (L, ~2–3 días)

**Objetivo:** probar el daemon y las políticas sin Chromium. Es la etapa de mayor valor.

Acciones:

1. Crear `crates/nautaz-runtime` con `nautaz-protocol`; `ureq` opcional (`crux`).
2. Mover a runtime: `cancel.rs`, `profile.rs`, `diagnostic.rs`, `crux.rs` (como módulo).
3. Definir `BrowserEngine` (ADR-003).
4. Mover `serve_socket`, `service`, `bind_socket`, `SocketFile` a `runtime::transport` y
   `runtime::daemon`, genéricos sobre `E: BrowserEngine`.
5. En el binario, añadir un `impl BrowserEngine for native::Engine` que delegue en los métodos
   inherentes existentes. **No se mueve todavía `native.rs`.**
6. Escribir `FakeEngine` y las primeras pruebas de daemon:
   - `capabilities` responde;
   - `LEASE_REQUIRED` / `LEASE_BUSY` / `LEASE_MISMATCH`;
   - `shutdown` cierra y responde;
   - espacio desconocido;
   - `PLAN_TIMEOUT` y `CANCELLED` (con un fake que simula pasos);
   - framing: petición inválida devuelve `invalid` sin tumbar el daemon.
7. `Command::Crux` se atiende en runtime antes de llegar al motor (una sola implementación).

**Validación:** tests nuevos + 91 existentes; `cargo tree -p nautaz-runtime` sin `cef`; check CEF.

**Riesgo:** medio. El daemon actual tiene detalles de cierre (`closing_done`, deadline de 5 s) que
deben conservarse. Se copian tal cual, no se "mejoran".

---

### Etapa 4 · Extraer `nautaz-cef` y `nautaz-desktop` (L, ~2 días)

**Objetivo:** que el motor y la UI sean paquetes independientes y el binario sea composición pura.

Acciones:

1. Crear `crates/nautaz-cef` con `cef`, `png`, `nautaz-protocol`, `nautaz-runtime`.
2. Mover `src/native.rs` a `crates/nautaz-cef/src/` y partirlo por responsabilidad:
   - `engine.rs` (`CefEngine` + `impl BrowserEngine`),
   - `page.rs` (`Page`, `Surface`, `Frame`),
   - `bootstrap.rs` (init, `RunMode`, message loop, cierre),
   - `handlers/` (macros `wrap_*`),
   - `probes/`, `input.rs`, `capture.rs`, `devtools.rs`, `observation.rs`.
3. Crear `crates/nautaz-desktop` con `eframe`, `wgpu`, `nautaz-cef`, `nautaz-runtime`,
   `nautaz-protocol`; mover `desktop.rs` y `theme.rs`.
4. `main.rs` queda en ~120 líneas: parsear `Invocation`, componer motor/daemon, despachar.
5. Eliminar `mod native;` y `mod desktop;` del binario.
6. El binario conserva las features `cef-engine`, `cef-check`, `desktop`, con las mismas
   dependencias opcionales.

**Validación:** `cargo check --features cef-check,desktop`; `cargo build --features cef-engine` +
`smoke.py` + `e2e_s1.py` reales (requiere display/CEF); `cargo build --features desktop` abre
ventana con la marca; 91 tests + los nuevos.

**Riesgo:** alto en compilación, bajo en comportamiento. Es la etapa que más ayuda a compilar en
paralelo y a aislar `unsafe`.

---

### Etapa 5 · Extraer `nautaz-interfaces` (M, ~1,5 días)

**Objetivo:** sacar los adaptadores del núcleo y convertir `cli` en un cliente explícito.

Acciones:

1. Crear `crates/nautaz-interfaces` con `nautaz-protocol`, `serde_json`, `gherkin` opcional.
2. Mover `cli.rs`, `mcp.rs`, `gherkin_runner.rs`.
3. Partir `cli.rs` en:
   - `client.rs`: `Client::call(Command) -> Result<Value, CommandError>`, framing, socket por
     defecto, `daemon_call`, `build_request`;
   - `cli.rs`: parseo de `Invocation` y dispatch.
   `mcp` y `gherkin` pasan a depender de `client`, no de `cli`.
4. Features `mcp` y `gherkin` con `default = true` en el binario para no cambiar comportamiento.
5. Borrar el `lib.rs` raíz (ya vacío) y actualizar imports a nombres de crate.
6. Añadir `crates/nautaz/tests/architecture.rs` con la tabla de aristas permitidas.

**Validación:** `cargo test --workspace`; `cargo test -p nautaz-interfaces --no-default-features`;
`cargo tree`; check CEF; E2E de CLI/MCP/Gherkin sin CEF.

---

### Etapa 6 · Separar modelo de estado y DTO de red (M, ~1,5–2 días, opcional)

**Objetivo:** que `status` tenga un contrato explícito y `protocol` deje de conocer leases.

**Solo si** se cumple al menos una condición: se publica SDK/protocolo para terceros, o el daemon
necesita servir `status` sin el motor, o el estado interno sigue creciendo.

Acciones:

1. **Antes de tocar nada:** prueba dorada que capture el JSON exacto de `status` para un espacio en
   cada fase (`Created`, `Loading`, `Loaded`, `Failed`, `Closing`).
2. Definir `StatusView` en `protocol/status.rs`.
3. Mover `SpaceState`, `Lease`, `Registry` a `runtime::spaces`.
4. Construir `StatusView` desde `SpaceState`; comparar con la prueba dorada.
5. Eliminar los `#[serde(skip)]` del modelo interno.

**Validación:** prueba dorada idéntica byte a byte; 91 tests + nuevos; E2E de `status`.

**Riesgo:** alto (contrato). Se aborta si el JSON difiere en cualquier campo.

---

### Etapa 7 · Observabilidad y cierre documental (S, ~1 día, opcional)

1. `tracing` + `tracing-subscriber`, nivel por `NAUTAZ_LOG`.
2. `request_id` en cada log; latencia y código de error por comando.
3. Actualizar `README.md`, `AGENTS.md` y `docs/arquitectura/` con el estado final.
4. Revisar que `capabilities` documenta las features reales del binario.

---

## 2. Orden, dependencias y esfuerzo

```mermaid
flowchart LR
  E0["0 · Git + CI"] --> E1["1 · Split lib.rs"]
  E1 --> E2["2 · protocol"]
  E2 --> E3["3 · runtime + puerto"]
  E3 --> E4["4 · cef + desktop"]
  E4 --> E5["5 · interfaces"]
  E5 --> E6["6 · estado/DTO"]
  E5 --> E7["7 · observabilidad"]
```

| Etapa | Esfuerzo | Riesgo | Valor |
|---|---|---|---|
| 0 | S (0,5 d) | bajo | red de seguridad |
| 1 | M (1–1,5 d) | bajo | navegabilidad |
| 2 | M (1 d) | bajo | núcleo puro |
| 3 | L (2–3 d) | medio | **testabilidad del daemon** |
| 4 | L (2 d) | alto (compilación) | aislamiento CEF/UI |
| 5 | M (1,5 d) | medio | adaptadores fuera del núcleo |
| 6 | M (1,5–2 d) | alto (contrato) | contrato explícito |
| 7 | S (1 d) | bajo | operación |

**Ruta mínima viable (0–4): ~7–9 días.** Entrega el 80 % del valor: núcleo puro, puerto, daemon
testeable, CEF aislado. Las etapas 5–7 se pueden posponer sin romper nada.

## 3. Matriz de validación por etapa

| Comando | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|---|
| `cargo fmt --check` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| `cargo test --workspace --locked` | ✅ | 91 | 91 | 91+n | 91+n | 91+n | 91+n | 91+n |
| `cargo check --locked --features cef-check,desktop` | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| `cargo test -p nautaz-protocol` (sin CEF) | — | — | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| `cargo tree -p <crate>` sin deps prohibidas | — | — | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| `smoke.py` + `e2e_s1.py` (CEF real) | — | — | — | — | ✅ | ✅ | ✅ | ✅ |
| E2E CLI/MCP/Gherkin | — | — | — | — | — | ✅ | ✅ | ✅ |

`✅` = debe ejecutarse y pasar. `—` = no aplica. Los E2E con CEF requieren display y
`LD_LIBRARY_PATH`; no se sustituyen por `cef-check`.

Desde la Etapa 4, `cargo test --locked` ejecuta la suite neutral (`default-members`: raíz,
protocol, runtime, theme); `cargo test --workspace` incluye `nautaz-cef`/`nautaz-desktop` y es
pesado. CI usa la primera en Ubuntu/Windows y valida CEF/desktop en `cef-api-check` (Ubuntu).

## 4. Registro de refactorización

Se completa a medida que se ejecutan las etapas.

| Etapa | Commit | Módulos movidos | Abstracciones | Dependencias | Estado |
|---|---|---|---|---|---|
| 0 | `56b4455`, `f5f1225`, `7f7b215` | — | — | CI con `quality` | completada |
| 1 | `5a66b33` | `lib.rs` → `protocol/{act,capture,command,consent,diagnostic,emulation,error,input,limits,metrics,observe,plan,probes,request,snapshot,status,wait}` + `tests.rs` | ninguna | ninguna (mismo crate) | completada |
| 2 | `73f5b5a` | `protocol/*` → `crates/nautaz-protocol`; `diagnostic` → `src/diagnostic.rs`; modelo CrUX y `Rgb`/`CursorPalette` al protocolo | ninguna | `nautaz` → `nautaz-protocol` (path) | completada |
| 3 | `5a56a5a` | `cancel`, `profile`, `crux`, `diagnostic`, daemon y transporte → `crates/nautaz-runtime` | `BrowserEngine` + `FakeEngine` | `nautaz` → `nautaz-runtime` (path, feature `crux`) | completada |
| 4 | `59484b7` | `native.rs` → `nautaz-cef` (`engine` + `bootstrap`); `desktop.rs` → `nautaz-desktop`; `theme.rs` → `nautaz-theme`; `ServeOptions` → runtime | `DesktopRunner` callback | `nautaz` → `nautaz-cef`/`nautaz-desktop`/`nautaz-theme` opcionales | completada |
| 5 | `e9a2745` | `cli`, `mcp`, `gherkin_runner` → `nautaz-interfaces`; `client.rs` separado | facade `client` (`build_request`, `daemon_call`) | `nautaz` → `nautaz-interfaces` (default mcp+gherkin) | completada |
| 6 | — | — | — | — | pendiente |
| 7 | `6fe129a` | `init_logging` + logs de petición en el daemon; `tracing` en runtime y CEF | `NAUTAZ_LOG` (stderr) | `tracing`/`tracing-subscriber` | completada (antes que la 6 por decisión del usuario) |

Nota: la Etapa 1 se ejecutó con `command.rs` y `observe.rs` como archivos únicos (1.001 y 492
líneas) para no partir `match` exhaustivos en un movimiento puro. Su división interna queda para
la Etapa 2 si aporta valor al extraer el crate.

## 5. Criterios de aborto

- Si una etapa falla dos veces la misma validación, se revierte y se replantea; no se acumulan
  arreglos a ciegas.
- Si el JSON de `status` o de `Response` cambia sin una prueba dorada que lo justifique, se aborta
  la etapa.
- Si `cargo check --features cef-check,desktop` deja de compilar y no se arregla en una sesión, se
  revierte la etapa.
- Si un E2E con CEF falla por una causa no relacionada (display, driver, entorno), se documenta y no
  se declara verde.

## 6. Fuera de alcance de este plan

- Implementar F24, F31, F35, F36, F38 o touch OSR.
- Añadir un motor CDP.
- Cambiar la versión de CEF o de cualquier dependencia.
- Rediseñar la UI o el sistema de temas.
- Reemplazar los scripts E2E de Python por Rust.
- Introducir plugins.

Estos cambios se beneficiarán de la estructura, pero no forman parte de la refactorización.
