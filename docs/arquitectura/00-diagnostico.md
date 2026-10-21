# 00 · Diagnóstico arquitectónico

> Línea base: 2026-10-21. `rustc 1.93.1`, `cargo 1.93.1`, edición 2024, CEF fijado en `=154.5.0`.
> Los números de línea citados pertenecen a esa línea base y se desplazarán al refactorizar.

## 1. Método

La inspección se hizo sobre el código real, no sobre el README:

- Conteo de líneas y responsabilidades por archivo (`wc -l`, lectura de módulos).
- Grafo de dependencias internas (`use crate::`, `nautaz::`, `mod`).
- Búsqueda de traits, `unsafe`, `Arc<Mutex<_>>`, hilos, canales y puntos de I/O.
- Distribución de pruebas (`#[test]`) y cobertura de los caminos con motor.
- Validación ejecutada: `cargo fmt --check`, `cargo clippy --all-targets --locked`,
  `cargo test --locked`, `cargo check --locked --features cef-check,desktop`.
- Lectura del proyecto de referencia `/tracewright` (crates, traits, pruebas, features, lints).
- Investigación externa con Brave Search (fuentes al final).

## 2. Estado actual

### 2.1 Un solo crate, diez módulos

| Archivo | Líneas | Responsabilidad real | Capa de facto |
|---|---:|---|---|
| `src/lib.rs` | 7.119 | Contrato JSON (39 comandos), validación, snapshot, wait, act, plan, buffers, redacción, captura (matemática), emulación, métricas, consentimiento | protocolo + dominio |
| `src/native.rs` | 4.022 | Motor CEF, registro de espacios, leases, ejecución de planes, captura, DevTools, daemon de socket, arranque de perfil | infraestructura + aplicación + transporte |
| `src/gherkin_runner.rs` | 1.385 | Adaptador de entrada: runner Gherkin sobre el socket | interfaz |
| `src/mcp.rs` | 1.274 | Adaptador de entrada: servidor MCP stdio | interfaz |
| `src/crux.rs` | 873 | Adaptador de salida: HTTP CrUX con `ureq` | infraestructura |
| `src/desktop.rs` | 821 | UI egui/wgpu, mosaico y texturas | interfaz/UI |
| `src/cli.rs` | 634 | Parseo de argumentos + **cliente de socket compartido** | interfaz |
| `src/profile.rs` | 379 | Perfil temporal/persistente, lock OS, RAII | infraestructura |
| `src/cancel.rs` | 151 | Registro de generaciones de cancelación | aplicación |
| `src/theme.rs` | 148 | Tokens de marca (UI) | UI |
| `src/main.rs` | 130 | Punto de composición | binario |
| **Total** | **16.936** | | |

El crate tiene 105 ítems públicos en `lib.rs` y 39 variantes en `Command`.

### 2.2 Flujo actual

```mermaid
flowchart LR
  subgraph BIN["binario nautaz (main.rs)"]
    MAIN["main.rs"]
    NATIVE["native.rs<br/>CEF + Engine + socket"]
    DESK["desktop.rs<br/>egui"]
  end
  subgraph LIB["librería nautaz"]
    L["lib.rs<br/>protocolo + dominio"]
    CLI["cli.rs"]
    MCP["mcp.rs"]
    GH["gherkin_runner.rs"]
    CRUX["crux.rs (ureq)"]
    PROF["profile.rs"]
    CANCEL["cancel.rs"]
    THEME["theme.rs"]
  end
  MAIN --> CLI --> L
  MAIN --> MCP --> CLI
  MAIN --> GH --> CLI
  NATIVE --> L
  NATIVE --> CRUX
  NATIVE --> PROF
  NATIVE --> CANCEL
  DESK --> NATIVE
  DESK --> THEME
```

Lectura clave: `native.rs` y `desktop.rs` viven en el **binario**, no en la librería. El motor no es
una pieza reutilizable ni sustituible; está soldado al ejecutable y la UI lo importa con
`crate::native::Engine`.

### 2.3 Distribución de pruebas

| Archivo | `#[test]` |
|---|---:|
| `lib.rs` | 62 |
| `profile.rs` | 7 |
| `mcp.rs` | 5 |
| `crux.rs` | 4 |
| `gherkin_runner.rs` | 4 |
| `cancel.rs` | 3 |
| `cli.rs` | 3 |
| `theme.rs` | 3 |
| `native.rs` | **0** |
| `desktop.rs` | **0** |
| **Total** | **91** |

Las 91 pruebas pasan en 0,55 s sin CEF. Eso es una virtud enorme y, a la vez, la evidencia del
problema: **todo el camino crítico del daemon (espacios, leases, planes, cancelación, shutdown)
no tiene una sola prueba unitaria**; solo se valida con los scripts E2E en Python contra Chromium.

## 3. Hallazgos

Ordenados por impacto arquitectónico, no por facilidad de arreglo.

### H1 · El módulo de aplicación no existe como frontera

`Engine` (`native.rs:2861`) mezcla seis responsabilidades:

1. Ciclo de vida CEF (`tick`, callbacks, cierre).
2. Registro de espacios (`pages: BTreeMap<String, Page>`).
3. Política de leases (`SpaceState::check_lease`).
4. Ejecución de planes y `act` (`run_plan`, `perform_act`).
5. Observación y captura (`take_snapshot`, `capture_*`, `take_metrics`).
6. Transporte (`serve_socket`, `handle_socket_connection`, `service`).

**Impacto:** cualquier cambio de política (leases, cancelación, límites) exige compilar CEF y
probar con Chromium. No se puede razonar sobre el daemon sin leer 4.000 líneas de CEF.

### H2 · `lib.rs` es un módulo Dios

7.119 líneas, 105 ítems públicos, 39 comandos y 2.579 líneas de pruebas en el mismo archivo.
Un cambio en `Command`, en snapshot o en captura comparte archivo con todo lo demás.

**Impacto:** navegación, revisiones y conflictos. El archivo no tiene secciones ni submodules;
la única forma de orientarse es por número de línea.

### H3 · El "protocolo" depende del adaptador HTTP

`Command::validate` llama a `crate::crux::CruxRequest::new` (`lib.rs:3468`). Además,
`diagnostic()` ejecuta HTTP real (`lib.rs:4536`).

**Impacto:** el contrato no es puro. Extraer un crate de protocolo hoy arrastraría `ureq` y TLS.
La validación de un comando de red no puede probarse sin el cliente HTTP.

### H4 · `SpaceState` es a la vez modelo interno y DTO de red

`SpaceState` (`lib.rs:3919`) se serializa como resultado de `status`, pero contiene nueve campos
privados con `#[serde(skip)]`: lease, revisión de snapshot, flags de navegación, redirects
pendientes, etc. Además, tres campos públicos (`resources`, `console`, `consent`) también se
omiten del JSON.

**Impacto:** cualquier evolución del estado interno amenaza el contrato JSON sin que nada lo
declare. El contrato de `status` no está escrito en ningún tipo dedicado.

### H5 · `native.rs` y `desktop.rs` están fuera de la librería

`main.rs` declara `mod native;` y `mod desktop;`. `desktop.rs` importa `crate::native::Engine`
y `nautaz::theme`.

**Impacto:** la UI no puede probarse ni compilarse sin el binario completo; el tema visual vive en
el crate de protocolo; no existe una frontera "UI → motor".

### H6 · `cli.rs` es en realidad una librería cliente compartida

`mcp.rs:170` usa `crate::cli::build_request`; `gherkin_runner.rs:5` usa
`crate::cli::{GherkinOptions, daemon_call}`.

**Impacto:** dos adaptadores de entrada dependen de un tercero. El nombre `cli` oculta que es el
cliente del protocolo. Cualquier cambio en el framing del socket toca tres módulos.

### H7 · Abstracción muerta y modelo duplicado

`Registry` (`lib.rs:4391`) implementa un registro de espacios, pero el motor usa su propio
`BTreeMap<String, Page>`. `Registry` solo lo usa su propia prueba (`lib.rs:4581`).

**Impacto:** dos modelos de la misma cosa; el lector no sabe cuál es el vigente.

### H8 · Errores con forma de cadena

`CommandError { code: String, message: String }`, con `impl From<String>` y códigos literales
repartidos por el código (`LEASE_REQUIRED`, `STALE_REFERENCE`, `ACT_TIMEOUT`, …).

**Impacto:** un typo en un código no lo detecta el compilador; no hay tabla enumerable de códigos;
las pruebas comparan cadenas sueltas. El formato JSON es correcto y estable: el problema es el
modelo interno, no el contrato.

### H9 · Observabilidad débil

19 `eprintln!` entre `native.rs`, `main.rs` y `gherkin_runner.rs`; sin `tracing`, sin id de
petición en logs, sin latencias por comando, sin nivel configurable.

**Impacto:** diagnosticar un daemon multihilo con CEF se hace por prueba y error. En producción
no hay forma de correlacionar una queja con una petición.

### H10 · La arquitectura no está verificada por herramientas

- CI (`.github/workflows/ci.yml`) ejecuta `cargo test` en tres SO y un `cargo check` de CEF.
- **No** ejecuta `cargo fmt --check` ni `cargo clippy`.
- No hay prueba de arquitectura que impida, por ejemplo, que `protocol` importe `cef`.
- `cargo clippy --all-targets` reporta **9 advertencias** en la librería; el target de tests repite
  varias hasta un total de 17: `if` colapsables, `vec!` innecesario, `assert_eq!` con booleano
  literal, una función con 8 argumentos, etc.

### H11 · Matriz de compilación por `#[cfg]` en `main.rs`

`main.rs` alterna `diagnostic_loop`, `native`, `desktop` y `serve` con `#[cfg]`. Funciona, pero
cada combinación (`default`, `cef-engine`, `desktop`, `cef-check`) es una variante de código que
nadie compila de forma aislada salvo CI.

### H12 · No hay control de versiones

El directorio no es un repositorio Git. Un refactor de esta magnitud sin red de seguridad es un
riesgo operativo, no arquitectónico, pero condiciona el plan: **Etapa 0 obligatoria**.

## 4. Fortalezas que se deben preservar

No todo es deuda. Estas decisiones son correctas y el diseño objetivo debe conservarlas:

1. **`lib.rs` no importa I/O directamente.** No hay `std::fs`, `std::net`, `std::process` ni
   `ureq` en el archivo (la violación es indirecta vía `crux`). Es la mejor precondición para
   extraer un núcleo puro.
2. **Todo está acotado.** `MAX_SPACES`, `MAX_REQUEST_BYTES`, `MAX_SNAPSHOT_BYTES`,
   `MAX_CAPTURE_PIXELS`, `MAX_PLAN_STEPS`, buffers de recursos/consola, redacción de secretos.
   La postura de seguridad es superior a la media.
3. **El contrato es real:** `Request`/`Response`, códigos de error estables, comando
   `capabilities`, `protocol: 1`. No es un detalle: es el activo que permite MCP, Gherkin y CLI.
4. **Features ya aíslan lo pesado:** `cef` y `png` son opcionales; `eframe`/`wgpu` solo con
   `desktop`. `cargo test` no toca Chromium.
5. **Pruebas rápidas y multiplataforma:** 91 pruebas en 0,55 s, CI en Ubuntu/Windows/macOS para el
   núcleo.
6. **Cancelación por generaciones** (`cancel.rs`) con token por espacio y global; mejor que un
   `AtomicBool` único.
7. **RAII real:** `ProfileGuard` y `SocketFile` limpian en `Drop`.
8. **Un solo `unsafe`** en todo el proyecto, confinado al callback de pintado con comentario
   `SAFETY`.

## 5. Referencia: `/tracewright`

### 5.1 Observado directamente

| Aspecto | Tracewright | Nautaz hoy |
|---|---|---|
| Crates | 6 (`core`, `export`, `i18n`, `license`, `cli`, `app`) | 1 |
| Núcleo puro | `tracer-core` sin UI, sin formatos, sin locale | `lib.rs` casi puro, pero con `crux` |
| Traits | **1 en todo el workspace** (`SecretStore`, 2 implementaciones) | **0** |
| Despacho | Funciones + datos; enum solo donde hay variantes | `Command` enum + `impl Engine` |
| Errores | `thiserror`, `code()` estable, `is_transient()` | `CommandError` con `String` |
| Features | `dep:` + `#[cfg(all(test, feature))]` | `dep:` correcto, sin tests por feature |
| Pruebas | 478; unitarias fuera de línea con `#[path]`, integración en `tests/` | 91; todas en el mismo archivo |
| Lints | `unsafe_code = "forbid"`, lints de workspace | sin lints de workspace |
| CI | solo `cargo test` (sin fmt/clippy) | solo `cargo test` + `cargo check` CEF |
| Estado | ninguno (pipeline sin sesiones) | espacios, leases, revisiones, cancelación |

### 5.2 Qué transferir

1. **Crate por responsabilidad con dependencias unidireccionales.** `export → core`, `cli/app →
   todo`, `core` no conoce a nadie.
2. **Núcleo sin I/O.** En Nautaz: `protocol` sin `ureq`, sin `std::fs`, sin `cef`.
3. **Traits solo en bifurcaciones reales.** Tracewright tiene uno porque hay dos almacenes de
   secretos. Nautaz debe tener uno porque hay motor real y motor falso (pruebas) y, a futuro, CDP.
4. **Pruebas unitarias fuera de línea** con `#[cfg(test)] #[path = "tests/x_tests.rs"]`: el
   archivo fuente queda legible y la prueba ve lo privado.
5. **Features con `dep:`** y pruebas condicionadas por feature.
6. **DTOs de diagnóstico serializables aparte del modelo interno** (`diagnostics.rs`).
7. **Inyección de endpoint** (`LicenseClient::new(base_url)`) en vez de mockear el transporte.
8. **Hilos + `mpsc` + callback de progreso**, sin runtime asíncrono.

### 5.3 Qué NO transferir

1. **Estado cero.** Tracewright es `input → output`; Nautaz es un host con sesiones, leases y
   ciclos de vida. El modelo de estado de Nautaz es el núcleo del producto, no un accidente.
2. **Ausencia de traits.** En Tracewright no hay motor externo que sustituir; en Nautaz el motor
   es la dependencia más cara y la única que conviene aislar.
3. **`unsafe_code = "forbid"`.** Nautaz tiene un `unsafe` legítimo en el callback de pintado; se
   usa `deny` con `#[allow]` local y comentario `SAFETY`.
4. **Sin versión de protocolo.** Nautaz ya tiene `protocol: 1` y `capabilities`; hay que
   conservarlo y documentarlo.
5. **Sin gates de fmt/clippy en CI.** No heredar esa omisión.
6. **`Io(String)` que borra la causa.** En Nautaz los errores de protocolo deben conservar código
   y contexto.

## 6. Investigación externa (síntesis)

- **Rust API Guidelines / Effective Rust:** minimizar visibilidad (`pub(crate)` por defecto),
  documentar el contrato público, evitar exponer implementación. La visibilidad actual es
  maximalista: todo es `pub`.
- **Cargo Workspaces:** el libro de Rust plantea dividir cuando un crate "sigue creciendo" y se
  quiere separar en unidades más pequeñas; la decisión debe guiarse por reutilización, límites de
  dependencia y tiempos de compilación, no por estética.
- **Hexagonal en Rust:** la crítica recurrente (Hacker News, Lobsters, Reddit) es que trasladar
  capas y puertos de Java/C# produce indirección, genéricos dolorosos y "C++/Java escrito en
  Rust". La recomendación práctica es aplicar puertos solo donde hay una segunda implementación
  real o una necesidad de prueba demostrable.
- **Enum vs trait object:** el consenso es enum cuando el conjunto de variantes lo controla el
  crate y es cerrado (comandos de un protocolo), trait object cuando el consumidor define tipos
  (plugins). Nautaz está en el primer caso para comandos y en el segundo para el motor.
- **CEF:** CEF3 es multiproceso (browser, render, GPU, utility). Las APIs de browser deben
  invocarse en el hilo UI del proceso browser; los callbacks llegan desde ahí. Cualquier diseño
  con `async` o llamadas directas desde hilos de red va contra el modelo de CEF.

Fuentes consultadas:

- Rust API Guidelines — <https://rust-lang.github.io/api-guidelines/about.html>
- Effective Rust, Item 22 (minimize visibility) — <https://www.effective-rust.com/visibility.html>
- The Rust Book, Cargo Workspaces — <https://doc.rust-lang.org/book/ch14-03-cargo-workspaces.html>
- Possible Rust, Enum or Trait Object — <https://www.possiblerust.com/guide/enum-or-trait-object>
- CEF General Usage (arquitectura multiproceso) — <https://chromiumembedded.github.io/cef/general_usage.html>
- cef-rs (workspace de dos capas: sys + wrapper) — <https://deepwiki.com/tauri-apps/cef-rs>
- Crítica a hexagonal en Rust — <https://news.ycombinator.com/item?id=41518698> y
  <https://lobste.rs/s/j0hure/master_hexagonal_architecture_rust>

## 7. Validación de la línea base

Ejecutado realmente en este entorno:

| Comando | Resultado |
|---|---|
| `cargo fmt --check` | OK, sin diferencias |
| `cargo test --locked` | **91 passed**, 0 failed, 0,55 s |
| `cargo clippy --all-targets --locked` | 9 advertencias en lib (17 con duplicados de tests), 0 errores |
| `cargo check --locked --features cef-check,desktop` | OK (0,33 s, artefactos CEF ya en `target/`) |

No ejecutado y por qué:

- **E2E real con Chromium** (`smoke.py`, `e2e_s1.py`, `e2e_s2*.py`): requieren binario con
  `cef-engine`, `LD_LIBRARY_PATH` y display. No se ejecutaron en esta fase de análisis.
- **Gates Windows/macOS**: el entorno es Linux; CI los cubre para el núcleo.

## 8. Riesgos del refactor

| Riesgo | Mitigación |
|---|---|
| Sin Git → sin rollback | Etapa 0: `git init` + commit base + tag `pre-refactor` |
| CEF fijado y `--locked` | No tocar versiones; validar con `cargo check --features cef-check,desktop` |
| Unificación de features en workspace | `default-features = false` en dependencias internas; matriz de features en CI |
| El motor no se puede probar sin CEF | Puerto `BrowserEngine` + `FakeEngine`; E2E sigue siendo la verdad final |
| Cambios de comportamiento silenciosos | Pruebas doradas del JSON de `status`, `capabilities`, `plan`, `snapshot` antes de mover |
| `target/` de 5,4 GB y compilación CEF lenta | No borrar `target`; usar `cargo check` antes de builds completos |
| UI y motor comparten `Engine` | Etapa 4: `nautaz-cef` expone `CefEngine`; la UI lo consume como tipo concreto |

## 9. Conclusión del diagnóstico

El proyecto **no necesita una reescritura**. El núcleo de protocolo y validación es sólido, las
pruebas son rápidas y las decisiones de seguridad son buenas. Lo que falta es **frontera de
aplicación**: hoy el daemon, la política de sesiones y el adaptador CEF son el mismo archivo, y el
contrato vive mezclado con el modelo de estado.

La arquitectura objetivo ataca exactamente eso: un núcleo puro, un runtime sin CEF, un adaptador
CEF aislado y una sola costura (`BrowserEngine`) donde hoy no hay ninguna. Ver
`01-arquitectura-objetivo.md`.
