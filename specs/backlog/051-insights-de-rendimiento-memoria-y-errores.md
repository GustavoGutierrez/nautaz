# 051 — Insights de rendimiento, heap snapshots y errores con source maps

> **Estado:** backlog — 2026-12-09 — Propuesta tras el análisis competitivo de diciembre de 2026 (hueco frente a Chrome DevTools MCP). Pendiente de decidir el inicio y D1.

## Problema

Nautaz mide, pero no dice qué corregir. Estado verificado en el código:

| Pieza | Dónde | Qué da hoy | Qué falta |
| --- | --- | --- | --- |
| `metrics` | `crates/nautaz-cef/src/engine.rs` (probe con `PerformanceObserver`), `crates/nautaz-protocol/src/metrics.rs`, `vitals.rs` | Navegación, FCP, tiempo de LCP, CLS total, Resource Timing, umbrales web.dev | Qué elemento es el LCP y en qué fase se pierde el tiempo; qué elementos se movieron en el CLS; INP siempre `available:false` («no interaction») |
| `trace` | `crates/nautaz-protocol/src/trace_summary.rs`, `engine/network.rs` | Tareas largas, tiempo del hilo principal por tipo, *layout shifts*, TBT | Qué script causa cada tarea larga, recursos que bloquean el render, ahorros estimados |
| `crux` | `crates/nautaz-protocol/src/crux.rs` | Datos de campo por URL u origen | Mostrarlos junto a los de laboratorio en una misma lectura |
| `console` | `on_console_message` en `engine.rs` | Mensaje, URL del script y línea | Columna, *stack trace* y la posición en el código fuente original (source maps) |
| `memory` | `crates/nautaz-protocol/src/memory.rs` (spec 011) | PSS por proceso y por espacio | Qué objetos ocupan el *heap* de JavaScript y qué crece entre dos momentos (fugas) |

Chrome DevTools MCP cubre esas faltas con Lighthouse, trazas con *insights*, *heap snapshots* y
*stack traces* resueltos con source maps. Un agente que arregla rendimiento o errores con Nautaz
tiene que adivinar la causa.

## Objetivo

Que cada lectura de rendimiento, memoria o error termine en una causa localizada y una acción:
«el LCP es `img.hero`, 1,8 s de los 2,6 s son descarga: sirve una imagen más pequeña», «esta
excepción viene de `src/cart/total.ts:42`», «entre las dos capturas crecieron 12 000 objetos
`Listener` retenidos por un nodo DOM desconectado».

## Alcance / no alcance

Dentro:

- Comando `insights` con hallazgos calculados en Rust puro a partir de `metrics`, `resources` y
  de una traza (TDD).
- Atribución de LCP, CLS e INP en el probe de `metrics`.
- Errores de JavaScript con *stack trace* y resolución por source maps.
- *Heap snapshots* bajo política, con resumen y comparación.
- MCP, pasos de plan donde tenga sentido, evidencia, informe portátil, pestaña «Rendimiento» de la
  ventana y documentación (skill y web).

Fuera:

- **Abrir un puerto de depuración remota** para herramientas externas: lo prohíbe
  `bootstrap.rs` («No insecure example flags: no remote-debugging port») y se mantiene.
- Ejecutar Lighthouse con Node dentro de Nautaz sin pasar antes por la decisión D1.
- Puntuaciones 0–100 «tipo Lighthouse» inventadas: Nautaz da hallazgos con datos medidos y sus
  umbrales documentados, no una nota propia que parezca la de Lighthouse.
- Perfilado de CPU con *flame chart* en la ventana (el archivo de traza ya abre en DevTools o
  Perfetto).

## Requisitos

### Insights de rendimiento

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| I01 | Atribución de LCP en `metrics`: elemento (ref, rol, nombre, `url` si es imagen) y fases (TTFB, retraso de carga, tiempo de carga, retraso de render) con Resource Timing. | En la fixture, el LCP señalado es la imagen esperada y las cuatro fases suman el LCP ± 1 ms. |
| I02 | Atribución de CLS: elementos desplazados (`LayoutShift.sources`) con su ref y la suma por elemento. | La fixture con un banner que empuja el contenido señala ese contenedor. |
| I03 | INP: con Event Timing durante la sesión, la peor interacción con su objetivo y sus fases (retraso de entrada, procesamiento, presentación). Sin interacciones sigue `available:false` con su motivo. | Un clic con un manejador lento de la fixture da un INP con ese objetivo y la fase de procesamiento dominante. |
| I04 | Comando `insights` (lectura, sin lease): hallazgos con `id` estable, `metric` afectada, `evidence` medida, `estimatedSavingsMs` solo cuando se pueda calcular de los datos, y `hint`. Lista inicial: `lcpBreakdown`, `renderBlocking` (hojas y scripts síncronos antes del primer pintado), `documentLatency` (TTFB, redirecciones, compresión), `imageDelivery` (imagen mayor que su caja), `clsCulprits`, `longTaskAttribution` (script y función de cada tarea larga, desde la traza), `thirdParties` (tiempo y bytes por dominio de terceros), `cacheHeaders`. | Cada hallazgo tiene una fixture que lo provoca y otra corregida donde desaparece (mismo patrón que `audit`, spec 043). |
| I05 | `insights {crux:true}` añade los datos de campo de `crux` junto a los de laboratorio, marcados como tales; sin clave, `CRUX_NO_API_KEY` en ese bloque sin anular el resto. | Prueba con el endpoint simulado de la spec F34. |
| I06 | Antes/después: `insights {save:"name"}` y `{against:"name"}` dan el veredicto por hallazgo (`fixed`, `improved`, `regressed`, `unchanged`), con la misma forma que Canopy `against` (spec 049). | El E2E corrige la fixture entre dos lecturas y obtiene `fixed`. |

### Errores con source maps

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| E01 | Excepciones no capturadas y rechazos de promesas con *stack trace* (URL, línea, columna y función por marco) desde la sesión DevTools del espacio (`Runtime.exceptionThrown`), en `console` y en la evidencia, redactados como hoy. | La fixture lanza una excepción en una función anidada y el stack tiene sus tres marcos. |
| E02 | Resolución con source maps: posición original (archivo, línea, columna, nombre) cuando el script declara `sourceMappingURL`. El mapa se lee solo del mismo origen que el script o de una carpeta local que el usuario indique (`sourceMaps:{dir}`), con tope de tamaño. | Con un bundle minificado de la fixture, el marco apunta al `.ts` original; con el mapa ausente, el marco queda sin resolver y dice por qué (`notFound`, `tooLarge`, `crossOrigin`, `invalid`). |
| E03 | Fragmento del código fuente original (±3 líneas) solo si el mapa trae `sourcesContent` o está en la carpeta local indicada. | Nunca se descarga un archivo fuente aparte desde la red. |

### Memoria de JavaScript

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| H01 | `heap snapshot` (`HeapProfiler.takeHeapSnapshot`) escribe un `.heapsnapshot` 0600 en una carpeta nueva de artefactos `heap` (precedencia de la spec 019, cuota y retención propias) y devuelve un resumen: tamaño total, recuento de nodos, los constructores con más tamaño propio y los nodos DOM desconectados. | El archivo abre en Chrome DevTools; el resumen coincide con el de DevTools en la fixture (constructores principales y recuento ± 1 %). |
| H02 | `heap compare` entre dos instantáneas del mismo espacio: crecimiento por constructor (objetos y bytes) y nuevos nodos DOM desconectados. | La fixture con una fuga deliberada señala su constructor como el de mayor crecimiento. |
| H03 | Tamaño retenido y cadena de retención del principal sospechoso. | Prioridad 2: se implementa si el cálculo del árbol de dominadores cabe en el presupuesto de tiempo medido (D3). |
| H04 | Política: un *heap snapshot* contiene cualquier cadena de la página, incluidos secretos. Requiere `policy heap:"allow"` (apagada por defecto, con lease), nunca viaja en el informe con perfil `share` y por MCP solo devuelve el resumen y la ruta. | TDD de la política; E2E: un secreto escrito con `fill` no aparece en el resumen ni en ninguna respuesta. |

## Decisiones abiertas

- **D1. Lighthouse.** Opciones:
  - **A.** Solo los hallazgos propios de I04 en Rust. Sin dependencias nuevas.
  - **B.** Lighthouse opcional, ejecutado por el Node del usuario a través de un puente que Nautaz
    controle, sin puerto de depuración abierto. Hay que comprobar si Lighthouse admite una conexión
    así y medir el coste.
  - **C.** El motor de análisis de trazas del frontend de DevTools ejecutado en un contexto aislado
    de CEF. Hay que comprobar su paquete, su licencia y su estabilidad.

  Propuesta: empezar por A, que cierra la mayor parte del hueco. Hacer un *spike* de B o C solo si
  los usuarios piden la puntuación de Lighthouse en sí.
- **D2.** Dependencia para leer source maps: un crate maduro (verificar licencia con `cargo deny`)
  o un lector propio de VLQ. Propuesta: el crate, si pasa `scripts/audit.sh`.
- **D3.** Tope de tiempo y memoria para resumir un *heap snapshot* grande en Rust, medido antes de
  prometer H03.
- **D4.** Superficie MCP: `insights` y el resumen del heap por `inspect`; `policy heap` nunca por
  MCP, igual que `evaluate`.

## TDD

Casos que deben fallar primero (lógica pura en `nautaz-protocol`):

1. I01: fases de LCP a partir de Navigation Timing + Resource Timing + la entrada de LCP; imagen
   servida desde caché; LCP de texto (sin recurso).
2. I02/I03: agregación de *layout shifts* por elemento; INP como la peor interacción por fases.
3. I04: cada regla con su entrada mínima y su caso corregido; `estimatedSavingsMs` ausente cuando
   faltan datos, nunca 0 inventado.
4. I06: veredictos `fixed`/`improved`/`regressed`/`unchanged`.
5. E02: decodificación de mapas (VLQ, `sections`, `sourceRoot`), posiciones límite, mapa inválido o
   demasiado grande, regla de origen.
6. H01/H02: resumen de un `.heapsnapshot` pequeño de fixture (constructores, DOM desconectado) y
   diferencia entre dos.
7. H04: validación de la política, lease, exclusión del perfil `share` y bloqueo por MCP.

## Evidencia esperada

- `cargo test --locked` en verde; `scripts/audit.sh` limpio si entra una dependencia.
- E2E `examples/e2e_s3_insights051.py` headless con una fixture local por hallazgo (imagen LCP
  pesada, CSS que bloquea el render, banner que provoca CLS, manejador de clic lento, bundle
  minificado con mapa, fuga de memoria), cada uno corregido después con `against` → `fixed`.
- Comparación manual registrada con Chrome DevTools sobre las mismas fixtures: elemento de LCP,
  culpables de CLS y constructores del heap coinciden.
- Ventana: la pestaña «Rendimiento» muestra los hallazgos (capturas en claro y oscuro).
- Catálogo MCP dentro del tope vigente (spec 021) o tope nuevo justificado.

## Dependencias y riesgos

- **Dependencias:** 026 (`trace`), F33 (`metrics`), F34 (`crux`), 024 (refs y AX para nombrar
  elementos), 049 (`against`), 019 (carpetas de artefactos), 044 (informe).
- **Coste de la medición.** Event Timing y la atribución añaden trabajo al probe de `metrics`; medir
  antes y después con `bench/perf.py`.
- **Heap snapshots grandes.** Una SPA real puede producir cientos de MB: tope de tamaño, escritura
  por streaming y error claro por encima.
- **Privacidad.** Los mapas y fragmentos de código fuente son del usuario; nunca entran en el perfil
  `share` del informe sin que se pida.
- **Expectativas.** Sin D1-B/C, Nautaz no da «la nota de Lighthouse». La documentación lo dice tal
  cual para no prometer paridad que no existe.
