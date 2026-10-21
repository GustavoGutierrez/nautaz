# 02 · Registro de decisiones arquitectónicas (ADR)

> Formato: contexto → alternativas → decisión → consecuencias. Estado inicial: **propuesto**.
> Se marca **aceptado** cuando la etapa correspondiente del plan termina en verde.

| ID | Decisión | Estado | Etapa |
|---|---|---|---|
| ADR-001 | Monolito modular híbrido con una sola costura hexagonal | propuesto | 1 |
| ADR-002 | Workspace de 7 paquetes | propuesto | 2–5 |
| ADR-003 | Puerto `BrowserEngine` síncrono y estático | propuesto | 3 |
| ADR-004 | `Command` como enum cerrado, sin trait por comando | propuesto | 1 |
| ADR-005 | Separar modelo de estado (`SpaceState`) de DTO de red (`StatusView`) | propuesto | 6 |
| ADR-006 | Errores: mismo JSON, códigos tipados, sin `From<String>` en el núcleo | propuesto | 1 |
| ADR-007 | Dependencias opcionales por feature con `dep:` | propuesto | 2–5 |
| ADR-008 | Sin runtime asíncrono; hilos + `mpsc` + message loop CEF | aceptado (ya es el diseño actual) | — |
| ADR-009 | Lints de workspace y prueba de arquitectura en CI | propuesto | 0 |
| ADR-010 | Sin sistema de plugins; el protocolo es el contrato de extensión | aceptado | — |
| ADR-011 | Sin abstracción multinavegador | aceptado | — |
| ADR-012 | Observabilidad estructurada con `tracing` | aceptado | 7 |

---

## ADR-001 · Monolito modular híbrido con una sola costura hexagonal

**Contexto.** Un solo crate de 16.936 líneas. El protocolo, el dominio, el daemon y el adaptador
CEF comparten archivos. No hay traits. El motor no se puede probar sin Chromium. La crítica
externa a hexagonal en Rust señala sobreindirección cuando no hay variación real.

**Alternativas.**
1. Hexagonal completa: puerto por feature, DTO por capa.
2. Clean Architecture: cuatro capas por feature.
3. Monolito modular por capas técnicas.
4. Feature-based en un crate.
5. Híbrida: features + una costura + workspace.

**Decisión.** Opción 5. Se organiza por funcionalidad (protocolo, runtime, motor, interfaces, UI)
y se aplica un único puerto donde existe una bifurcación real: motor real vs. motor falso/CDP.

**Consecuencias.**
- Positivas: límites verificables, daemon testeable sin CEF, coste de indirección mínimo.
- Negativas: seis manifiestos que mantener; disciplina para no crear traits especulativos.
- Riesgo: que la costura se use como excusa para abstraer todo. Se mitiga con la regla "enum para
  lo cerrado, trait para lo sustituible" y con revisión de ADR.

---

## ADR-002 · Workspace de 7 paquetes

**Contexto.** `nautaz-cef` y `nautaz-desktop` tienen dependencias nativas pesadas. El protocolo se
usa en todos los modos, incluido el binario sin motor. `gherkin` y `ureq` solo se necesitan en
adaptadores concretos.

**Alternativas.**
1. Un crate con módulos y features.
2. Workspace de 7 paquetes.
3. Workspace de 10+ paquetes (un crate por módulo).

**Decisión.** Opción 2: `nautaz-protocol`, `nautaz-runtime`, `nautaz-theme`, `nautaz-cef`,
`nautaz-interfaces`, `nautaz-desktop`, `nautaz`.

**Actualización (Etapa 4).** Se añadió `nautaz-theme` al comprobar que CEF (overlay del cursor) y
desktop (UI) comparten tokens; duplicar HEX en dos crates habría violado la regla de marca.

**Consecuencias.**
- `cargo test -p nautaz-protocol` no compila CEF ni red.
- `cargo check --features cef-check,desktop` sigue funcionando desde la raíz si el paquete `nautaz`
  es miembro por defecto.
- La matriz de features se vuelve explícita; hay que evitar unificación accidental con
  `default-features = false` en dependencias internas.
- `nautaz-crux`, `nautaz-mcp`, `nautaz-profile` **no** se crean: no cumplen el criterio.

---

## ADR-003 · Puerto `BrowserEngine` síncrono y estático

**Contexto.** `Engine::execute(&mut self, Command) -> Result<Value, CommandError>` ya existe en
`native.rs` con la firma correcta, pero es un tipo concreto soldado al daemon. CEF exige el hilo UI
y su propio message loop. Se necesita ejecutar el daemon en pruebas sin Chromium.

**Alternativas.**
1. Dejar el tipo concreto y probar solo con E2E.
2. Trait asíncrono (`async_trait`).
3. Trait síncrono con despacho estático (`fn serve<E: BrowserEngine>`).
4. Trait object (`Box<dyn BrowserEngine>`) en todas partes.

**Decisión.** Opción 3. Cuatro métodos: `tick`, `execute`, `close_all`, `closing_done`.

**Consecuencias.**
- `FakeEngine` habilita pruebas de daemon, leases, plan, cancelación y shutdown.
- Sin `Send`/`Sync` artificiales: el motor vive en su hilo.
- Si en el futuro se elige motor en runtime, se usa `Box<dyn BrowserEngine>` **solo** en el punto de
  composición; el resto del código no cambia.
- `surfaces()` queda fuera del trait: es contrato de la UI con `CefEngine`, no del daemon.

---

## ADR-004 · `Command` como enum cerrado, sin trait por comando

**Contexto.** 39 variantes, serializadas con `#[serde(rename)]`, con validación por variante. El
conjunto lo controla el proyecto, no un tercero.

**Alternativas.**
1. Un trait `CommandHandler` por comando con registro dinámico.
2. Enum + `match` exhaustivo.
3. Enum + tabla de funciones.

**Decisión.** Opción 2.

**Consecuencias.**
- Añadir una variante rompe la compilación en todos los puntos que deben cubrirla: es una virtud.
- Sin coste de despacho dinámico ni `Box<dyn>`.
- El `match` de `execute` es grande; se parte por dominio en módulos, no en traits.

---

## ADR-005 · Separar modelo de estado (`SpaceState`) de DTO de red (`StatusView`)

**Contexto.** `SpaceState` se serializa como `status` pero contiene nueve campos privados con
`#[serde(skip)]` (lease, revisión de snapshot, flags de navegación, redirects pendientes) y tres
campos públicos omitidos. El contrato de `status` no está declarado en ningún tipo.

**Alternativas.**
1. Dejar `SpaceState` como DTO (statu quo).
2. `StatusView` explícito en `protocol`, construido desde `SpaceState` en `runtime`.
3. Serializador manual.

**Decisión.** Opción 2, con **prueba dorada** del JSON actual antes de mover nada.

**Consecuencias.**
- El contrato de `status` queda escrito y probado; los campos internos pueden evolucionar.
- `SpaceState` se muda a `runtime`; `protocol` deja de conocer leases y revisiones.
- Coste: un mapeo más y una prueba dorada que mantener.
- Se ejecuta en la Etapa 6, no antes: primero la estructura, después el modelo.

---

## ADR-006 · Errores: mismo JSON, códigos tipados, sin `From<String>` en el núcleo

**Contexto.** `CommandError { code: String, message: String }` con `impl From<String>`. Los códigos
son literales repartidos (`LEASE_REQUIRED`, `STALE_REFERENCE`, …). El JSON ya es contrato público.

**Alternativas.**
1. Mantener todo como cadenas.
2. `thiserror` con un enum por capa y `#[serde(tag = "code")]`.
3. Mantener el struct y añadir constructores + constantes `ErrorCode`.

**Decisión.** Opción 3. El JSON no cambia: `{"code": "...", "message": "..."}`. Se añade
`ErrorCode` (constantes `&'static str` o enum con `as_str()`), constructores por caso y se elimina
`From<String>` de los caminos de dominio (se conserva solo en bordes de compatibilidad).

**Consecuencias.**
- Compatibilidad total con clientes actuales.
- Los typos de código pasan a ser errores de compilación.
- `CommandError::details` se conserva tal cual.
- No se introduce `thiserror` en `protocol` para no añadir dependencia; sí puede usarse en
  `runtime`/`cef` si aporta.

---

## ADR-007 · Dependencias opcionales por feature con `dep:`

**Contexto.** Hoy `cef`, `png`, `eframe` y `wgpu` ya son opcionales. `gherkin` y `ureq` no lo son,
aunque solo los usan adaptadores concretos.

**Alternativas.**
1. Todo obligatorio.
2. Features con `dep:` en cada crate.
3. Crates separados para cada dependencia.

**Decisión.** Opción 2.

**Consecuencias.**
- `cargo test -p nautaz-protocol` compila solo serde/serde_json/url/uuid.
- `nautaz-interfaces` con `default-features = false` puede construir solo el cliente.
- Hay que probar la matriz: `--no-default-features`, `--features mcp`, `--features gherkin`,
  `--features cef-engine`, `--features desktop`. Se añade a CI.
- Riesgo de unificación de features en workspace; se mitiga con dependencias internas
  `default-features = false` y la matriz anterior.

---

## ADR-008 · Sin runtime asíncrono; hilos + `mpsc` + message loop CEF

**Contexto.** CEF es callback + message loop en el hilo UI. El daemon ya usa hilos y canales. El
proyecto no tiene Tokio.

**Alternativas.**
1. Tokio + `async_trait`.
2. Hilos + `mpsc` + `recv_timeout` + `tick()`.

**Decisión.** Opción 2 (ya implementada). Se documenta para que no se revierta por moda.

**Consecuencias.**
- Modelo mental simple y compatible con CEF.
- Las esperas (`wait`, `act`, `plan`) bombean el message loop; no bloquean Chromium.
- La cancelación es cooperativa por generaciones.
- Si algún día se añade un cliente HTTP concurrente masivo, se aísla en su módulo, no se convierte
  el núcleo en asíncrono.

---

## ADR-009 · Lints de workspace y prueba de arquitectura en CI

**Contexto.** CI solo ejecuta `cargo test` y un `cargo check` de CEF. No hay fmt, ni clippy, ni
verificación del grafo de dependencias. `clippy` reporta 9 advertencias.

**Alternativas.**
1. Confiar en la convención y en la revisión humana.
2. Añadir fmt + clippy `-D warnings` + una prueba que lea los manifiestos.
3. `cargo-deny` con reglas de grafo (no expresa bien aristas internas).

**Decisión.** Opción 2.

**Consecuencias.**
- `tests/architecture.rs` en el paquete `nautaz` lee los `Cargo.toml` y afirma el conjunto de
  aristas permitido (tabla de `01-arquitectura-objetivo.md`).
- Se eliminan las 9 advertencias antes de activar `-D warnings`.
- `unsafe_code = "deny"` en el workspace; `#[allow]` local solo en `nautaz-cef`.
- Coste: una prueba más que actualizar cuando se justifique una arista nueva.

---

## ADR-010 · Sin sistema de plugins; el protocolo es el contrato de extensión

**Contexto.** Se pide extensibilidad. No hay terceros, ni formato de plugin, ni sandbox, ni casos
de uso concretos.

**Alternativas.**
1. Sistema de plugins con carga dinámica.
2. Protocolo estable + `capabilities` + versión.
3. WASM embebido.

**Decisión.** Opción 2 ahora. Los plugins quedan como posibilidad futura, no como deuda.

**Consecuencias.**
- Se evita una capa de ABI, versionado y seguridad que hoy no tiene demanda.
- La extensión real ocurre por: nuevos comandos, nuevas tools MCP, nuevos pasos Gherkin, nuevos
  runners sobre el cliente.
- Si aparece la necesidad, el punto de entrada natural es `nautaz-interfaces`, no el núcleo.

---

## ADR-011 · Sin abstracción multinavegador

**Contexto.** El producto usa CEF y solo CEF. Se podría abstraer para WebView2/WKWebView.

**Alternativas.**
1. Trait `Browser` genérico con implementaciones por plataforma.
2. CEF encapsulado en un crate; sin abstracción de motores.

**Decisión.** Opción 2. El puerto `BrowserEngine` **no** es una abstracción multinavegador: es una
costura de prueba y de sustitución interna (CEF real vs. falso/CDP).

**Consecuencias.**
- No se paga el coste de una API común mínima que no puede expresar OSR, DevTools ni probes.
- Un motor alternativo futuro sería un crate nuevo que implemente el puerto, sin tocar el daemon.
- La UI sigue acoplada a `CefEngine` porque necesita frames; es deliberado.

---

## ADR-012 · Observabilidad estructurada con `tracing`

**Contexto.** 19 `eprintln!`, sin id de petición, sin latencias, sin niveles.

**Alternativas.**
1. Mantener `eprintln!`.
2. `tracing` + `tracing-subscriber` con nivel por env (`NAUTAZ_LOG`).
3. `log` + `env_logger`.

**Decisión.** Opción 2, implementada en la Etapa 7 (antes que la 6 por decisión explícita).

**Implementación (commit `6fe129a`).**
- `nautaz_runtime::init_logging()` instala un subscriber a **stderr**; `NAUTAZ_LOG` controla el
  filtro (default `warn`).
- Cada petición registra `request_id`, `method`, `space`, `duration_ms`, `ok` y `error_code`.
- `stdout` queda reservado para las respuestas JSON del protocolo; ANSI solo cuando stderr es un
  terminal.
- El daemon y el bootstrap usan `tracing`; los `eprintln!` restantes son mensajes de cara al
  usuario (CLI, Gherkin, desktop).

**Consecuencias.**
- Cada petición registra `request_id`, comando, espacio, duración y código de error.
- Se puede diagnosticar el daemon sin reproducir con Chromium.
- Añade dos dependencias; se justifica por operación, no por arquitectura.
- No se mezcla con el refactor: primero estructura, después observabilidad.
