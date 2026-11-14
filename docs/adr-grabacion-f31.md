# ADR · Backend de grabación WebM para F31

> **Estado: aceptada** el 2026-11-14 (opción A; VP8 por defecto y VP9 opcional). Implementada en el Slice W de la spec 003.
> Alcance: F31 (grabación bajo demanda) y UC10 de `specs/done/003-control-e2e-observabilidad.md`. Audio fuera de alcance.
> Evidencia: PoC autónoma fuera del repo (sin tocar `Cargo.toml`/`Cargo.lock` ni `target/` del workspace). Ver «Números y comandos».

## Contexto

CEF 154.5.0 en modo off-screen entrega frames BGRA en `RenderHandler::on_paint` (hilo UI de CEF; hoy se copian a `frame.replace` en `crates/nautaz-cef/src/engine.rs`). F31 pide grabar solo cuando se solicite, con timestamps, cola bounded, drops contabilizados, fps/resolución configurables, duración y cuota de disco, cursor opcional y un fichero reproducible. La spec fija WebM VP8/VP9 como primera opción, con backend de licencia auditada, sin codec propio y sin confundir una secuencia PNG con vídeo. La selección final exige una PoC de latencia y una revisión de distribución.

Libchromium ya incluye libvpx, pero `libcef.so` no exporta símbolos `vpx_codec*`: `nm -D --defined-only` da 0. No se puede reutilizar.

## Opciones

| Opción | Licencia | Distribución | Deps de build/runtime | Mantenimiento (verificado 2026-11-14) | Latencia medida (1280x800, 30 fps) |
|---|---|---|---|---|---|
| **A. `shiguredo_libvpx` 2026.1.0 (libvpx v1.16.0, estático) + `webm` 2.2.1 (libwebm) + `yuv` 0.8.20** | Crate Apache-2.0; libvpx BSD-3 + PATENTS de Google; libwebm BSD-3; wrapper `webm`/`webm-sys` MPL-2.0 (copyleft por fichero, sin modificar); `yuv` BSD-3/Apache-2.0 | Estático dentro del binario: sin dependencia de sistema. Símbolos renombrados a `shiguredo_vpx_*`, así que no colisiona con otra libvpx. Prebuilt para Ubuntu 22.04/24.04 x86_64/arm64, macOS arm64 y Windows x86_64 (solo MSVC). macOS x86_64 no tiene prebuilt | Por defecto descarga el prebuilt de GitHub en `build.rs` (red durante el build). Con `source-build` necesita git, nasm/yasm y libclang. `webm-sys` compila C++ con `cc` | Activo: 16 versiones, última canary 2026-10-14. MSRV 1.88, pero la build-dep `shiguredo_toml` 2026.3.0 exige rustc 1.95 y hay que fijar 2026.2.0. Gobernanza: PR/issues solo vía Discord en japonés | VP8: p50 10.1 ms, p95 15.5 ms. VP9: p50 9.2 ms, p95 14.6 ms. 0 drops |
| B. `vpx-encode` 0.6.2 / `env-libvpx-sys` 5.1.3 (libvpx de sistema, dinámico) | MIT / MPL-2.0; libvpx BSD-3 | Exige `libvpx.so` en cada máquina (Ubuntu 22.04: libvpx7 1.11.0). En Windows/macOS habría que empaquetar la DLL/dylib | `libvpx-dev` + pkg-config o bindgen. Aquí solo existe el runtime (`pkg-config vpx`: no encontrado, sin sudo) | Estancado: últimas versiones 2022-08 y 2023-09; bindings atados a versiones concretas de libvpx | No medida: no hay cabeceras en esta máquina |
| C. FFmpeg como subproceso (`ffmpeg -f rawvideo -pix_fmt bgra -i - -c:v libvpx…`) | FFmpeg LGPL-2.1+, o GPL si la build usa `--enable-gpl` (la de esta máquina es 4.4.2 con `--enable-gpl --enable-libx264`) | Hay que empaquetar `ffmpeg` (obligaciones de fuente/oferta LGPL/GPL) o exigirlo en el sistema. En Windows/macOS no viene de serie | Binario externo, unos 70 MB típicos si se empaqueta | FFmpeg muy activo; la integración es nuestra | Escribir en la pipe tarda p50 3.1 ms y p95 4.6 ms, pero hubo picos de 71–102 ms por backpressure. La CPU total es igual o mayor que en A |
| D. FFmpeg como librería (`ffmpeg-next` 9.1.0, WTFPL) | Los mismos riesgos LGPL/GPL según cómo se compile libav* | Enlace dinámico obligatorio para LGPL o una build propia auditada | libav*-dev (no instaladas), bindgen | Activo (2026-11-11) | No medida: el riesgo de licencia y el peso no compensan frente a A |
| E. `rav1e` 0.8.1 (AV1 en WebM, Rust puro) | BSD-2 + licencia de patentes AOM | Puro Rust; sin nasm, sin asm (lento) | nasm para rendimiento | Activo y maduro | No medida: AV1 no es VP8/VP9 (la spec pide VP8/VP9 primero) y es más caro en CPU |
| F. `vp8-encoder` 0.1.1 (VP8 Rust puro) | (MIT OR Apache-2.0) AND BSD-3 | Puro Rust | — | Publicado el 2026-11-06, 154 descargas: inmaduro, sin auditar | No medida |
| Muxer alternativo: `webm-iterable` 0.7.1 (Rust puro, MIT) | MIT | Puro Rust | — | Activo (2026-08) | No probado. Es el plan B si se quiere eliminar el C++ de libwebm |

## Decisión (propuesta)

**Opción A**: libvpx enlazado estáticamente vía `shiguredo_libvpx`, muxing con `webm` (libwebm, el muxer de referencia de WebM) y conversión BGRA→I420 con `yuv`.

- **VP8 por defecto** (`deadline=realtime`, `cpu-used=10`). Con latencia similar, usa unos 0.56 núcleos frente a 0.92 de VP9 a 30 fps, y lo reproducen todos los navegadores y reproductores. **VP9 opcional** (`codec:"vp9"`, `tune-content=screen`, `row-mt`, `cpu-used=8`): ficheros entre un 10 y un 20 % más pequeños, a cambio de más CPU.
- Se descarta FFmpeg por subproceso: el stdin rawvideo no lleva timestamps. Los drops desplazarían la timeline salvo que se dupliquen frames. Además añade una dependencia externa con el riesgo GPL de la build. Queda solo como herramienta de verificación (`ffprobe`) en E2E/dev.
- Se descarta la opción B por estancamiento y por la dependencia de sistema.

Decisiones que tiene que tomar el usuario antes de aceptar:
1. **Aceptar una dependencia nativa C/C++** (libvpx + libwebm, enlazadas estáticamente) en la feature de grabación.
2. **Origen de libvpx en release**: el prebuilt descargado en el build trae un SHA256 publicado en el mismo release (no está fijado por nosotros) y requiere red. La recomendación es `source-build` en CI/release, con nasm y libclang, o vendorizar el `.a` con su hash fijado en el repo.
3. **Riesgo de gobernanza del crate** (canaries frecuentes, soporte en japonés, MSRV que se mueve). La alternativa es un FFI propio mínimo sobre libvpx compilado con `cc`/cmake: más trabajo, pero control total.
4. Que VP8 sea el codec por defecto.

## Decisión del usuario (2026-11-14)

Se acepta la opción A: `shiguredo_libvpx` enlazado estático detrás de la feature nueva `recording` (implica `cef-engine`), muxer `webm` (libwebm) y `yuv` para BGRA→I420. VP8 es el codec por defecto y VP9 se activa con `codec:"vp9"`. Notas aplicadas:

- `shiguredo_toml` queda fijado a 2026.2.0 en `Cargo.lock` (2026.3.0 exige rustc 1.95). `--locked` sigue funcionando.
- El modo de prebuilt descargado se acepta para desarrollo local.
- Queda como seguimiento compilar libvpx desde fuente en CI/release (`source-build`, con nasm y libclang) o vendorizar el `.a` con hash fijado.
- Los avisos de libvpx (LICENSE y PATENTS) y de libwebm están en `THIRD_PARTY_NOTICES.md`, junto con la nota MPL-2.0 de `webm`/`webm-sys`.

## Diseño de integración

```
on_paint (hilo UI CEF)                        worker por grabación (std::thread)
 ├─ ¿grabando este espacio? ¿pasó 1/fps?        ├─ recv frame
 ├─ copia BGRA a buffer del pool                ├─ BGRA→I420 (yuv)  [+ overlay cursor]
 ├─ ts = Instant::now() - start (monotónico)     ├─ libvpx encode → paquetes
 └─ try_send(SyncSender, cap 4)                 ├─ libwebm add_frame(ts_ns)
      └─ Full ⇒ dropped += 1 (nunca bloquea)     └─ cuenta bytes ⇒ corta por cuota/duración
```

- **Hilo UI**: solo el filtro de fps, la copia y `try_send`. Encoder y muxer viven en un worker por grabación; nunca en el hilo UI de CEF ni en el listener del socket. Cola de 4 frames, unos 16 MB a 1280x800; buffers reutilizados por pool.
- **Timestamps**: reloj monotónico tomado en `on_paint`, relativo al `start`. `on_paint` solo llega cuando hay daño, así que el WebM sale **VFR**: los timestamps del muxer son la verdad y una página estática no genera frames. Al parar se escribe `Duration` con el último ts más un periodo. Limitación: el encoder del crate usa un contador de frames como pts, así que el control de tasa supone CFR (aceptable; se puede subir a upstream).
- **Contadores**: `captured`, `skippedByFps`, `droppedQueue`, `encoded`, `bytes`, `durationMs`. El sidecar `<id>.json` guarda la configuración, `startedAt` (wall clock), los contadores, `stopReason` y los eventos de resize.
- **Protocolo**: un comando `record`, con `action` igual a `start`, `stop` o `status`, por espacio y sujeto a lease, al estilo de `consent`/`dialog`. Parámetros: `fps` 1–30 (10 por defecto), `codec` `vp8`|`vp9`, `maxDurationMs` (60 000 por defecto, tope 600 000), `maxBytes` (200 MB por defecto), `cursor` (false por defecto, coherente con `screenshot`). `status.recording` va en `StatusView`. Errores: `RECORDING_ACTIVE`, `NO_RECORDING`, `RECORDING_UNAVAILABLE` (feature desactivada), `RECORDING_LIMIT` (máximo 2 grabaciones simultáneas).
- **Resolución**: fija al viewport en el `start` (tope 1920x1080, dimensiones pares). Si cambia el viewport, v1 hace pad/crop y registra un evento `resize`. El escalado (`maxWidth`) queda como gap.
- **Stop y autostop**: el stop vacía la cola, llama a `finish()` y a `finalize`, y escribe `.webm.part` antes de renombrarlo a `.webm`. El stop responde con ruta, duración, contadores y bytes, con un timeout de 2 s. Hay autostop con `stopReason` por duración, cuota, cierre del espacio, shutdown y crash del renderer (`rendererCrashed`, detectado en `tick`): siempre se finaliza. `record start` con el renderer muerto responde `RENDERER_CRASHED`.
- **Salida**: `artifacts/recordings/` (o `NAUTAZ_ARTIFACTS`), con permisos 0600. Contenido sensible igual que los PNG.
- **Cursor**: el overlay se compone en el worker sobre la copia BGRA, con la posición del cursor propio por espacio. Nunca se dibuja en `on_paint`.
- **Encaje en el workspace**: la lógica pura (validación, límites, máquina de estados, contabilidad de drops con reloj inyectable) va en `nautaz-protocol`/`nautaz-runtime` con TDD. El backend libvpx/libwebm, en `nautaz-cef` detrás de la feature `recording`. E2E nuevo `examples/e2e_s2_recording.py` (UC10): start, plan, stop, `ffprobe` (frames, duración, decodificación sin errores), drops coherentes y latencia de `status` durante la grabación.

## Riesgos y gaps

- La PoC usa contenido sintético de alta entropía (todo se mueve). Es el peor caso: las páginas reales son mayormente estáticas. **No hay medición con CEF real** y hay que repetirla en UC10.
- No se probó: Windows/macOS, `source-build` (falta nasm aquí), 1920x1080, la opción B con libvpx de sistema, AV1/rav1e ni `webm-iterable`.
- El prebuilt de `shiguredo_libvpx` 2026.1.0 no incluye `LICENSE`/`PATENTS` de libvpx. Hay que añadirlos a los avisos de terceros de la distribución, junto con los de libwebm y la nota MPL de `webm`.
- Con MSRV `rust-version` 1.88, la resolución por defecto arrastra `shiguredo_toml` 2026.3.0 (rustc 1.95). Hay que fijarlo en `Cargo.lock` (el proyecto ya usa `--locked`).
- Bajo carga extrema el sistema degrada como se diseñó: VP9 con `cpu-used=2` y 1 hilo dio 190 de 300 frames descartados y contados, y un fichero válido de 110 frames con timeline de 9.965 s.
- La integración toca `Cargo.toml`/`Cargo.lock`, que ahora mismo edita F35. Hay que secuenciarla después.

## Números y comandos de la PoC

Máquina: i7-12700H (20 hilos), Ubuntu 22.04.5, rustc 1.93.1, perfil release. 1280x800 BGRA sintético (gradiente móvil, franjas y caja), 10 s, productor a ritmo real y cola de 4. Latencia = BGRA→I420 + encode + mux por frame. CPU = (user+sys)/wall del proceso. La línea base del generador sintético es de 0.08 núcleos y está incluida en las cifras.

| Backend | Codec | fps | Hilos | Conv p50/p95 (ms) | Encode p50/p95 (ms) | Total p50/p95/máx (ms) | CPU (núcleos) | Tamaño | Drops |
|---|---|---|---|---|---|---|---|---|---|
| libvpx (A) | VP8 cpu10 | 30 | 4 | 0.53/0.93 | 9.5/14.4 | 10.1/15.2/20.9 | 0.56 | 2 524 645 B (2.0 Mb/s) | 0/300 |
| libvpx (A) | VP9 cpu8 screen | 30 | 4 | 0.71/1.09 | 8.4/14.0 | 9.2/14.6/26.1 | 0.92 | 2 287 180 B (1.8 Mb/s) | 0/300 |
| libvpx (A) | VP8 | 10 | 4 | 0.85/1.21 | 13.8/18.8 | 14.7/19.6/21.3 | 0.30 | 2 516 860 B | 0/100 |
| libvpx (A) | VP9 | 10 | 4 | 0.82/1.63 | 10.7/17.5 | 12.0/18.4/25.8 | 0.39 | 1 999 115 B | 0/100 |
| libvpx (A) | VP8 | 30 | 1 | 0.50/0.73 | 10.9/14.7 | 11.4/15.2/17.1 | 0.38 | 2 516 217 B | 0/300 |
| libvpx (A) | VP9 | 30 | 1 | 0.44/0.87 | 14.8/32.4 | 15.3/32.8/53.3 | 0.55 | 2 282 783 B | 0/300 |
| ffmpeg (C) | VP8 | 30 | 4 | — | — | escritura en pipe 3.1/4.6/70.8 | 0.85 | 2 524 023 B | 0/300 |
| ffmpeg (C) | VP9 | 30 | 4 | — | — | escritura en pipe 3.0/4.6/101.7 | 0.96 | 2 231 797 B | 0/300 |
| libvpx (A) estrés | VP9 cpu2 | 30 | 1 | 0.30/0.90 | 106.5/171.8 | 106.8/172.1/251.5 | 0.97 | 816 324 B | 190/300 |

Las tres repeticiones de A a 30 fps dieron un p50 total de 10.0–10.2 ms (VP8) y 8.8–9.7 ms (VP9). Los 30 fps (presupuesto de 33 ms) caben con margen en un hilo de worker.

Validación: todos los `.webm` son `format_name=matroska,webm`, 1280x800 yuv420p, con `nb_read_frames` igual a los frames codificados, `Duration` ≈ 10.0 s, la decodificación completa (`ffmpeg -v error -i f -f null -`) sin errores, Cues presentes y seek a 5 s correcto. El hueco máximo entre pts es de 0.036 s a 30 fps y de 0.103 s a 10 fps.

Comandos (la PoC vive fuera del repo, en el scratchpad de la sesión: `…/scratchpad/f31-poc/`, `Cargo.toml` con `[workspace]` propio):

```bash
# entorno
pkg-config --modversion vpx libavcodec        # ambos: no encontrado (sin -dev)
dpkg -l | grep -iE "vpx|libav|ffmpeg"          # libvpx7 1.11.0, ffmpeg 4.4.2 (--enable-gpl)
ffmpeg -hide_banner -encoders | grep -i vp     # libvpx, libvpx-vp9
nm -D --defined-only target/debug/libcef.so | grep -c vpx_codec   # 0 (solo lectura)
# PoC: deps shiguredo_libvpx =2026.1.0, webm =2.2.1, yuv =0.8.20, libc
export CARGO_TARGET_DIR=$PWD/target
cargo update shiguredo_toml --precise 2026.2.0   # 2026.3.0 exige rustc 1.95
cargo build --release
B=target/release/f31-poc   # args: <libvpx|ffmpeg|null> <vp8|vp9> <fps> <secs> <out> [threads] [cpu_used]
$B null x 30 10 out/null.bin
$B libvpx vp8 30 10 out/vp8_30.webm ; $B libvpx vp9 30 10 out/vp9_30.webm
$B libvpx vp8 10 10 out/vp8_10.webm ; $B libvpx vp9 10 10 out/vp9_10.webm
$B libvpx vp8 30 10 out/vp8_30_t1.webm 1 ; $B libvpx vp9 30 10 out/vp9_30_t1.webm 1
$B ffmpeg vp8 30 10 out/ff_vp8_30.webm ; $B ffmpeg vp9 30 10 out/ff_vp9_30.webm
$B libvpx vp9 30 10 out/stress.webm 1 2
# validación
ffprobe -v error -count_frames -show_entries format=format_name,duration:stream=codec_name,width,height,nb_read_frames f.webm
ffmpeg -v error -i f.webm -f null -            # 0 líneas de error
ffprobe -v error -select_streams v -show_entries packet=pts_time -of csv=p=0 f.webm
ffmpeg -v error -ss 5 -i vp9_30.webm -frames:v 1 -y at5s.png
```

Nota de la PoC: `Segment::finalize(Some(d))` de `webm` espera `d` en unidades de TimecodeScale (ms), no en ns. Con ns, la primera corrida declaró 9 998 426 s de duración, y se corrigió.

## Resultado de la implementación (CEF real, 2026-11-14)

Lo que cambió respecto al diseño:

- La lógica pura vive en `crates/nautaz-protocol/src/recording.rs`: validación, límites, pacer fps, cola con contadores, timeline del muxer y cuota. El worker vive en `crates/nautaz-cef/src/recording.rs`.
- El frame 0 es el último frame pintado en el `start`, así que una página estática también produce un vídeo reproducible.
- Los dev builds compilan `yuv` y `webm-sys` con `opt-level=3` (`[profile.dev.package]`). Sin eso, la conversión sin optimizar llevaba el encode medio a 37.5 ms por frame.

Medición con `examples/e2e_s2_recording.py` en `target/debug`, 1280x800, VP8 a 30 fps sobre un fixture animado con acciones durante ~4 s:

| Métrica | Valor |
|---|---|
| Paints de CEF | 15 por segundo, que es el `windowless_frame_rate` del motor |
| Frames codificados | 61, con 0 drops de cola |
| Encode por frame (BGRA→I420 + encode + mux) | medio 11.7 ms, máximo 20.5 ms |
| CPU del proceso principal | 0.42 núcleos grabando, 0.09 sin grabar |
| Latencia de `status` | p50 0.9 ms y máximo 2.9 ms grabando; p50 0.9 ms sin grabar |

Validación del fichero con `ffprobe`/`ffmpeg`: WebM VP8 con `nb_read_frames` = `encoded`, duración declarada igual a la timeline real, pts estrictamente crecientes y decodificación sin errores.

Sin medir:

- Windows/macOS.
- 1920x1080.
- `source-build`.

