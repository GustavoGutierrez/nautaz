# 01 · Arquitectura objetivo

> Decisión: **monolito modular organizado por funcionalidad, con una sola costura hexagonal en la
> frontera con el motor, y un workspace de 8 paquetes**. No es hexagonal completa ni Clean
> Architecture. Es la solución más simple que da límites verificables sin indirección innecesaria.

## 1. La decisión en una frase

El **protocolo** (contrato JSON + validación + operaciones puras) no depende de nada; el
**runtime** (daemon, espacios, leases, cancelación) depende solo del protocolo; el **adaptador
CEF** implementa un único trait `BrowserEngine`; las **interfaces** (CLI, MCP, Gherkin) hablan el
protocolo por socket; la **UI** ve el motor por el puerto `WindowEngine`, que amplía
`BrowserEngine` con frames, entrada y bombeo, y nunca enlaza CEF; el **binario** solo compone.

## 2. Comparativa arquitectónica

Criterios y pesos: simplicidad 15, límites claros 20, testabilidad 15, extensibilidad 15,
mantenimiento 10, compilación 10, adecuación a Rust 15. Escala 1–5.

| Alternativa | Simpl. | Límites | Test | Ext. | Mant. | Comp. | Rust | **Ponderado** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Hexagonal completa (puerto y adaptador por feature) | 2 | 5 | 5 | 5 | 2 | 2 | 2 | **3,50** |
| Clean Architecture (4 capas por feature) | 1 | 5 | 5 | 4 | 1 | 1 | 1 | **2,85** |
| Monolito modular por capas técnicas | 4 | 2 | 3 | 3 | 4 | 5 | 4 | **3,40** |
| Feature-based en un solo crate | 5 | 2 | 3 | 4 | 4 | 5 | 5 | **3,85** |
| **Híbrida: features + una costura + workspace** | **4** | **5** | **5** | **4** | **4** | **3** | **5** | **4,40** |

### Por qué gana la híbrida

- **Hexagonal completa** puntúa alto en límites y pruebas, pero en Rust obliga a genéricos o
  `dyn` por todas partes y a duplicar DTOs. La crítica es consistente: se acaba escribiendo
  Java/C# en Rust. Aquí no hay 10 proveedores que sustituir: hay **un motor**.
- **Clean Architecture** es peor todavía para este caso: cuatro capas por feature para un
  protocolo de 39 comandos es ceremonia sin retorno.
- **Feature-based en un crate** es simple, pero no impide que `protocol` importe `cef`, ni permite
  compilar el daemon sin CEF. Los límites quedan en la cabeza del equipo.
- **La híbrida** conserva la simplicidad de modules por feature y añade **una** costura real
  (motor real vs. motor falso/CDP) y **seis** paquetes con dependencias verificables.

### Por qué no hay más crates

Cada crate adicional cuesta manifiesto, features, tiempo de enlace y fricción de cambios. El
criterio aplicado es: **crate solo si hay dependencia pesada diferenciada, segundo consumidor o
necesidad de probar sin el motor**. Ejemplos:

| Candidato | ¿Crate? | Motivo |
|---|---|---|
| `protocol` | Sí | Lo consumen todos; debe compilar sin CEF, sin `ureq`, sin `gherkin` |
| `runtime` | Sí | Daemon y políticas probables sin Chromium; es la frontera de aplicación |
| `cef` | Sí | Dependencia nativa pesada y plataforma-específica; único punto con `unsafe` |
| `interfaces` | Sí | Tres adaptadores de entrada con dependencias distintas (`gherkin` opcional) |
| `desktop` | Sí | `eframe` + `wgpu`; solo lo usa el binario con `desktop` |
| `crux` | No | 873 líneas, un solo consumidor → módulo de `runtime` con feature `crux` |
| `mcp` | No (aún) | 1.274 líneas dentro de `interfaces`; se separa si crece o cambia de cadencia |
| `profile` | No | Infraestructura de arranque → `runtime::profile` |
| `theme` | Sí | Dos consumidores reales: overlay del cursor en CEF y UI; sin duplicar HEX |
| `client` | No | Cliente del socket → `interfaces::client` |

## 3. Árbol objetivo

```text
nautaz/
├── Cargo.toml                       # [workspace] + workspace.package + workspace.dependencies + lints
├── rust-toolchain.toml              # opcional: fijar stable y componentes fmt/clippy
├── crates/
│   ├── nautaz-protocol/             # contrato + validación + operaciones puras
│   │   ├── Cargo.toml               # serde, serde_json, url, uuid
│   │   └── src/
│   │       ├── lib.rs               # #![forbid(unsafe_code)] + pub use curado
│   │       ├── limits.rs            # MAX_* (una sola fuente)
│   │       ├── error.rs             # CommandError + ErrorCode
│   │       ├── command/
│   │       │   ├── mod.rs           # enum Command + validate()
│   │       │   ├── workspace.rs     # space.*, claim/release, shutdown, capabilities
│   │       │   ├── navigation.rs    # navigate/back/forward/reload/status/viewport
│   │       │   ├── input.rs         # click/type/press/fill/clear/hover/wheel/drag/select/scroll
│   │       │   ├── observation.rs   # snapshot/wait/act/resources/console/assets/metrics
│   │       │   ├── capture.rs       # screenshot
│   │       │   ├── planning.rs      # plan
│   │       │   └── environment.rs   # emulation/consent/crux
│   │       ├── request.rs           # Request, Response, respond()
│   │       ├── status.rs            # Phase, NavigationEvent, StatusView (DTO de red)
│   │       ├── input.rs             # KeyChord, NamedKey, modificadores
│   │       ├── snapshot.rs          # árbol, filtros, presupuesto, redacción
│   │       ├── wait.rs              # WaitCondition + matching puro
│   │       ├── act.rs               # ActAction + incluir/excluir
│   │       ├── plan.rs              # PlanStep, variables, interpolación, deadline
│   │       ├── capture.rs           # stitch, límites, cursor (matemática pura)
│   │       ├── observe/
│   │       │   ├── mod.rs
│   │       │   ├── resources.rs
│   │       │   ├── console.rs
│   │       │   ├── redaction.rs
│   │       │   └── mime.rs
│   │       ├── emulation.rs
│   │       ├── metrics.rs
│   │       ├── consent.rs
│   │       └── crux.rs              # CruxRequest/CruxTarget + guard de URL (sin HTTP)
│   ├── nautaz-runtime/              # aplicación: puerto, daemon, políticas
│   │   ├── Cargo.toml               # nautaz-protocol; ureq opcional (feature "crux")
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── engine.rs            # trait BrowserEngine
│   │       ├── window.rs            # trait WindowEngine: lo que la ventana necesita de un motor
│   │       ├── no_engine.rs         # NoEngine: ambos puertos sin nada detrás
│   │       ├── router.rs            # EngineRouter: un motor por espacio
│   │       ├── worker.rs            # un espacio cuyo motor corre en otro proceso
│   │       ├── executor.rs          # ese proceso: arranque, canal privado y cierre
│   │       ├── spaces.rs            # SpaceState, lease policy
│   │       ├── daemon.rs            # bucle de peticiones genérico sobre E: BrowserEngine
│   │       ├── transport/
│   │       │   ├── mod.rs
│   │       │   ├── unix.rs          # UnixListener + permisos 0700/0600
│   │       │   └── stdio.rs         # modo --service
│   │       ├── cancel.rs
│   │       ├── profile.rs
│   │       ├── diagnostic.rs        # modo sin motor
│   │       └── crux/                # feature "crux": cliente HTTP + caché
│   ├── nautaz-theme/                # tokens de marca compartidos
│   │   ├── Cargo.toml               # nautaz-protocol
│   │   └── src/
│   │       ├── lib.rs
│   │       └── theme.rs             # Rgb, CursorPalette, paleta y contraste
│   ├── nautaz-cef/                  # adaptador CEF
│   │   ├── Cargo.toml               # cef = "=154.5.0", png, nautaz-protocol, nautaz-runtime, nautaz-theme
│   │   └── src/
│   │       ├── lib.rs               # #![deny(unsafe_code)] + un allow local
│   │       ├── engine.rs            # CefEngine: impl BrowserEngine
│   │       ├── page.rs              # Page, Surface, Frame (BGRA), generación
│   │       ├── bootstrap.rs         # init CEF, RunMode, message loop, cierre
│   │       ├── handlers/            # lifespan, load, display, request, resource
│   │       ├── probes/              # plantillas JS + ejecución + parseo
│   │       ├── input.rs             # teclado, ratón, rueda, drag
│   │       ├── capture.rs           # viewport/fullPage/element/clip + PNG
│   │       ├── devtools.rs          # emulación vía DevTools
│   │       └── observation.rs       # alimenta buffers de recursos/consola/métricas
│   ├── nautaz-interfaces/           # adaptadores de entrada
│   │   ├── Cargo.toml               # nautaz-protocol; gherkin opcional; serde_json
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── client.rs            # fachada del socket: Client::call(Command) -> Result<Value>
│   │       ├── cli.rs               # parseo de argumentos + dispatch
│   │       ├── mcp.rs               # feature "mcp"
│   │       └── gherkin.rs           # feature "gherkin"
│   ├── nautaz-desktop/              # UI egui/wgpu
│   │   ├── Cargo.toml               # eframe, wgpu, nautaz-runtime, nautaz-protocol, nautaz-theme
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── app.rs               # bucle egui + drenaje de canales
│   │       ├── mosaic.rs            # layout de espacios
│   │       └── viewer.rs            # texturas, estados, cursor
│   └── nautaz/                      # binario
│       ├── Cargo.toml               # features cef-engine, cef-check, window, desktop, mcp, gherkin
│       ├── src/main.rs              # ~120 líneas: parsear + componer + ejecutar
│       └── tests/architecture.rs    # verifica el grafo de dependencias permitido
├── docs/arquitectura/               # este paquete
└── examples/                        # scripts E2E/Python sin cambios
```

Estado actual de `nautaz-cef`: `engine.rs` (3.625 líneas) y `bootstrap.rs` (179). El split interno
por handlers/probes/captura es un follow-up de limpieza; la frontera de crate y el aislamiento de
CEF ya están enforced.

## 4. Responsabilidades y dirección de dependencias

```mermaid
flowchart TD
  BIN["nautaz<br/>binario / composición"]
  IF["nautaz-interfaces<br/>cli · mcp · gherkin · client"]
  UI["nautaz-desktop<br/>egui/wgpu"]
  CEF["nautaz-cef<br/>adaptador CEF"]
  TH["nautaz-theme<br/>tokens de marca"]
  RT["nautaz-runtime<br/>puerto · daemon · espacios · leases"]
  P["nautaz-protocol<br/>contrato · validación · operaciones puras"]

  BIN --> IF
  BIN --> UI
  BIN --> CEF
  BIN --> RT
  BIN --> TH
  UI --> RT
  UI --> P
  UI --> TH
  CEF --> RT
  CEF --> P
  CEF --> TH
  TH --> P
  RT --> P
  IF --> P
```

Reglas (verificadas por `tests/architecture.rs`, no por convención):

| Crate | Puede depender de | Prohibido |
|---|---|---|
| `nautaz-protocol` | serde, serde_json, url | `cef`, `ureq`, `gherkin`, `eframe`, `std::fs`, `std::net`, `std::process` |
| `nautaz-runtime` | `nautaz-protocol`, `ureq` (feature `crux`), `png` (capturas y referencias de cualquier motor) | `cef`, `eframe`, `gherkin` |
| `nautaz-theme` | `nautaz-protocol` | `cef`, `eframe`, `wgpu` |
| `nautaz-cef` | `nautaz-protocol`, `nautaz-runtime`, `nautaz-theme`, `nautaz-import`, `cef`, `png` | `nautaz-interfaces`, `nautaz-desktop`, `ureq` directo |
| `nautaz-interfaces` | `nautaz-protocol`, `nautaz-runtime`, `nautaz-import` (spec 052: `nautaz credentials` sobre la bóveda sellada), `gherkin` (feature) | `nautaz-cef`, `nautaz-desktop` |
| `nautaz-desktop` | `nautaz-protocol`, `nautaz-runtime` (puerto `WindowEngine`), `nautaz-theme`, `nautaz-import` (spec 052: sección «Credenciales» sobre la bóveda sellada), `eframe`, `wgpu` | `cef`, `nautaz-cef` (tampoco de forma transitiva; spec 056, M17), `nautaz-engines`, `nautaz-interfaces` |
| `nautaz-update` | `ed25519-dalek`, `sha2`, `tar`, `flate2` (F46, hoja sin dependencias internas) | `cef`, `ureq`, `eframe`, `wgpu`, `nautaz-cef`, `nautaz-runtime`; nunca red |
| `nautaz-download` | `nautaz-update` (puerto `fetch::Fetch`), `ureq` (spec 059: descarga `latest.json` y los archivos de una versión, solo HTTPS y solo de los orígenes de Nautaz) | `cef`, `eframe`, `wgpu`, `nautaz-engines`, `nautaz-runtime`; ni decide ni instala |
| `nautaz-engines` | `nautaz-protocol`, `nautaz-update` (sobre firmado), `ed25519-dalek`, `sha2`, `tar`, `flate2` (specs 055 y 056: motores como paquetes firmados) | `cef`, `ureq`, `eframe`, `wgpu`, `nautaz-cef`, `nautaz-runtime`, `nautaz-interfaces`, `nautaz-desktop`; nunca red |
| `nautaz-firefox` | `nautaz-protocol` (contrato de `executor`), `tungstenite` (WebSocket sin TLS ni async), `png`, `base64`, `url`, `libc` (spec 047: proceso aparte que maneja Firefox por WebDriver BiDi en loopback) | `cef`, `ureq`, `eframe`, `wgpu`, `gherkin`, `nautaz-runtime` y los demás crates de Nautaz |
| `nautaz-import` | `nautaz-protocol`, `rusqlite` (bundled), `aes`/`cbc`/`pbkdf2`/`sha1`/`sha2`, `zbus` (Linux) (spec 017: lee perfiles de navegadores Chromium; hoja) | `cef`, `ureq`, `eframe`, `wgpu`, `gherkin`, `nautaz-cef`, `nautaz-runtime`; nunca red |
| `nautaz` (bin) | todos | lógica de negocio propia |

**Dirección:** las flechas apuntan siempre hacia el núcleo. El núcleo no conoce a nadie. El
adaptador conoce al puerto; el puerto no conoce al adaptador.

## 5. El puerto del motor

```rust
// crates/nautaz-runtime/src/engine.rs
use nautaz_protocol::{Command, CommandError};

/// Motor de navegación. Todas las llamadas ocurren en el hilo del motor
/// (el hilo UI del proceso browser de CEF).
pub trait BrowserEngine {
    /// Bombea el bucle de mensajes y procesa callbacks pendientes.
    fn tick(&mut self);

    /// Ejecuta un comando ya validado. Bloquea hasta tener resultado.
    fn execute(&mut self, command: Command) -> Result<serde_json::Value, CommandError>;

    /// Inicia el cierre ordenado de todos los espacios.
    fn close_all(&mut self);

    /// `true` cuando el motor terminó de cerrar.
    fn closing_done(&self) -> bool;
}
```

Por qué este trait y no otros:

- **Hay dos implementaciones reales:** `CefEngine` y `FakeEngine` (pruebas). Es el criterio de
  Tracewright: un trait por bifurcación real, no por estética.
- **Es síncrono a propósito.** CEF exige el hilo UI y bombea su propio message loop. Un
  `async_trait` mentiría sobre el modelo de ejecución y añadiría `Send` innecesario.
- **Despacho estático en el servicio.** `serve<E: BrowserEngine>` monomorfiza.
- **No incluye superficies ni entrada.** Solo las usa la ventana; van en el puerto siguiente.

### Lo que añade la ventana: `WindowEngine`

`crates/nautaz-runtime/src/window.rs` define `WindowEngine: BrowserEngine` con lo mínimo que la
ventana necesita: superficies pintadas (`PageSurface`), entrada local a una página (`InputLane`),
bombeo (`Pump`), órdenes de la persona y lecturas del inspector. Son tipos neutrales. Lo
implementan `nautaz-cef` y `NoEngine`, y por eso la misma ventana abre con Chromium o sin motor.

- **Objetos trait, no un genérico.** `Viewer` es un solo tipo con métodos en unos veinte archivos;
  un parámetro `E` llegaría a todas esas firmas y compilaría la ventana dos veces. Hay un motor dentro
  del proceso y se elige al arrancar. El coste es una llamada indirecta por operación.
- **Sin copias nuevas.** La ventana toma prestado el `Frame` con el mismo `Mutex` que usa el motor
  para pintar, y lo sube a la textura igual que antes.
- **Los motores instalados no pasan por aquí.** «Motores web» usa el puerto `EngineManager` de
  `nautaz-desktop`, que implementa el crate raíz sobre `nautaz-engines` (como `AgentConnect`).
- **Los proyectos y los informes, tampoco.** «Proyectos» e «Informes» usan el puerto `Library`, que
  el crate raíz implementa sobre `nautaz-interfaces`. Cada ejecución es un proceso hijo
  (`nautaz projects run --events`) que habla con el socket de la ventana.

### Varios motores: `EngineRouter`

`crates/nautaz-runtime/src/router.rs` implementa `WindowEngine` y se coloca entre `HostEngine` y el
motor del proceso (`CefEngine` o `NoEngine`):

```text
daemon / ventana → HostEngine → EngineRouter ─┬→ CefEngine (en el proceso) o NoEngine
                                              └→ Worker por espacio → Executor → proceso del motor
```

- **Un motor por espacio, fijo.** El enrutador elige el motor, rechaza lo que no admite y aplica el
  límite de espacios. Leases, cesiones y pausas ya se comprobaron en `HostEngine`.
- **Dos formas de motor.** Chromium sigue dentro del proceso porque CEF lo exige y así no pierde
  velocidad. Los demás van en un proceso por espacio: su caída no afecta a otros.
- **El contrato es pequeño.** `nautaz-protocol/src/executor.rs` define navegar, cambiar el tamaño,
  evaluar un probe, entrada y captura. El significado de cada comando se queda en
  `nautaz-runtime/src/worker.rs`, con las mismas funciones puras y probes que usa `nautaz-cef`.
- **Sin aristas nuevas.** El crate raíz (`src/engines.rs`) lee las preferencias y los paquetes con
  `nautaz-engines` y los entrega al enrutador por el trait `ExecutorSource`.

### Lo que NO se abstrae

| Pieza | Mecanismo | Motivo |
|---|---|---|
| Comandos | `enum Command` + `match` exhaustivo | Conjunto cerrado, serializado, el compilador obliga a cubrir variantes |
| Modos de captura | `enum CaptureMode` | Variantes cerradas |
| Condiciones de espera | `enum WaitCondition` | Variantes cerradas; el matching es puro |
| Acciones de `act` | `enum ActAction` | Reutiliza el despacho de comandos |
| Resultados de error | `CommandError` con código estable | Contrato JSON ya publicado |
| Estrategia de motor | Feature de compilación (`cef-engine`, `window`, `desktop`) y, en la base, relevo al ejecutable del motor instalado (055) | Un proceso lleva dentro un motor o ninguno; los demás van aparte |

## 6. Flujo de una petición

```mermaid
sequenceDiagram
  autonumber
  participant C as Cliente CLI/MCP/Gherkin/UI
  participant D as runtime::daemon
  participant E as cef::CefEngine (hilo UI)
  participant R as Proceso render de Chromium

  C->>D: Request{id, Command} (JSONL)
  D->>D: deserializar + validate()
  D->>D: gate de lease / cancelación
  D->>E: execute(Command) por canal + reply
  E->>R: CefBrowserHost / Frame::execute_java_script
  R-->>E: callbacks (load, paint, console, resource, metrics)
  E-->>D: Result<Value, CommandError>
  D-->>C: Response{id, ok, result|error, durationMs}
```

Puntos duros del diseño:

1. El hilo del daemon **nunca** llama a CEF directamente; solo envía por canal.
2. El hilo UI bombea `CefDoMessageLoopWork` en `tick()` y mientras espera condiciones.
3. La cancelación se consulta entre pasos y durante esperas, no solo al final.
4. El `Response` se construye en un solo lugar (`respond`), con `durationMs` real.

## 7. Integración con Chromium: qué queda dentro de `nautaz-cef`

```mermaid
flowchart LR
  subgraph RUNTIME["runtime (sin CEF)"]
    REG["SpaceRegistry"]
    LEASE["LeasePolicy"]
    DAEMON["daemon"]
    CANCEL["CancelRegistry"]
  end
  subgraph CEFCRATE["nautaz-cef"]
    CE["CefEngine"]
    PG["Page / Surface / Frame"]
    HD["handlers CEF"]
    PR["probes JS"]
    CAP["captura + DevTools"]
  end
  subgraph CHROMIUM["Chromium"]
    BR["proceso browser (hilo UI)"]
    RE["proceso render"]
  end
  DAEMON --> CE
  CE --> PG
  CE --> HD
  CE --> PR
  CE --> CAP
  HD <--> BR
  PR <--> RE
```

| Responsabilidad | Dónde vive | Por qué |
|---|---|---|
| Inicialización de CEF, `CefSettings`, sandbox, subprocesos | `cef::bootstrap` | Depende de la versión fijada |
| Callbacks de carga, pintura, recursos, consola | `cef::handlers` | Firmas de CEF |
| `execute_java_script`, probes, refs, revisiones | `cef::probes` | Canal `console.log` con nonce, DOM real |
| Captura PNG, tiles, scroll, cursor | `cef::capture` | Necesita `Frame`/`BrowserHost` |
| Emulación (UA, locale, timezone, DPR) | `cef::devtools` | `DictionaryValue` + DevTools |
| Espacios, leases, cancelación, plan | `runtime` | Política, no motor |
| Validación, límites, redacción, snapshot puro | `protocol` | Testeable sin Chromium |
| Socket, framing, permisos | `runtime::transport` | Transporte |
| CLI/MCP/Gherkin | `interfaces` | Adaptadores de entrada |

Todo lo específico de CEF está en un crate. Otro motor no implementa `BrowserEngine`: corre en un
proceso propio y habla el contrato del ejecutor (§5).

## 8. Estado: quién posee qué

| Estado | Dueño final | Se serializa | Notas |
|---|---|---|---|
| `SpaceState` (fase, URL, título, revisión, lease, buffers) | `runtime::spaces` | Solo mediante `StatusView` | Modelo interno, no DTO |
| `Frame` BGRA + generación | `cef::page` | No | La ventana lo lee prestado como `SharedSurface` (`Arc<Mutex<dyn PageSurface>>`) |
| Registro de espacios | `runtime::spaces` | No | Una sola fuente; se elimina `Registry` duplicado |
| Perfil (lock, ruta, modo) | `runtime::profile` | No | `ProfileGuard` RAII |
| Cancelación (generaciones) | `runtime::cancel` | No | Token por espacio y global |
| Caché CrUX | `runtime::crux` | No | TTL 1 h, capacidad 64 |
| Configuración de UI | `desktop` | No | Tema, mosaico, texturas |

**Regla:** un dato tiene un dueño. Si la UI necesita mostrarlo, lo lee del dueño o de un DTO; no lo
duplica.

## 9. Visibilidad y encapsulamiento

- `pub(crate)` por defecto en todos los módulos internos.
- Cada crate expone una API curada en `lib.rs` con `pub use`; los submódulos quedan privados.
- `#![deny(unsafe_code)]` en `protocol`, `runtime`, `interfaces`, `desktop`.
  En `nautaz-cef`, `#![deny(unsafe_code)]` + un `#[allow(unsafe_code)]` acotado al módulo de
  handlers de pintado, con comentario `SAFETY` (hoy es el único `unsafe` del proyecto).
- `#![warn(unreachable_pub)]` en todos.
- Nada de `pub` en campos de structs de estado; solo en DTOs serializables.
- `#[non_exhaustive]` en enums públicos que puedan crecer (`ErrorCode`, si se introduce).

## 10. Extensibilidad

### 10.1 Tres niveles, tres mecanismos

| Nivel | Mecanismo | Cuándo usarlo |
|---|---|---|
| Interno | Módulo + `pub(crate)` | Funcionalidad nueva dentro de un crate existente |
| Público | `nautaz-protocol` + `capabilities` + versión de protocolo | Nuevo comando o nueva capacidad para agentes |
| Externo | Plugins | **No ahora.** El protocolo es el contrato de extensión |

Un sistema de plugins hoy sería sobreingeniería: no hay terceros, no hay formato de plugin, no hay
sandbox de plugins. Lo que sí se prepara es el **contrato**: `capabilities` declara qué soporta el
binario, y `protocol: 1` permite evolucionar sin romper.

### 10.2 Mapa de funcionalidades futuras

| Funcionalidad pendiente | Dónde entra | ¿Rompe el núcleo? |
|---|---|---|
| F24 iframes / OOPIF / shadow DOM | `cef::probes` + `protocol::snapshot` (árbol de frames) | No: añade campos opcionales |
| F31 grabación | `cef::handlers` → `EventSink` + `runtime::recording` | No: consume eventos existentes |
| F35 downloads/uploads | `cef::handlers` + comandos nuevos | No: variantes nuevas |
| F36 dialogs/popups | `cef::handlers` + comandos nuevos | No |
| F38 replay | `interfaces::replay` sobre `client` + `plan` | No: reutiliza el protocolo |
| Touch OSR | `cef::input` | No |
| Windows/macOS | `runtime::transport` (named pipe) + `cef::bootstrap` | No: transporte detrás de módulo |
| Motor CDP | crate nuevo `nautaz-cdp` que implementa `BrowserEngine` | No: el daemon no cambia |
| Nueva tool MCP | `interfaces::mcp` mapeada a un comando existente | No |

### 10.3 Cómo añadir un comando (checklist)

1. Variante en `protocol/command/*.rs` con `#[serde(rename = "...")]`.
2. Validación pura en `validate()` (límites, tipos, URLs).
3. Si produce estado, campo en `SpaceState` o buffer; si es DTO, campo en `StatusView`.
4. Rama en `CefEngine::execute` (o en el motor que corresponda).
5. Entrada en `capabilities.commands`.
6. Prueba unitaria de validación (sin CEF) + E2E si toca el motor.
7. Documentación en `README.md` y `examples/agent-instructions.md`.

## 11. Rendimiento, fiabilidad y seguridad

**Rendimiento**

- Sin runtime asíncrono: hilos + `mpsc` + message loop de CEF. Es el modelo que CEF espera.
- El servicio usa despacho estático. La ventana usa `dyn WindowEngine`: una llamada indirecta por
  superficie y frame; los píxeles no se copian.
- Un `Arc<Mutex<Surface>>` por espacio, no un lock global. Se conserva.
- La matemática de captura (stitch, cursor, límites) vive en `protocol`: pura, paralelizable y
  testeable sin CEF.
- Workspace: cambiar `protocol` no recompila CEF; cambiar `cef` no recompila la UI. El enlace final
  sigue siendo uno.

**Fiabilidad**

- `FakeEngine` permite probar por primera vez: leases, `PLAN_TIMEOUT`, `CANCELLED`, shutdown,
  `LEASE_BUSY`, espacios desconocidos, límites.
- El cierre ordenado se mantiene: `close_all` + `closing_done` + deadline de 5 s.
- Un solo dueño del estado evita divergencias entre `List` y `pages`.

**Seguridad**

- La validación sigue en el borde (`Command::validate`), antes de tocar el motor.
- Redacción de URLs, cabeceras y consola se queda en `protocol` y se prueba ahí.
- Sandbox de CEF sin cambios; no se añade `--no-sandbox`.
- Sin dependencias nuevas obligatorias. `ureq` solo con `runtime/crux`; `gherkin` solo con
  `interfaces/gherkin`.
- `cargo-deny` (licencias/avisos) es opcional; no se introduce en la primera etapa.

## 12. Reglas de evolución

1. **Un dato, un dueño.** Si aparece duplicado, se elimina uno.
2. **El núcleo no hace I/O.** `protocol` no importa `std::fs`, `std::net` ni `ureq`.
3. **El puerto no conoce al adaptador.** `runtime` no importa `cef`.
4. **Enum para lo cerrado, trait para lo sustituible.** No al revés.
5. **Crate nuevo solo con justificación** (dependencia pesada distinta, segundo consumidor, prueba
   sin motor, API pública estable). Si no, módulo.
6. **La UI no dicta el núcleo.** Si la UI necesita algo, se expone como DTO o se lee del dueño.
7. **Cada feature nueva actualiza `capabilities` y su prueba.**
8. **Cada etapa termina en verde** (`fmt`, `clippy -D warnings`, `test`, `check` CEF).
9. **No se cambia el JSON sin versión de protocolo.** Los cambios aditivos van con `serde(default)`.
10. **La documentación de arquitectura se actualiza en el mismo commit** que el cambio estructural.

## 13. Qué NO se hará

- No se reescribe el motor CEF ni los callbacks que ya funcionan.
- No se introduce Tokio ni `async_trait`.
- No se crea un trait por comando ni un registro dinámico de comandos.
- No se abstrae WebView2/WKWebView.
- No se implementa un sistema de plugins.
- No se cambian códigos de error, nombres de comandos ni formas de JSON existentes.
- No se mueve código y se cambia comportamiento en la misma etapa.
