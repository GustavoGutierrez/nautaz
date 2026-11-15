# 011 — Memoria por espacio y total de la aplicación

> **Estado:** done — 2026-11-15 — Linux: `memory`, `status.memory`/`space.list[].memory`, MCP `inspect memory`, etiquetas en la ventana; 311 tests (`cargo test --locked`), `nautaz-desktop` 35; `e2e_s3_memory.py` 41/0 headless y 42/0 en la ventana; regresiones `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34, `e2e_s2.py --headless` 171/171, `smoke.py` OK, `e2e_s1.py` 25/26 (UC02 = ratón real del usuario). Otras plataformas: `available:false` (`unsupported-platform`), compile-only.

Nota de numeración: `specs/009-rediseno-nautaz.md` es un documento del usuario que comparte el número 009 con `done/009-ventana-controlable-por-socket.md`; esta spec no lo modifica. Sus reglas de memoria (§11 y §7.2) son requisitos de esta spec.

## Problema y resultado esperado

Ni el agente ni la persona sabían cuánta RAM consume cada espacio. Se quiere lo que da el administrador de tareas de Chrome por pestaña: memoria por espacio en los tiles y por protocolo, y un total de la aplicación medido aparte.

## Alcance y no-objetivos

- Alcance: medición por proceso en Linux, atribución a espacios, total del árbol de procesos, comando `memory`, campo `memory` en `status`/`space.list`, MCP `inspect`, etiquetas en tiles, vista maximizada (y tooltip de la tira) y barra superior.
- No-objetivos: memoria por página dentro de un proceso, heap de JavaScript (ya está en `metrics` como dato de laboratorio), Windows/macOS (devuelven «no disponible»), histórico de mediciones.

## Diseño

**Fuente real.** Un hilo `nautaz-memory` (`nautaz-runtime/src/memory.rs`, nunca el hilo de UI) recorre `/proc` cada 2 s (`MEMORY_INTERVAL_MS`), se queda con los descendientes del proceso browser y lee de cada uno el **PSS** de `/proc/<pid>/smaps_rollup`; si no se puede leer, el **RSS** de `/proc/<pid>/status` (`metric:"rss"`; una suma con ambos es `"mixed"`).

**Atribución renderer → espacio.** CEF no expone PIDs. Verificado en esta máquina: los renderers sandboxed viven en su propio PID namespace (`getpid()` = 1, `NSpid: <real> <n> 1`) y conservan la línea de comandos del zygote (`--renderer-client-id` no aparece en `/proc/<pid>/cmdline`), así que ni un mensaje IPC con el PID ni la línea de comandos sirven. Solución:

1. El `App` de los subprocesos (`execute_process`) tiene un `RenderProcessHandler`; en `on_web_kit_initialized` el renderer lee `--renderer-client-id` de su línea de comandos global y renombra su hilo principal a `nautaz-r<id>` (`prctl(PR_SET_NAME)`, permitido por el seccomp del renderer). El browser lo lee en `/proc/<pid>/comm` (o en `task/*/comm`).
2. Los identificadores de frame de CEF son `<child id en hexadecimal>-<token>` (medido: `C-21F0…` es el hijo 12). Cada 2 s, solo si hay muestra nueva, el motor pide `frame_identifiers()` de cada espacio (frame principal y OOPIF) y obtiene sus child ids.
3. `attribute_memory` (puro, `nautaz-protocol/src/memory.rs`) cruza ambos: cada espacio suma sus procesos distintos; un proceso con frames de varios espacios es `shared-process` con `sharedWith`; el total de la app suma **cada proceso una vez**.

**Eventos frente a polling.** No hay eventos de memoria; el muestreo es periódico (2 s) y se adelanta al crear/cerrar un espacio y al cambiar cualquier `navigationId` (`request_now`). La ventana no repinta por la memoria: el texto cambia con la muestra; minimizada no hay trabajo visual extra y los agentes siguen recibiendo datos frescos.

**Tipos de proceso.** `browser` (raíz: host Nautaz + proceso browser de CEF; en la ventana incluye la UI egui), `renderer` (marcado), `gpu` (`--type=gpu-process` o hilos `GpuWatchdog`/`VizCompositorTh`), `utility` (`--type=utility`, con `subtype`), `zygote` (zygotes de un solo hilo) y `other` (hijo del zygote sin rol identificable, normalmente una utilidad sandboxed). Los renderers sin espacio (el renderer de reserva de Chromium, espacios cerrándose) cuentan en el total y aparecen en `unattributedRendererBytes`.

## Requisitos

| ID | Requisito |
| --- | --- |
| M1 | Fuente real documentada (`capabilities.memory`: `source:"linux-proc"`, `metric:"pss"`, `fallbackMetric:"rss"`, `scope:"process"`, `jsHeap:false`). |
| M2 | Alcance siempre de proceso; un proceso compartido entre espacios se etiqueta `shared-process` + `sharedWith` («RAM proceso» en la UI con explicación en el tooltip). |
| M3 | Nunca se suma dos veces un proceso: el total de la app es el árbol de procesos medido una vez, aparte de los espacios. |
| M4 | El heap de JavaScript no se presenta como memoria del navegador. |
| M5 | «No disponible» (`available:false` + `reason`: `not-measured`, `no-process`, `unsupported-platform`) cuando falta el dato; `0` solo si se midió 0. |
| M6 | Dato desactualizado: `measuredAt`, `ageMs` y `stale` (más de 10 s); un espacio que pierde su proceso conserva `lastBytes`/`lastMeasuredAt`. |
| M7 | Actualización cada 2 s fuera del hilo de UI, adelantada por eventos de espacio/navegación. |
| M8 | UI: tile y vista maximizada con `182 MB` junto al estado y tooltip (alcance, procesos, métrica, edad); tira con la memoria en el tooltip; total en la barra superior; ES/EN; tokens de tema. |
| M9 | Linux implementado; otros destinos compilan y responden «no disponible». |

## Contrato

- `memory` (nuevo, sin lease, `space?` 1–128): `{app, spaces:[{space, memory}], intervalMs, staleAfterMs}`. `memory {"space":"X"}` filtra; espacio desconocido → error.
- `status.memory` y `space.list[].memory`: `{available, reason?, bytes?, metric?, scope?, processes?:[{pid,type,rendererId?,bytes,metric,frames,sharedWith?}], measuredAt?, ageMs?, stale?, lastBytes?, lastMeasuredAt?}`.
- `app`: `{available, reason?, bytes, metric, processCount, byType{browser,renderer,gpu,utility,zygote,other}, unattributedRendererBytes, processes:[{pid,type,subtype?,rendererId?,bytes,metric,spaces}], measuredAt, ageMs, stale}`.
- MCP: `inspect` con `action:"memory"` (`space?`).
- Unidades en la UI: decimales (1 MB = 10⁶ bytes), separador decimal según idioma.

## TDD

Rojo verificado antes de implementar en: comando `memory`, fixtures de `status`, mapeo MCP y el id de frame hexadecimal (el primer parser decimal falló en el E2E con ids `C-…`/`E-…`). Los tests del modelo puro se escribieron junto con el módulo.


- `nautaz-protocol::memory::tests::m011_*` (16): parseo de `smaps_rollup`/`status`/`stat`, marcador, id de frame hexadecimal, clasificación, combinación de métricas, OOPIF, proceso compartido contado una vez, `no-process` con última medición, `mixed`, edad/stale, forma JSON.
- `src/tests.rs`: `m011_memory_command_is_read_only_and_space_is_optional`, `m011_memory_without_engine_is_unavailable_not_zero`.
- `tests/status_contract.rs`: fixtures con `memory` (`not-measured`).
- `nautaz-runtime::memory`: escaneo del propio proceso como `browser`, primera muestra del sampler.
- `nautaz-interfaces::mcp`: mapeo `inspect memory`.
- `nautaz-desktop::memory_ui::tests::m011_*` (4): formato de bytes, etiquetas compartida/desactualizada/no disponible, tooltip, total.

## Evidencia (Linux, 2026-11-15, binario debug `desktop,recording`)

`examples/e2e_s3_memory.py`: 41/0 con `serve --headless` y 42/0 con la ventana (`--window --shot`). Valores de una corrida contra `/proc`:

| Espacio | Reportado | `/proc` PSS | Procesos |
| --- | --- | --- | --- |
| Página con iframe de otro origen | 47,9 MB | 25,4 + 22,5 MB | 2 renderers (OOPIF) |
| Mismo sitio B | 24,1 MB | 24,1 MB | 1 |
| Mismo sitio C | 24,1 MB | 24,1 MB | 1 |
| Página que reserva 200 MB | 245,3 MB | 245,3 MB | 1 |
| App (13 procesos) | 739,4 MB | 739,4 MB (recorrido independiente del árbol) | browser 214, gpu 82, renderer 357, utility 42, zygote 37, other 7,5 MB |

- El par del mismo sitio **no** comparte renderer: cada espacio tiene su propio `RequestContext` (aislamiento F04) y Chromium no reutiliza renderers entre contextos. El etiquetado `shared-process` queda cubierto por TDD; el E2E comprueba la rama que ocurre.
- Renderer matado con SIGKILL → `available:false`, `reason:"no-process"`, `lastBytes`/`lastMeasuredAt`; `navigate` devuelve un renderer nuevo medido.
- Coste del muestreo: 0,38 s de CPU en 30 s (≈1,3 % de un núcleo; 0,09 s usuario, 0,29 s sistema) con 4 espacios y ~560 procesos en el sistema, binario debug; domina el kernel leyendo `smaps_rollup`. Un pase del recorrido de `/proc` sin descendientes: 2,6 ms (release) / 5,7 ms (debug).
- Captura de la ventana: barra con «RAM total 737 MB» y tiles con `245 MB`, `23 MB`, `24 MB`, `48 MB` junto a «Carga completa».
- Rendimiento de la ventana: no se reconstruyó `release`, así que no se ejecutó `bench/desktop_render.py`; el cambio de UI son dos etiquetas por tile y no añade repintados.

## Riesgos y límites

- La atribución depende del formato `<hex>-<token>` de los ids de frame de CEF 154 y del nombre del hilo; si cambian, el espacio queda `no-process` (nunca un número falso) y el total de la app sigue siendo correcto.
- La memoria de proceso incluye todo lo que ese renderer aloja; no es memoria de una página aislada.
- `browser` en la ventana incluye la UI egui y las texturas en memoria del host.
- Windows/macOS: sin implementación (`unsupported-platform`).
