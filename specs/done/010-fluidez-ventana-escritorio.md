# 010 — Fluidez de la ventana de escritorio

> **Estado:** done — 2026-11-15 — medido antes/después con `bench/desktop_render.py` (ventana real, `DISPLAY=:0`, 4 espacios, redimensionado real): congelación al redimensionar de 2,1–4,2 s a ≤ 35 ms, subida de frames p95 de hasta 12 ms a ≤ 2,4 ms (release) y de 277 ms a 1,9 ms (debug); `cargo test --locked` y `cargo test -p nautaz-desktop` en verde; `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34, `e2e_s2_recording.py` 30/30, `smoke.py --desktop` PASS, `e2e_s2.py --headless` 171/171, `e2e_s3_linux.py` 46/0/1. Números en [`docs/benchmarks-desktop-render.md`](../../docs/benchmarks-desktop-render.md).

## Problema

Con 4 espacios abiertos la ventana `desktop` se sentía poco fluida y parecía congelarse al
redimensionarla en horizontal. Hipótesis de partida (leídas en el código, sin medir): CEF solo
avanza cuando egui repinta (bombeo externo una vez por frame), cada frame OSR se convierte dos
veces en CPU (BGRA→RGBA + desmultiplicado) en el hilo de UI y se sube entero, y el repintado
fijo cada 16 ms.

## Resultado esperado

Medir primero; quitar del hilo de UI el trabajo por frame que no aporta; bombear CEF cuando lo
pide; dibujar en la GPU que ya usa la pantalla; evaluar el pintado acelerado OSR (dmabuf) y
documentar el veredicto con evidencia. Sin regresiones en capturas, grabación ni modos sin
ventana.

## Alcance / no alcance

Alcance: `nautaz-desktop` (texturas, repintado, selección de GPU, instrumentación) y el gancho
`on_schedule_message_pump_work` de `nautaz-cef`. No alcance: cambiar el contrato del protocolo,
las capturas (siguen leyendo el frame CPU de `on_paint`), los bucles de `serve`/stdin (10 ms),
flags de Chromium, Windows/macOS, la importación dmabuf (ver R5).

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R1 | Instrumentación opt-in (`NAUTAZ_PERF=1`, ventana `NAUTAZ_PERF_WINDOW_MS`), apagada por defecto, JSON por stderr | Líneas `{"perf":"desktop",…}`: intervalo entre frames, `update`, bombeo CEF, subida de texturas, subidas/s, MB/s, hueco máximo entre bombeos, CPU del proceso, causas de repintado y peticiones de bombeo; `{"perf":"desktop-adapter"}` con GPU, backend y camino de subida. Tests `spec010_*` en `perf.rs` |
| R2 | Subida de frames sin conversión CPU | Textura wgpu `Bgra8Unorm` por espacio registrada como textura nativa de egui y `queue.write_texture` desde el buffer de CEF (ya premultiplicado). Fallback CPU de una pasada (backend GL, formato no soportado o `NAUTAZ_TEXTURE_UPLOAD=cpu`). Test `spec010_cpu_path_swaps_channels_in_one_pass` |
| R3 | Solo se sube lo que se dibuja | Tiles fuera de la vista del scroll y espacios ocultos por el modo maximizado no suben textura hasta volver a verse |
| R4 | CEF se bombea cuando lo pide y nunca menos de 60 veces/s, sin repintar a la frecuencia del monitor | `BrowserProcessHandler::on_schedule_message_pump_work` → waker de la ventana con tope de 1 frame cada 1/60 s desde el último (`FrameClock`, test `spec010_cef_requests_are_capped_after_the_last_frame`); respaldo de 1/60 s (CEF 154 nunca pide trabajo diferido); `request_repaint_after` compensa el `dt` que egui resta; órdenes de stdin y socket despiertan la UI al llegar. Sin cambio en `serve`/stdin (siguen a 10 ms; el gancho no hace nada sin waker) |
| R5 | GPU de la ventana | Por defecto `LowPower` (la GPU que escanea la pantalla en portátiles híbridos y la misma que usa Chromium); `WGPU_POWER_PREF=high` vuelve a la discreta. Es la causa de la congelación: con la NVIDIA + PRIME cada reconfiguración de swapchain al redimensionar paraba la UI 2–4 s |
| R6 | Veredicto sobre pintado acelerado OSR | Documentado con evidencia (sonda real con `shared_texture_enabled`): qué entrega CEF 154 en esta máquina, qué falta y qué costaría |

## Diseño

- `nautaz-desktop/src/perf.rs`: medición del hilo de UI; percentiles nearest-rank.
- `nautaz-desktop/src/textures.rs`: `Textures` (camino GPU/CPU, alta/baja por espacio, recreación
  si cambia el tamaño, liberación al cerrar el espacio). `Viewer::sync_texture` es el único punto
  de subida, llamado solo para el espacio que se pinta.
- `nautaz-cef/src/pump.rs`: `set_pump_waker` (una vez) y `schedule(delay_ms)`; `HostApp` expone un
  `BrowserProcessHandler` con `on_schedule_message_pump_work`.
- `nautaz-desktop/src/lib.rs`: `forward_waking` reenvía stdin y socket y pide un frame por orden;
  `FrameClock` + `repaint_after` (tope y respaldo de 1/60 s) sustituyen a
  `request_repaint_after(16 ms)` (que, restándole el `dt` previsto, equivalía a repintar siempre
  a la frecuencia del monitor); `wgpu_options()` (LowPower).
- `bench/desktop_render.py`: escenario reproducible sin internet (fixtures locales con animación
  CSS, canvas rAF y páginas estáticas), redimensionado programático X11 (python-xlib,
  ConfigureWindow ~60 Hz cruzando el umbral de 1/2 columnas), RTT de `space.list` por el socket
  y CPU del árbol de procesos.

## TDD

La lógica tocada no es crítica (no es protocolo, seguridad, políticas ni refs); se valida con
la medición y los E2E reales. Se añadieron tests unitarios de las piezas puras: percentiles e
instrumentación apagada (`perf.rs`), conversión de una pasada y selección del camino CPU
(`textures.rs`).

## Riesgos y límites

- El redimensionado es programático (ConfigureWindow tras quitar el maximizado de GNOME), no un
  arrastre interactivo de mutter con el ratón: no se movió el puntero del usuario.
- En portátiles cuya pantalla escanea la GPU discreta, `LowPower` dibujaría en la integrada con
  copia; `WGPU_POWER_PREF=high` lo revierte.
- El CPU total del árbol varía bastante entre corridas en esta máquina (p. ej. 62 % y 85 % en
  dos corridas iguales); se comparan sobre todo métricas del hilo de UI, que son estables.
- La conversión de colores ahora trata el buffer de CEF como premultiplicado (lo es); antes se
  premultiplicaba otra vez. Solo cambia en píxeles semitransparentes (fondo transparente OSR).
- R6: el pintado acelerado no se implementa en esta spec; ver el veredicto en el documento de
  benchmarks. Hacerlo exige una spec propia (readback para capturas/grabación, sincronización,
  código Vulkan `unsafe`).
