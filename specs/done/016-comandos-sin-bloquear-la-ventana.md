# 016 — Comandos sin bloquear la ventana de escritorio

> **Estado:** done — 2026-11-15 — paseo real con tres cursores concurrentes: hueco máx. de frame de la UI 41 ms (0 frames > 50 ms; antes bloqueos de hasta 3,4 s), quietud exacta del vídeo 91,7 s → 12,2 s (máx. 2,73 → 1,0 s, toda en la escena maximizada estática); bench de la mezcla del paseo: 57–58 congelaciones ≥ 100 ms → 0, hueco máx. 3380 → 29 ms; 390 tests + 116 `nautaz-desktop`, clippy/fmt limpios, regresión headless y de ventana completa en verde. Números en [`docs/benchmarks-desktop-render.md`](../../docs/benchmarks-desktop-render.md).

## Problema

El vídeo del paseo (`docs/demos/demo_paseo_nautaz.py`, x11grab de la ventana a 30 fps, 142,6 s)
no es fluido. `ffmpeg freezedetect` (n=0.001, d=0.1) sobre ese vídeo: **239 congelaciones de la
ventana entera ≥ 100 ms, 105 s congelados en total, p95 1,87 s, máx. 3,33 s, 35 de más de 1 s**,
con una página animada y el cursor del agente en pantalla. Causa (leída en el código y medida):
la ventana ejecuta cada orden de forma síncrona dentro de `update()` de egui; mientras la orden
espera a la página (probe JS, DevTools, frame fresco, callback del PDF, ritmo de arrastre/touch)
el hilo de UI bombea CEF en un bucle anidado y egui no puede repintar. Secundario: OSR
`windowless_frame_rate` 15 limita las animaciones de las páginas a 15 fps.

## Resultado esperado

Ninguna orden bloquea el hilo de UI más de un frame (~16 ms) con su propio trabajo; la ventana
sigue pintando (páginas, cursor del agente, paneles) mientras una orden espera. Los espacios que
la ventana dibuja pintan a más de 15 fps con un coste de CPU medido. Sin cambios de contrato ni
regresiones en `serve`/stdin/headless.

## Alcance / no alcance

Alcance: ejecución de órdenes en la ventana (`nautaz-desktop`), los puntos de espera del motor
(`nautaz-cef`), un modelo puro de planificación y un helper de corrutinas en `nautaz-runtime`,
la tasa OSR de los espacios dibujados, instrumentación y bench. No alcance: cambiar el contrato
del protocolo; intercalar órdenes de espacios distintos (ver D1); paralelizar `serve`/stdin
(mantienen su bucle síncrono: cambiaría la latencia y el orden sin pedirlo); Windows/macOS.

## Decisiones

- **D1 — carril principal: órdenes del motor de una en una, en orden de llegada** (socket de
  un frame antes que stdin de ese frame), igual que el bucle síncrono. La tarea principal tiene
  el motor (`&mut Engine`); intercalar dos órdenes que lo usan exigiría aliasing del motor
  (inseguro) o reescribirlo; se descarta.
- **D1b — carril lateral para entrada local a la página.** Medido con cursores concurrentes:
  con D1 sola, un `mouseMove` de otro espacio esperaba a cualquier orden que ocupara el motor
  (≈0,7 s por movimiento del espacio con evidencia, 450 ms por swipe) y los cursores se paraban
  en el vídeo aunque la UI pintaba. `mouseMove`, `hover`, `click`, `wheel`, `scrollBy` y `touch` de un espacio sin
  evidencia activa se ejecutan con *handles* clonados de su página (`InputLane`: navegador CEF +
  superficie `Arc` + registro de cancelación), sin tocar el motor: misma validación, lease,
  código de entrada y borrado de secretos. Reglas (`scheduler::Planner`, TDD): por espacio se
  conserva siempre el orden de llegada y nunca corren dos tareas del mismo espacio; el carril
  principal es FIFO; las órdenes globales (sin `space`: `space.create`, `capabilities`,
  `layout`, ganchos `ui.*`…) son barreras; la elegibilidad se decide al arrancar (si el espacio
  empezó a grabar evidencia entretanto, va por el carril principal y queda en la evidencia). La
  entrada de Actividad del carril lateral se apunta cuando el motor queda libre.
- **D2 — tareas cooperativas con corrutinas apiladas en el mismo hilo** (`corosensei` 0.3,
  MIT/Apache-2.0) en vez de reescribir ~50 órdenes como máquinas de estados. Cada punto de
  espera (`do_message_loop_work()` + `sleep` en un bucle) pasa a `pump::wait_pump()` /
  `pump::pause()`: fuera de una tarea son exactamente lo de antes; dentro, suspenden la tarea y
  el *driver* de la ventana bombea CEF en su propia pila, sigue reanudando mientras dure el
  *slice* del frame y si no deja pintar a egui. CEF sigue en su hilo de UI; su bucle de mensajes
  y sus callbacks nunca corren en la pila de la corrutina; las tareas leen los resultados del
  estado compartido que rellenan los callbacks (sin bucles anidados).
- **D3 — `cancel` nunca espera en la cola.** El socket ya lo responde el hilo del listener; un
  `cancel` por stdin en la ventana ahora va directo al registro de cancelación aunque una tarea
  tenga el motor (antes esperaba al final de la orden en curso). Al cerrar la ventana con una
  tarea en marcha se cancela todo una vez y se cierra cuando termina.
- **D4 — trabajo de CPU fuera del hilo de UI**: la codificación PNG (capturas, frames de
  evidencia) corre en un hilo con ámbito (`cooperative::offload`) mientras la tarea cede.
- **D6 — el cursor de agente dibujado sigue toda la entrada.** Medido en el vídeo: solo `click`
  movía el cursor dibujado (`status.cursor`), así que los deslizamientos de `mouseMove`/`hover`
  no se veían. `SpaceState.pointer` (interno, nunca serializado) guarda el último punto de
  `click`/`mouseMove`/`hover`/`wheel`/`drag`; la ventana lo dibuja. `status.cursor`, capturas y
  grabación mantienen su contrato (último clic, F09).
- **D7 — preferencias sin esperar al disco**: `Prefs::write_in_background` guarda
  `desktop.json` en un hilo que se queda con la última versión y se vacía al cerrar (el
  `sync_all` en el hilo de UI llegó a 373 ms al cambiar de pestaña del inspector).
- **D5 — tasa OSR por visibilidad**: los espacios dibujados en la ventana pintan a
  `NAUTAZ_WINDOW_FPS` (por defecto 30, ver medición); los no dibujados (ocultos por el
  maximizado, filtrados o fuera del scroll, con 1 s de gracia) y `serve`/headless siguen a 15.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R1 | Medir primero | `NAUTAZ_PERF` añade `commandSliceMs` (UI por frame en órdenes), `commandBlockMs` (racha más larga de cada orden), `commandBlockByMethodMs`, `commandTotalMs`, `commands`, `framesOver50ms`; `bench/desktop_commands.py` repite la mezcla del paseo con un espacio animado visible, graba la ventana (x11grab) y pasa `freezedetect`; base en este documento |
| R2 | Órdenes sin bloquear la UI | Con la mezcla del paseo: hueco máximo entre frames y racha máxima por orden ≤ ~16 ms de trabajo propio en release; ninguna congelación de la ventana > 100 ms en el vídeo del bench |
| R3 | Orden y cancelación | Carril principal FIFO de una en una, carril lateral solo para entrada local a otra página, orden por espacio siempre, globales como barrera, `cancel` inmediato, cierre ordenado (cancela y espera a todas las tareas); timeouts/deadlines de `wait`/`act`/`plan` en tiempo de pared; leases intactos. Tests `s016_*` de `scheduler.rs` y `cooperative.rs` |
| R4 | `serve`/stdin/headless sin cambios de comportamiento | Fuera de una tarea los puntos de espera son los de antes; regresión headless completa en verde |
| R5 | Tasa OSR de los espacios dibujados | `NAUTAZ_WINDOW_FPS` 1..=60 (defecto justificado por CPU medido); ocultos/`serve` a 15; la grabación F31 sigue funcionando (su pacer elige frames de `on_paint`) |
| R6 | Fluidez del paseo | Paseo real en release con `--screen-record`: distribución de congelaciones antes/después, hueco máximo de frame y RTT del socket |

## TDD

Lógica crítica de planificación (orden, cancelación, timeouts, deadlines) con tests primero,
vistos fallar (`unimplemented!`) antes de implementar:

- `nautaz-runtime/src/scheduler.rs`: `Slice::after` (pump dentro del slice → reanudar; fuera →
  ceder al frame siguiente; sleep corto dentro → dormir y reanudar; sleep largo → ceder con su
  hora; sleep vencido → reanudar sin pasar del presupuesto) y `Planner` (entrada de otro espacio
  corre mientras una orden espera; nunca adelanta a su propio espacio ni a un trabajo anterior
  encolado de su espacio; una orden espera a la entrada lateral en curso de su espacio; carril
  lateral serializado por espacio y paralelo entre espacios; globales como barrera; candidato
  que perdió su carril va al principal; al cerrar rechaza y no arranca nada; `cancel`
  inmediato). La primera versión (`JobQueue`, FIFO global) se sustituyó por `Planner` tras medir
  los cursores concurrentes; el test del candidato que pierde el carril se escribió junto con el
  cambio de la firma de `next`, no antes.
- `nautaz-runtime/src/cooperative.rs` con corrutinas reales: fuera de tarea `pump`/`sleep` son
  los de antes; dentro, bombea el driver y nunca el fallback; una tarea espera estado que
  producen sus bombeos (como un probe); un slice devuelve el hilo aunque la tarea siga
  esperando; sleep largo cede con su hora y no se reanuda antes; timeouts en tiempo de pared
  con slices escasos; cancelación vista en la siguiente reanudación; tiempo propio medido sin
  contar bombeos; pánico propagado sin dejar el hilo «dentro» de una tarea; soltar una tarea
  suspendida la desenrolla y libera sus préstamos; `offload` en línea fuera y en un hilo dentro.
- `nautaz-desktop/src/frame_rate.rs`: `NAUTAZ_WINDOW_FPS` (rango de CEF) y tasa por visibilidad.
- `nautaz-desktop/src/settings.rs`: `s016_background_writes_keep_the_latest_settings_and_flush_on_drop`.

## Evidencia

Máquina: i7-12700H, Intel Alder Lake-P (Vulkan), X11/GNOME, 2026-11-15. Detalle y método en
[`docs/benchmarks-desktop-render.md`](../../docs/benchmarks-desktop-render.md) (sección spec 016).

| Medida | Antes (0.1.4) | Después |
| --- | --- | --- |
| Bench `desktop_commands.py` (release, 3 rondas): hueco máx. de frame | 3380 / 3371 ms | 29 ms |
| Ídem: racha máx. de una orden en el hilo de UI | = `update` (3376 ms) | 7,6 ms |
| Ídem: congelaciones del vídeo ≥ 100 ms | 57 / 58 (máx. 3,4 s) | 0 |
| Ídem: `screenshot hideOverlays` | `CAPTURE_TIMEOUT` 3/3, 2/3 | 0 fallos |
| Paseo real: hueco máx. de frame (`NAUTAZ_PERF`) | — | 41 ms, 0 frames > 50 ms |
| Paseo real: quietud exacta ≥ 100 ms (número / total / máx.) | 200 / 91,7 s / 2,73 s | 47 / 12,2 s / 1,0 s |
| Paseo real: `freezedetect` ≥ 100 ms | 239 / 105,4 s / 3,33 s | 130 / 42,7 s / 1,57 s |
| Paseo real: RTT `mouseMove` de los cursores concurrentes p50/p95/máx. | — | 11 / 27 / 412 ms |
| RTT `space.list` (socket) p50 / máx. | 13 / 22 ms | 13 / 26 ms |
| CPU 4 espacios animados visibles (árbol, 1 núcleo) 15 → 30 fps | 51–60 % | 84–90 % |

Pruebas:

- `cargo test --locked`: 390 (103 raíz + 2 arquitectura + 3 contrato + 15 interfaces + 133
  protocolo + 90 runtime + 9 theme + 35 update); `cargo test --locked -p nautaz-desktop`: 116;
  `cargo clippy --workspace --all-targets --features cef-check,desktop` y `cargo fmt --check`
  limpios.
- Headless (`cef-engine,recording`): `e2e_s2.py --headless` 171/171, `e2e_s3_linux.py` 46/0/1
  (GAP conocido), `e2e_s2_cancel.py` 13/13, `e2e_s2_plan.py` 12/12, `e2e_s2_capture.py` 13/13,
  `e2e_s3_pdf.py` 52/0, `e2e_s3_canopy.py` 60/0, `e2e_s3_activity.py` 29/0,
  `e2e_s2_recording.py` 30/30, `e2e_s2_evidence.py` 21/21, `e2e_s2_mcp.py` 33/33, `smoke.py`
  PASS, gates S2 190/0/0 (los de `serve` con `DISPLAY=:0`, sin ventana).
- Ventana (`desktop,recording`): `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34,
  `e2e_s3_redesign.py --real` 83/0, `e2e_s3_memory.py --window` 41/0, `e2e_s3_canopy.py
  --window` 14/0, `e2e_s3_activity.py --window` 31/0, `smoke.py --desktop` PASS.
- Paseo (`demo_paseo_nautaz.py`, release, ritmo normal, sitios reales): 9/9 escenas, 0 errores
  de los cursores, 5 827 órdenes.

## Riesgos y límites

- D1: dos órdenes que usan el motor no se intercalan; un `wait`/`act`/`plan` largo retrasa las
  órdenes del motor de otros espacios (no la UI ni la entrada lateral). La entrada lateral cubre
  `mouseMove`, `hover`, `click`, `wheel`, `scrollBy` y `touch`; `type`/`fill`/`press`/`drag` y las
  lecturas siguen en el carril principal.
- Las entradas de Actividad del carril lateral se apuntan cuando el motor queda libre: su orden
  relativo con las del carril principal puede diferir en milisegundos.

- Corrutinas apiladas: el código de las órdenes llama a CEF (crear navegador, input,
  JavaScript) desde una pila de 16 MiB reservada con `mmap` (página de guarda). El bucle de
  mensajes de Chromium y sus callbacks corren solo en la pila del hilo.
- Mientras una orden espera, el estado que la UI lee del motor (superficies, memoria, Canopy) es
  la copia del último frame libre; las superficies son `Arc` compartidos, así que las páginas
  siguen animándose. Las acciones de la ventana sobre el motor (layout, menú Canopy, lecturas del
  inspector) entran en la misma cola y esperan su turno.
- `Engine::tick` (eventos de popups/diálogos, recarga de memoria, Canopy, refresco de
  grabación) no corre mientras una tarea tiene el motor; igual que antes, cuando la orden
  bloqueaba el hilo entero.
