# Benchmarks de la ventana de escritorio: fluidez al pintar y redimensionar

Evidencia de la [spec 010](../specs/done/010-fluidez-ventana-escritorio.md). Mide la ventana
`desktop` real (CEF 154 OSR + egui/wgpu) con 4 espacios, antes y después de los cambios. Se
publican todas las corridas comparables, también las que salieron peor.

## Cómo reproducir

```bash
cargo build --release --locked --features desktop,recording   # lo que instala el .deb
export DISPLAY=${DISPLAY:-:0}
python3 bench/desktop_render.py target/release/nautaz --animated 4 --json /tmp/a4.json
python3 bench/desktop_render.py target/release/nautaz --animated 1 --env WGPU_POWER_PREF=high
```

- Abre la ventana real con `NAUTAZ_PERF=1` (`NAUTAZ_PERF_WINDOW_MS=1000`) y la maneja por su
  socket (spec 009). Sin internet: 4 fixtures en `127.0.0.1` — animación CSS (`/anim`), canvas
  con `requestAnimationFrame` (`/canvas`), documento largo (`/doc`) y rejilla (`/grid`).
  `--animated N` = N espacios animados y el resto estáticos. Viewport de cada espacio 1280×800.
- Fases: `idle` 6 s → `resize` 10 s → `after` 4 s. En `resize` el ancho oscila entre 1400 y
  800 px en pasos de 20 px a ~60 Hz (ConfigureWindow por python-xlib), cruzando el umbral de
  1/2 columnas (860 px). No es un arrastre interactivo con el ratón: no se mueve el puntero del
  usuario. GNOME maximiza al abrir una ventana que casi llena el monitor y luego ignora
  ConfigureWindow: el script quita `_NET_WM_STATE_MAXIMIZED_*` antes (sin eso la fase `resize`
  no redimensiona nada; las primeras corridas de esta sesión cayeron en esa trampa y se
  descartaron). El JSON guarda los anchos vistos por fase (`widths`).
- Base («antes») medida con el mismo binario y un conmutador temporal que reproducía el camino
  previo (doble conversión CPU, `request_repaint_after(16 ms)`, GPU por defecto de egui) y que se
  retiró después; las corridas base y nuevas van intercaladas. Resultados crudos en
  `bench/results/2026-11-15-desktop-render/`.
- Métricas de la ventana (líneas `{"perf":"desktop"}` por stderr, ver `crates/nautaz-desktop/src/perf.rs`):
  intervalo entre frames, tiempo en `update`, bombeo CEF (`do_message_loop_work`), subida de
  texturas por frame, subidas/s, hueco máximo entre bombeos y CPU del proceso navegador. Por
  fase: mediana de los p50 por ventana de 1 s, máximo de los p95 y de los máximos.
- CPU del árbol (navegador + GPU + renderers) en la fase, sobre un núcleo, y RTT de
  `space.list` por el socket cada 100 ms (se responde en el hilo de UI: muestra bloqueos).
- Ventana en el monitor interno (eDP-1, 1920×1080 a **144 Hz**) salvo que se diga otra cosa.

## Entorno

| Elemento | Valor |
|---|---|
| Base | `d1f53e4` + trabajo sin commit de las specs 008/009 |
| CEF | `=154.5.0` (Chromium 154.0.8037.98), OSR `windowless_frame_rate` 15 |
| egui | eframe/egui-wgpu 0.33.3, wgpu 27, `PresentMode::AutoVsync` |
| CPU | Intel Core i7-12700H, 20 hilos |
| GPU | Intel Alder Lake-P GT2 (Mesa 23.2.1, iris/ANV) + NVIDIA RTX 4070 Laptop (595.99.02) |
| Pantalla | X11 (GNOME), 4 monitores: eDP-1 144 Hz y DP-1 60 Hz en la Intel; DP-1-0 y HDMI-1-0 vía NVIDIA |
| SO | Linux 6.8.0-149-generic x86_64 |
| Fecha | 2026-11-15 |

Nota: el aviso de wgpu `Detected skylake derivative running on mesa i915` lo emite el
adaptador GLES de wgpu al enumerar la Intel; la GPU es Alder Lake, no Skylake, y la ventana usa
Vulkan.

## Diagnóstico (antes)

1. **La congelación al redimensionar es la GPU discreta.** egui-wgpu elige por defecto
   `PowerPreference::HighPerformance`: la ventana se dibujaba en la NVIDIA (Vulkan) sobre una
   pantalla X11 que escanea la Intel, con copia PRIME en cada `present`. Al redimensionar, cada
   reconfiguración de la swapchain se quedaba hasta **2,1–4,2 s** sin frames (intervalo máximo
   y RTT de 2–4 s en todas las corridas base con redimensionado real). Con la Intel no pasa
   (máx. 27–42 ms). Con el código nuevo y `WGPU_POWER_PREF=high` vuelve el bloqueo (2,2 s):
   es la GPU, no el resto de cambios.
2. **Conversión CPU de cada frame en el hilo de UI.** `Frame::rgba()` (clon + swap) y
   `ColorImage::from_rgba_unmultiplied` (otra copia + premultiplicado): 3,5–12 ms p95 por frame
   en release con 4 animaciones; en el build **debug 61 ms por subida** (1 animación → UI a
   20 fps) y 255 ms por frame con 4 animaciones (**3,5 fps**, 100 % de un núcleo).
3. **Repintado a la frecuencia del monitor.** `request_repaint_after(16 ms)` menos el `dt`
   previsto de egui (1/60 s) = repintar ya: 144 frames/s en el monitor de 144 Hz aunque todo
   esté quieto (22 % de CPU con 4 páginas estáticas).
4. **Mutex del espacio:** no hay contención. `on_paint` corre dentro de `do_message_loop_work`
   en el mismo hilo que la UI (bombeo externo), así que hipótesis 3 del encargo no aplica.
5. **CEF y `on_schedule_message_pump_work`:** CEF 154 solo pide trabajo inmediato (`0 ms`,
   ~1 por frame de página, ~55/s con 4 animaciones); nunca un retardo. Sus temporizadores (el
   de 15 fps de OSR, timers JS) solo avanzan si se bombea a menudo.

## Resultados (release, lo que instala el `.deb`)

Monitor de 144 Hz. `int` = intervalo entre frames (ms), `subida` = tiempo de texturas por
frame (ms), CPU nav. = proceso navegador (hilo de UI + Chromium browser), CPU árbol = todos
los procesos. RTT de `space.list` en ms.

### 4 espacios animados (2 CSS + 2 canvas rAF, 60 frames OSR/s en total)

| Corrida | Fase | fps UI | int p95 / máx | subida p95 | CPU nav. / árbol | RTT p95 / máx |
|---|---|---|---|---|---|---|
| base r1 | idle | 144 | 14 / 23 | 8,2 | 40 / 61 % | 17 / 22 |
| base r1 | **resize** | 27 | **2075 / 2288** | 11,2 | 35 / 34 % | **2217 / 2292** |
| base r2 | idle | 144 | 10 / 15 | 3,6 | 39 / 62 % | 19 / 21 |
| base r2 | **resize** | 28 | **2109 / 2109** | 11,9 | 36 / 35 % | **2055 / 2105** |
| nuevo r1 | idle | 65 | 26 / 29 | 1,8 | 31 / 70 % | 19 / 24 |
| nuevo r1 | **resize** | 150 | **16 / 27** | 1,1 | 49 / 70 % | 17 / 28 |
| nuevo r2 | idle | 63 | 27 / 31 | 2,4 | 30 / 67 % | 19 / 20 |
| nuevo r2 | **resize** | 146 | **17 / 31** | 1,2 | 50 / 73 % | 17 / 25 |
| nuevo, `WGPU_POWER_PREF=high` | resize | 31 | 143 / **2212** | 1,6 | 30 / 30 % | 2162 / 2680 |
| nuevo, `NAUTAZ_TEXTURE_UPLOAD=cpu` | idle | 68 | 26 / 30 | 6,0 | 41 / 72 % | 16 / 19 |
| nuevo, `NAUTAZ_TEXTURE_UPLOAD=cpu` | resize | 141 | 18 / 23 | 3,1 | 53 / 73 % | 20 / 24 |

En el monitor DP-1 (60 Hz): base `resize` intervalo máx. **4177 ms** (y después un bucle de
3800 «frames»/s al 86 % de CPU sin presentar); nuevo `resize` máx. 42 ms, idle 60 fps.

### 1 animado + 3 estáticos y 4 estáticos

| Corrida | Fase | fps UI | int p95 / máx | CPU nav. / árbol | RTT máx |
|---|---|---|---|---|---|
| base, 1 animado | idle | 144 | 10 / 14 | 28 / 35 % | 20 |
| base, 1 animado | resize | 36 | 2099 / 2099 | 30 / 21 % | 2227 |
| nuevo, 1 animado | idle | 64 | 23 / 26 | **18 / 27 %** | 16 |
| nuevo, 1 animado | resize | 144 | 17 / 27 | 47 / 52 % | 21 |
| base, estáticos | idle | 144 | 10 / 37 | 22 / 22 % | 20 |
| base, estáticos | resize | 57 | 2081 / 2099 | 24 / 17 % | 2084 |
| nuevo, estáticos | idle | 63 | 22 / 30 | **14 / 14 %** | 16 |
| nuevo, estáticos | resize | 148 | 19 / 35 | 43 / 43 % | 24 |

### Build debug (`target/debug`, el de los E2E)

| Corrida | Fase | fps UI | int p95 / máx | subida p95 | CPU nav. |
|---|---|---|---|---|---|
| base, 1 animado | idle | 20 | 79 / 79 | 74 | 100 % |
| base, 4 animados | idle | **3,6** | 296 / 296 | 277 | 102 % |
| nuevo, 1 animado | idle | 57 | 26 / 30 | 0,9 | 36 % |
| nuevo, 1 animado | resize | 136 | 17 / 34 | 0,6 | 65 % |
| nuevo, 4 animados | idle | 64 | 25 / 30 | 1,9 | 45 % |
| nuevo, 4 animados | resize | 129 | 16 / 33 | 1,1 | 69 % |

(Las fases `resize` base del build debug se midieron antes de corregir el script y no
redimensionaron; no se publican.)

### Lectura

- **Congelación al redimensionar:** de 2,1–4,2 s a ≤ 35 ms (release) al dibujar en la Intel.
  Durante el redimensionado la UI va a 130–150 fps (cada ConfigureNotify repinta) y el socket
  sigue respondiendo (RTT máx. 28 ms frente a 2,2 s).
- **Subida de frames:** p95 por frame de 3,6–12 ms a 1–2,4 ms (release) y de 277 ms a 1,9 ms
  (debug). El fallback CPU de una pasada queda en 3–6 ms.
- **Reposo:** la UI pasa de 144 a ~64 frames/s: −8 a −10 puntos de CPU del navegador con
  estáticos o 1 animación. Con 4 animaciones el CPU del navegador baja ~9 puntos; el del árbol
  no baja (60–73 % en ambos, con mucho ruido entre corridas: dos corridas idénticas dieron 62 y
  85 %). Lo domina Chromium (renderers + GPU + lectura de OSR), no la ventana.
- **Bombeo CEF:** hueco máximo entre bombeos ≈ 25–35 ms en reposo (base 15–20 ms a 144 Hz);
  frames de página a tiempo (subidas/s = 60 con 4 animaciones en todas las corridas).

## Decisiones medidas

- **Respaldo de bombeo de 1/60 s.** Con 33 ms (como el bombeo externo de cefclient) los
  intervalos salían bimodales (17 ms o 35–45 ms, p95 hasta 45 ms): como CEF nunca pide trabajo
  diferido, sus temporizadores dependen de ese respaldo.
- **Tope de 60 frames/s para las peticiones de CEF.** Atenderlas al instante daba 110–140
  frames/s y +6–9 puntos de CPU para los mismos 60 frames de página.
- `request_repaint_after` compensa el `dt` previsto que egui resta (si no, 16 ms = ya).

## Pintado acelerado OSR (dmabuf): veredicto

**No se implementa en esta spec.** Es técnicamente posible en esta máquina, pero el riesgo y
el alcance no compensan lo que queda por ganar.

Evidencia (sonda temporal con `shared_texture_enabled=1` y un `on_accelerated_paint` que solo
registraba, retirada después):

- CEF 154 entrega `on_accelerated_paint` en Linux/X11 con 1 plano dmabuf, `modifier=0x0`
  (`DRM_FORMAT_MOD_LINEAR`), `format=1` (`CEF_COLOR_TYPE_BGRA_8888`), `stride=5120`,
  `size=4096000` para 1280×800; `/proc/self/fd/N` → `/dmabuf:`. Lineal, así que no hace falta
  `VK_EXT_image_drm_format_modifier`.
- Con la textura compartida **`on_paint` deja de llamarse**: `status.frameGeneration` se queda
  en 0 y `screenshot` responde `NO_FRAME`. Se rompen capturas, `min_generation`/`STALE_FRAME`,
  grabación F31, frames de evidencia F38 y el layout `fitViewport` tal como están.
- Chromium compone en la Intel (proceso GPU con `/dev/dri/card1` + `iris_dri.so`); con la
  ventana en la Intel la importación sería en el mismo dispositivo. Con la NVIDIA sería entre
  GPUs.
- wgpu-hal 27 activa `VK_KHR_external_memory_fd` y `VK_EXT_external_memory_dma_buf` si existen
  y expone `Device::as_hal`, `texture_from_raw`/`create_texture_from_hal` y
  `open_with_callback`.
- Techo de ganancia medido (4 animados): CPU del árbol 64 % con la sonda (sin lectura OSR, sin
  subir nada, pantalla vacía) frente a 85 % en la corrida normal pegada a ella: ~0,2 núcleos.
  La fluidez ya no depende de esto (`update` 0,2–2,5 ms, subida ≤ 2,4 ms p95).

Qué haría falta (spec propia):

1. Importar el dmabuf por frame (dup del fd, `VkBuffer` o `VkImage` lineal con memoria
   externa, `as_hal` de wgpu, código Vulkan `unsafe` y dependencia directa de `ash`), copiar a
   la textura del espacio y **esperar a la GPU dentro del callback**: CEF reutiliza el buffer al
   volver y en Linux no entrega fence (sincronización implícita).
2. Rediseñar las capturas: lectura GPU→CPU bajo demanda para `screenshot`/evidencia y por frame
   mientras haya grabación, manteniendo el contrato `frameGeneration`/`STALE_FRAME`.
3. Solo en escritorio (en `serve`/headless no hay wgpu) y por espacio al crearlo (no se puede
   cambiar en caliente), con fallback a `on_paint` si la importación falla, y solo con la misma
   GPU que Chromium.

**Flags de Chromium:** sin cambios. En modo display no se añade ningún switch; Chromium ya usa
composición GPU en la Intel y su política de rasterización GPU por defecto. Sandbox intacto.

## Límites

- Redimensionado programático (ConfigureWindow), no arrastre de mutter con el ratón.
- Mutter puede repintar distinto con el arrastre interactivo; no se probó para no mover el
  puntero del usuario.
- El CPU del árbol tiene mucho ruido entre corridas en esta máquina; las métricas del hilo de
  UI (intervalos, `update`, subida, RTT) son estables.
- En portátiles donde la pantalla la escanea la GPU discreta, `LowPower` dibujaría en la
  integrada y copiaría; `WGPU_POWER_PREF=high` lo revierte.


## Spec 016: órdenes sin bloquear la ventana

Evidencia de la [spec 016](../specs/done/016-comandos-sin-bloquear-la-ventana.md). Mismo
entorno que arriba (i7-12700H, Intel Alder Lake-P, X11/GNOME), 2026-11-15. «Antes» = paquete
0.1.4 instalado (`/opt/nautaz/lib/nautaz/nautaz`, el binario del vídeo del paseo); «después» =
`cargo build --release --locked --features desktop,recording` de este cambio.

### Cómo reproducir

```bash
export DISPLAY=${DISPLAY:-:0}
python3 bench/desktop_commands.py target/release/nautaz --rounds 3 --json /tmp/after.json --video /tmp/after.mp4
python3 bench/desktop_commands.py /opt/nautaz/lib/nautaz/nautaz --rounds 3 --label 0.1.4   # antes
python3 bench/desktop_render.py target/release/nautaz --animated 4 --idle 10 --resize 0.5 --after 0.5 --env NAUTAZ_WINDOW_FPS=30
```

`bench/desktop_commands.py`: ventana real con 4 espacios (página animada CSS + canvas,
landing con botones, documento largo, rejilla), la mezcla de órdenes del paseo por el socket
(deslizamientos del cursor, `snapshot`, `hover`/`click`/`act` por ref, Canopy find/inspect/
measure/color/font/xray/highlight/draw/laser, capturas viewport/`hideOverlays`/`fullPage`,
`metrics`, `text`, `wait`, `scrollBy`, `pdf`) y un segundo cliente moviendo el cursor del espacio
animado en paralelo. Graba la ventana por su id (`x11grab -window_id`, 30 fps; su propio
contenido aunque otra ventana la tape) y pasa `freezedetect` (n=0,001, d=0,1 s): con un espacio
animado siempre visible, una congelación de la ventana entera es un bloqueo de la UI.

### Mezcla del paseo (3 rondas)

| Métrica | 0.1.4 (2 corridas) | 016 un carril (2 corridas) | 016 dos carriles |
| --- | --- | --- | --- |
| Hueco máx. entre frames (`intervalMs` máx.) | 3380 / 3371 ms | 35,5 / 32,1 ms | 29,2 ms |
| `update` máx. | 3376 / 3368 ms | 18,4 / 11,1 ms | 15,8 ms |
| Racha más larga de una orden en el hilo de UI (`commandBlockMs`) | (= `update`) | 6,6 / 7,2 ms | 7,6 ms |
| Frames > 50 ms | — | 0 / 0 | 0 |
| Congelaciones del vídeo ≥ 100 ms | 57 / 58 (máx. 3,40 / 2,43 s; 23,6 / 22,1 s en total) | 0 / 0 | 0 |
| `screenshot hideOverlays` | `CAPTURE_TIMEOUT` 3/3 y 2/3 | 0 fallos | 0 fallos |
| RTT `mouseMove` del cursor paralelo p50 / máx. | 19 / 3375 ms | 20 / 749–820 ms | 19 / 321 ms (p95 27) |
| RTT `space.list` p50 / máx. | 13–14 / 18–22 ms | 10–16 / 20–35 ms | 13 / 26 ms |
| CPU proceso navegador / árbol | 11 % / 22–25 % | 21 % / 40 % | 22 % / 39 % |

- Antes, `screenshot` (codificar PNG) y las esperas de Canopy/métricas/capturas congelaban la
  ventana entera hasta 3,4 s. Después ninguna orden ocupa el hilo de UI más de ~8 ms seguidos en
  release; la peor es `screenshot` (copia del frame) y la codificación PNG va en un hilo aparte.
- «Un carril» = primera versión (todas las órdenes de una en una). «Dos carriles» = versión
  final: la entrada local a la página de otro espacio no espera a la orden que ocupa el motor.
- `hideOverlays` fallaba por un error de la spec 015 (esperaba dos pinturas nuevas; una página
  estática solo repinta una vez): corregido aquí.
- El CPU sube porque la ventana sigue pintando a 60 Hz mientras las órdenes esperan (antes
  estaba parada) y porque los espacios visibles pintan a 30 fps en vez de 15 (abajo).
- El tiempo de respuesta de Canopy (≈0,3 s draw, ≈0,6 s color) es la espera del frame con el
  overlay (`FrameSettle`: 200 ms estable); ya no bloquea la UI.

### Tasa OSR de los espacios visibles (`NAUTAZ_WINDOW_FPS`)

`bench/desktop_render.py`, fase `idle` de 10 s, dos corridas intercaladas (CPU sobre un núcleo):

| fps | 1 animado: árbol / navegador | subidas/s, MB/s | 4 animados: árbol / navegador | subidas/s, MB/s |
| --- | --- | --- | --- | --- |
| 15 | 27 – 31 % / 20 – 24 % | 15, 61 | 51 – 60 % / 27 – 31 % | 60, 246 |
| 30 | 42 % / 28 – 29 % | 30, 123 | 84 – 90 % / 39 – 41 % | 120, 492 |
| 60 | 59 – 62 % / 33 – 35 % | 54, 221 | 121 – 128 % / 49 – 50 % | 191 – 211, 783 – 863 |

Cada espacio animado visible cuesta ≈ +15 puntos de un núcleo a 30 fps y ≈ +30 a 60 fps (las
páginas estáticas no repintan y no cuestan nada). A 60 fps un espacio solo llega a ~54 fps. Por
defecto **30**: dobla la fluidez de las animaciones con un coste moderado; 60 sigue disponible
con `NAUTAZ_WINDOW_FPS=60`. Los espacios no dibujados y `serve`/headless siguen a 15. Con 15,
la ventana sigue sin congelarse, pero `freezedetect` (d=0,1 s) ve 40 «congelaciones» de 0,1 s
justas: es la propia cadencia de 15 fps (66 ms) sobre un vídeo a 30 fps.

### Paseo real (`docs/demos/demo_paseo_nautaz.py`, ritmo normal, 5 espacios, sitios reales)

Antes = el vídeo del usuario con el 0.1.4 (x11grab de la región de la ventana, 142,6 s, sin
cursores concurrentes). Después = release de este cambio con los **tres cursores
concurrentes** del paseo (Lab animado, Lab errores, Alisio 390×844, ~25 movimientos/s cada uno,
5 400 órdenes de cursor + la secuencia narrada), grabado por id de ventana (130,5 s). Dos
medidas del vídeo: `freezedetect` (n=0,001, d=0,1 s; promedia la diferencia sobre todo el
frame, así que un cursor pequeño moviéndose sobre fondo quieto cuenta como «congelado») y
**quietud exacta** (ningún píxel cambia más de 24 niveles entre frames, escala de grises a media
resolución; absorbe el ruido de x264).

| Métrica | Antes (0.1.4) | Después (016) |
| --- | --- | --- |
| Hueco máx. entre frames de la UI (`NAUTAZ_PERF`) | — (bloqueos de hasta ~3,4 s medidos en el bench) | 41 ms (0 frames > 50 ms en 132 ventanas de 1 s) |
| Racha máx. de una orden en el hilo de UI | — | 11,3 ms (`record`; `screenshot` 10,6) |
| Quietud exacta ≥ 100 ms: número / total / máx. | 200 / 91,7 s / 2,73 s (28 > 1 s) | 47 / 12,2 s / 1,0 s (0 > 1 s) |
| `freezedetect` ≥ 100 ms: número / total / máx. | 239 / 105,4 s / 3,33 s (35 > 1 s) | 130 / 42,7 s / 1,57 s (7 > 1 s) |
| RTT `mouseMove` de los cursores concurrentes p50 / p95 / máx. | — | 11 / 27 / 412 ms |
| Órdenes atendidas | ~830 | 5 827 |

- Toda la quietud exacta que queda está en la escena 5 (44–60 s): Alisio maximizado, página
  estática y pausas deliberadas de 1,2 s entre los pasos numerados; con el mosaico a la vista no
  hay ninguna quietud ≥ 0,4 s.
- Tres hallazgos de esta medición, corregidos aquí: (1) el cursor de agente dibujado solo se
  movía con `click`: `mouseMove`/`hover`/`wheel`/`drag` no lo actualizaban (ahora la ventana
  dibuja el último punto de cualquier entrada; `status.cursor` sigue siendo el último clic);
  (2) con un solo carril los cursores esperaban a cualquier orden que ocupara el motor
  (≈0,7 s por movimiento del espacio con evidencia, 450 ms por swipe): carril lateral D1b;
  (3) guardar las preferencias (`desktop.json`, `sync_all`) paraba la UI hasta ~0,4 s al cambiar
  de pestaña del inspector: ahora lo hace un hilo escritor.
- Las grabaciones por región de pantalla capturan lo que tape la ventana; el bench, el paseo y
  `--screen-record` graban ahora por id de ventana (`x11grab -window_id -draw_mouse 0`).
