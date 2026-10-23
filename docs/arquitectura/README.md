# Arquitectura de Nautaz

Paquete de análisis y diseño para la reorganización de `src/` y la evolución a un workspace.

| Documento | Contenido |
|---|---|
| [`00-diagnostico.md`](00-diagnostico.md) | Estado actual, hallazgos con evidencia, fortalezas, comparación con Tracewright, fuentes y validación de la línea base |
| [`01-arquitectura-objetivo.md`](01-arquitectura-objetivo.md) | Comparativa de alternativas, decisión, árbol objetivo, crates, puerto, diagramas y reglas de evolución |
| [`02-adr.md`](02-adr.md) | Registro de decisiones arquitectónicas (ADR-001 a ADR-012) |
| [`03-plan-migracion.md`](03-plan-migracion.md) | Etapas 0–7, mapa de movimiento de `lib.rs`, validación por etapa, esfuerzo y criterios de aborto |

## Resumen de la decisión

**Monolito modular por funcionalidad con una sola costura hexagonal en la frontera con el motor.**

- `nautaz-protocol`: contrato JSON, validación y operaciones puras. Sin I/O.
- `nautaz-runtime`: daemon, espacios, leases, cancelación, perfil. Sin CEF.
- `nautaz-theme`: tokens de marca compartidos por el overlay CEF y la UI.
- `nautaz-cef`: `CefEngine` implementa `BrowserEngine`. Único crate con `unsafe`.
- `nautaz-interfaces`: CLI, MCP, Gherkin y cliente del socket.
- `nautaz-desktop`: UI egui/wgpu.
- `nautaz`: binario de composición.

La costura es un único trait síncrono (`BrowserEngine`) porque hay dos implementaciones reales
(CEF y fake de pruebas) y una futura posible (CDP). Los comandos siguen siendo un `enum` cerrado:
el compilador obliga a cubrir cada variante y no se paga despacho dinámico.

## Estado

Diseño propuesto. La implementación se ejecuta por etapas según
[`03-plan-migracion.md`](03-plan-migracion.md); cada etapa termina con `fmt`, `clippy`, `test` y
`check` de CEF en verde, y se registra en la tabla de la sección 4 de ese documento.

Estado actual: **Etapas 0–7 completadas**. Existen `nautaz-protocol`, `nautaz-runtime`,
`nautaz-theme`, `nautaz-cef`, `nautaz-interfaces` y `nautaz-desktop`; el binario compone, la
observabilidad usa `NAUTAZ_LOG` y `status` se sirve mediante `StatusView` mientras el modelo
interno vive en `nautaz-runtime::spaces`. Queda pendiente ARQ-08: la prueba de arquitectura contra
los manifiestos no existe; las fronteras solo las cubren los purity gates de CI.

## Regla de oro

> Un dato tiene un dueño. El núcleo no hace I/O. El puerto no conoce al adaptador. Enum para lo
> cerrado, trait para lo sustituible. Crate nuevo solo con justificación.
