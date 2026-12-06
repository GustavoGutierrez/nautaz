# 019 — Grabación con cursor y acciones, MP4 y carpetas configurables

> **Estado:** done — 2026-12-06 — revisión de los vídeos y de «Grabaciones y capturas» verificada manualmente por el usuario (2026-12-06); sesiones largas, recorte de pausas y cola (R18–R21) con evidencia E2E. Historial (2026-11-28): implementado en Linux: cursor y marcas de acciones en
> los vídeos (activados por defecto), MP4 VP9 nativo y H.264 con el `ffmpeg` del sistema,
> carpetas de capturas/grabaciones/PDF/evidencia configurables sin reiniciar (comando
> `artifacts`, preferencias de la ventana). Evidencia en «Evidencia». Falta la revisión manual
> de los vídeos y de la sección de preferencias con ratón y teclado reales. 2026-12-06:
> sesiones largas (30 min por defecto, hasta 2 h), pausas sin actividad recortadas y cola de
> 2 s tras `stop` («Sesiones largas y sin tiempos muertos»).

## Problema

1. Los vídeos de `record` no enseñan qué hizo el agente: el cursor estaba apagado por defecto,
   saltaba de un punto a otro y no había rastro de clics, arrastres, rueda ni teclado. Quien
   revisa una grabación tiene que adivinar dónde y qué se pulsó.
2. Solo había WebM. Muchas herramientas (editores, chats, móviles, presentaciones) esperan
   MP4.
3. Todo iba a una única carpeta de artefactos (`NAUTAZ_ARTIFACTS`), fijada al arrancar. El
   usuario quiere sus grabaciones y capturas en sus carpetas (por ejemplo `~/Vídeos/nautaz`) y
   poder cambiarlas sin reiniciar: la ventana guarda sesiones en memoria que se perderían.

## Alcance y no-objetivos

Alcance:

- **A. Cursor y acciones en el vídeo.** `record` dibuja el cursor del agente por defecto
  (`cursor:true`; `cursor:false` lo apaga) con un desplazamiento suavizado entre puntos y una
  capa de acciones (`actions:true` por defecto): onda de clic (doble y derecho distinguibles),
  trazo de arrastre, flecha de rueda/desplazamiento, marca táctil y rótulo de teclas/escritura.
  Solo en los fotogramas grabados.
- **B. MP4.** `format:"webm"|"mp4"` (por defecto `webm`, compatible). MP4 con VP9 (libvpx
  existente + muxer ISO-BMFF propio) y, opcionalmente, H.264 con el `ffmpeg` del sistema.
- **C. Carpetas.** Carpeta por tipo (capturas, grabaciones y, con el mismo mecanismo, PDF y
  evidencia) con precedencia flag > env > guardada > `NAUTAZ_ARTIFACTS` > por defecto; comando
  `artifacts` para leer/cambiar/restablecer en caliente y el formato por defecto de las
  grabaciones; sección «Grabaciones y capturas» en Preferencias.

No-objetivos:

- Audio, edición, recorte o transcodificación de vídeos ya grabados.
- Rutas de salida por comando: un agente solo escribe en las carpetas configuradas.
- Empaquetar `ffmpeg` o un codificador H.264 (licencias/patentes): se usa el del usuario si
  existe.
- Cambiar el cursor o el comportamiento de `screenshot` (su `cursor` sigue en `false`).
- MP4 con el índice al principio (*faststart*) para VP9: requiere reescribir el archivo (ver D4).
- Paridad Windows/macOS (carpetas del sistema, `xdg-open`): Linux primero, como el resto de S3.

## Diseño

| Capa | Dónde | Qué hace |
| --- | --- | --- |
| Modelo de grabación | `nautaz-protocol/src/recording.rs` (TDD) | `RecordFormat`, `RecordCodec::H264`, `RecordDefaults`, `resolve_record_output` (pares válidos y valores por defecto), `RecordParams`, `cursor`/`actions` por defecto `true`, contador `synthesized` |
| Capa de acciones | `nautaz-protocol/src/recording_overlay.rs` (TDD) | `InputMark` (move/click/drag/wheel/touch/caption), `OverlayTimeline` (marca → escena en el instante *t*: cursor con *ease-in-out* acotado 180–400 ms, ondas, trazos, flechas, rótulo), `typed_reveal`/`typing_caption`/`key_caption`, rasterizado antialias de formas con halo (`draw_overlay_shapes`), caja del rótulo |
| MP4 | `nautaz-protocol/src/mp4.rs` (TDD) | `Mp4Writer`: `ftyp`, `mdat` en streaming, `moov` al final; `vp09` + `vpcC`, `stts` VFR (escala 1000), `stss`, un *chunk*; nivel VP9 por tamaño y fps |
| Carpetas | `nautaz-runtime/src/artifact_dirs.rs` (TDD) | precedencia pura, `artifacts.json` (0600, escritura atómica), validación (`check_dir`), registro del proceso (`init`, `dir`, `layout`, `recording_defaults`, `execute`) |
| ffmpeg | `nautaz-runtime/src/ffmpeg.rs` (TDD) | búsqueda en `PATH`/`NAUTAZ_FFMPEG`, lista de codificadores, preferencia, argv |
| Retención | `nautaz-runtime/src/retention.rs` | `Layout` por categoría y `scan_layout`; en carpetas elegidas por el usuario solo cuentan nombres de Nautaz (`<uuid>.*`) |
| Host | `nautaz-runtime/src/host.rs` | `artifacts` se responde en el host; cuotas y `capabilities.artifacts.folders` sobre las carpetas efectivas (`with_live_dirs`) |
| Motor | `nautaz-cef/src/recording.rs`, `engine.rs`, `bootstrap.rs` | marcas desde cada `perform_*`, deslizamiento previo del cursor, trabajador con escena + fotogramas sintetizados, sumideros WebM/MP4/ffmpeg, rótulos con Manrope (`ab_glyph`); capturas/PDF/evidencia en sus carpetas; flags `--<tipo>-dir` |
| Interfaces | `nautaz-interfaces` | `serve --recordings-dir …`, MCP `inspect` `action:"artifacts"` (solo lectura), `nautaz artifacts prune` sobre las carpetas efectivas |
| Ventana | `nautaz-desktop` | sección «Grabaciones y capturas» de Preferencias (carpetas, «Abrir carpeta», «Restablecer», formato por defecto), modelo puro con TDD, hook `ui.artifacts` |
| Marca | `nautaz-theme` | `RECORDING_OVERLAY`: Canal (clic izquierdo, arrastre), Arena (clic derecho, táctil), Info (central, rueda), halo Sal, rótulo Tinta/Sal |

Flujo de una acción con grabación activa: `perform_click` resuelve el punto (*hit-test*) →
`glide_cursor` envía `Move{glide_ms}` al trabajador y espera ese tiempo bombeando CEF → envía
la entrada a la página → `Click` al trabajador. El trabajador guarda el último fotograma
limpio; para cada fotograma (pintado o sintetizado) copia el limpio, dibuja la escena del
instante y codifica. Mientras la escena se anima y la página no pinta, repite el último
fotograma a los fps pedidos.

## Decisiones

- **D1 — Deslizar antes de actuar.** El cursor se mueve hacia el objetivo *antes* de la
  entrada real (180–400 ms según la distancia) y la acción espera a que llegue. Alternativa
  descartada: retrasar la codificación con un búfer de anticipación (memoria: hasta ~100 MB a
  1080p/30 fps). Coste: latencia por acción de puntero solo mientras se graba con
  `cursor:true`; `cursor:false` la elimina. Entre el *hit-test* y el clic pasan esos ms.
- **D2 — Fotogramas sintetizados.** El OSR solo pinta cuando la página cambia; sin repetir el
  último fotograma un deslizamiento sobre una página quieta no se vería. Se cuentan en
  `synthesized`; `captured + synthesized = encoded + droppedQueue + droppedLimit`. Los pintados
  reales se codifican siempre, así que en el peor caso hay algo más de `fps` fotogramas por
  segundo.
- **D3 — `mp4`+`vp8` se rechaza** con `INVALID_ARGUMENT` (VP8 en MP4 no es un *mapping*
  estándar) en lugar de cambiar de códec en silencio; `format:"mp4"` sin códec usa VP9 y
  `codec:"h264"` sin formato usa MP4. `webm`+`h264` también se rechaza.
- **D4 — Muxer MP4 propio, `moov` al final.** Unos cientos de bytes de cajas, sin
  dependencias ni licencias nuevas y con pruebas que releen las cajas. Escribir `moov` delante
  obligaría a una segunda pasada por todo el archivo; Chromium y ffprobe leen el índice al
  final (archivo local o HTTP con rangos, verificado). La cuota reserva sitio para el índice
  (`mp4_index_estimate`).
- **D5 — H.264 en *streaming* a `ffmpeg`.** El trabajador escribe I420 crudo en la entrada
  estándar de `ffmpeg` (argv, nunca un *shell*), a tasa constante (repite el último fotograma
  en los huecos), con `-movflags +faststart` y `-fs` = `maxBytes` − reserva. Sin
  transcodificar al parar: no duplica el uso de disco. Codificadores por preferencia:
  `libopenh264`, `libx264`, `h264_nvenc`, `h264_qsv` (VAAPI/V4L2/OMX necesitan dispositivo y
  filtros: no se usan). Nautaz no incluye ni distribuye `ffmpeg`; la licencia es la del
  `ffmpeg` del usuario.
- **D6 — Texto escrito.** Campo sensible (`target.sensitive`) o texto con un secreto
  registrado (incluidas las variables de `plan` con nombre sensible, que se registran antes)
  → `Escribiendo •••`; sin campo conocido → solo el número de caracteres; si no, el texto
  (28 caracteres como mucho). El rótulo se decide en el motor; el trabajador solo recibe el
  texto ya redactado. El *sidecar* guarda los rótulos dibujados (`overlay.captions`) como
  prueba de la redacción.
- **D7 — Idioma de los rótulos** por `LC_ALL` > `LC_MESSAGES` > `LANG`: inglés si empieza por
  `en`, si no español (por defecto del proyecto). La ventana no lo cambia (el motor no conoce
  sus preferencias).
- **D8 — `artifacts` sin espacio ni *lease*.** Es estado del host como `cookies setDefault`;
  solo alcanzable por el protocolo (socket 0600 del usuario, stdin, controles de la ventana),
  nunca por el contenido de una página. MCP solo lo lee: cambiar carpetas es decisión del
  usuario.
- **D9 — Precedencia** por tipo: flag > env > guardada > `NAUTAZ_ARTIFACTS` > por defecto.
  `setDirs` guarda aunque un flag/env gane y lo informa (`overriddenBy`). Todo o nada: si una
  carpeta se rechaza no se guarda ninguna.
- **D10 — Carpetas rechazadas:** sistema (`/etc`, `/usr`, `/bin`, `/sbin`, `/lib*`, `/proc`,
  `/sys`, `/dev`, `/boot`, `/run`, `/var/lib`, `/var/run`, `/var/cache`, `/var/log`,
  `/var/spool`, `/snap` y sus subcarpetas), raíces compartidas (`/`, `/home`, `/tmp`, `/var`,
  `/var/tmp`, `/opt`, `/mnt`, `/media`, `/srv`, `/root`; sus subcarpetas sí), dentro del
  perfil del navegador, un enlace simbólico, algo que no sea carpeta; también a través de un
  padre enlazado (se comprueba la ruta canónica). Se crea con 0700 y se prueba la escritura.
- **D11 — Retención segura.** En una carpeta elegida por el usuario (flag, env o guardada)
  solo cuentan y se podan nombres de Nautaz (`<uuid>.png`, `<uuid>.{webm,mp4,json,part}`,
  `<uuid>/` de evidencia): `~/Imágenes` puede contener otras fotos.
- **D12 — PDF y evidencia** usan el mismo mecanismo (era trivial); la ventana solo expone
  capturas y grabaciones.
- **D13 — Rótulos con Manrope** (`ab_glyph` 0.2.32, ya en el árbol por egui; Apache-2.0) en
  vez de una fuente de mapa de bits: misma tipografía que la marca.

## Sesiones largas y sin tiempos muertos (2026-12-06)

Las sesiones de un agente duran decenas de minutos y la mayor parte es el agente pensando
con la página quieta. Antes: 60 s por defecto, tope 10 min, 200 MiB/2 GiB, y el vídeo se
cortaba justo tras la última acción.

- **D14 — Límites.** `maxDurationMs` 30 min por defecto, tope **2 h**; `maxBytes` **1 GiB**
  por defecto, tope **4 GiB**. Referencias: Playwright graba VP8 a 1 Mb/s fijo en tiempo
  real (<https://dev.to/mutsuntsai/replacing-playwrights-hardcoded-vp8-encoder-a-deep-dive-into-pagescreencast-43ee>,
  <https://github.com/microsoft/playwright/issues/31424>); Loom limita a 5 min en el plan
  gratuito y no limita en Business
  (<https://support.atlassian.com/loom/docs/how-long-can-i-record/>); YouTube recomienda
  8 Mb/s para 1080p30 de vídeo natural (<https://support.google.com/youtube/answer/1722171>),
  muy por encima de lo que necesita una interfaz casi estática. Nuestro objetivo de libvpx es
  ~2 bit/píxel/s (≈ 2 Mb/s a 1280×800, ≈ 4,1 Mb/s a 1080p) en VBR, VFR (una página quieta no
  produce fotogramas): en el peor caso 30 min a 1080p son ≈ 0,93 GB (< 1 GiB) y 2 h ≈ 3,7 GB
  (< 4 GiB), así que el tamaño no corta antes que la duración. 4 GiB mantiene el `mdat` del
  MP4 propio en 32 bits (ISO-BMFF exige `largesize` por encima); WebM (EBML) y el MP4 de
  `ffmpeg` no tienen ese límite. Las cuotas por defecto suben a 4 GiB de grabaciones y 6 GiB
  en total (cabe una grabación máxima) y un `record start` **sin** `maxBytes` baja el tamaño
  por defecto a lo que quede de cuota (`QUOTA_EXCEEDED` solo si quedan < 256 KiB); un
  `maxBytes` explícito sigue reservándose entero.
- **D15 — Memoria acotada.** El índice MP4 crece 24 B por muestra en memoria (≈ 5 MB a
  30 fps durante 2 h; mucho menos con VFR y recorte de pausas) y el `moov` ≈ 16 B por
  muestra; las escenas de la capa, los rótulos del *sidecar* (64) y el *stderr* de `ffmpeg`
  (4 KiB) ya estaban acotados; las *cues* de libwebm son una por fotograma clave.
- **D16 — `maxDurationMs` es reloj real** desde `start`, pausas recortadas incluidas: es un
  límite de seguridad predecible (un agente que olvida parar no deja un proceso grabando para
  siempre) y acota también la duración del vídeo, que siempre es ≤ la real.
- **D17 — Sin tiempos muertos (`idle:"skip"`, por defecto).** Una pausa sin actividad más
  larga que `idleThresholdMs` (1,5 s; 0,5–60 s) se recorta a 0,8 s de imagen quieta y el
  vídeo sigue sin hueco en la siguiente actividad (`IdleCompactor`, puro y TDD). Actividad:
  un repintado que cambia **más de 256 píxeles** respecto al último fotograma codificado
  (animaciones, vídeo, navegación), una acción del agente (las marcas llegan con su hora) o
  la capa animándose. Se comparan píxeles y no se confía en `on_paint` porque CEF repinta sin
  cambios y un cursor de texto parpadeando repinta cada ~0,5 s: el parpadeo (y los repintados
  idénticos) se codifican dentro de los 0,8 s y se descartan después (`idleDropped`). La
  comparación va en el hilo del codificador, por bloques de 64 bytes y con salida temprana.
  Con H.264 (tasa constante) el relleno de fotogramas repetidos sigue el tiempo de vídeo, que
  se detiene al acabar la pausa visible. `idle:"keep"` conserva el comportamiento anterior.
- **D18 — Cola (`tailMs`, 2 s; 0–10 s; también en `stop`).** `record stop` sigue grabando
  `tailMs` (bombeando CEF), luego finaliza y devuelve `path`/`sha256`. El vídeo termina con el
  último fotograma repetido al menos `tailMs` después de la última actividad (o hasta la
  parada si la página seguía cambiando), nunca con toda la pausa previa. La parada automática
  (`maxDuration`/`maxBytes`), cerrar el espacio y el apagado no esperan cola: son límites
  duros. La espera de finalización escala con el archivo (5 s + 1 s por 64 MiB, ≤ 2 min) y,
  en una parada pedida, bombea CEF.
- **D19 — Informe.** `record status/stop` añaden `idle`, `idleThresholdMs`, `tailMs`,
  `idleSkippedMs`, `idleSkips` e `idleDropped`; `elapsedMs` es el reloj real (congelado al
  parar) y `durationMs` la duración del vídeo. El *sidecar* añade `wallMs`, `idle {mode,
  thresholdMs, holdMs, skippedMs, skips, droppedFrames}` y `tailMs`. Los valores por defecto
  de `idle`/`tailMs` no se guardan con `setDefaults` (solo parámetros del protocolo).

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R01 | `record` con `cursor` por defecto `true`; `cursor:false` lo oculta | E2E: sin cursor ni acciones no hay píxeles Canal |
| R02 | Desplazamiento suavizado y acotado entre puntos de entrada | TDD de `glide_duration_ms`/`ease_in_out`/`cursor_at`; E2E: ≥ 12 posiciones distintas del cursor; el primer clic espera 0,15–1,5 s |
| R03 | Onda de clic (doble = dos anillos, derecho en Arena), trazo de arrastre, flecha de rueda/`scrollBy`/`scroll`, marca táctil | TDD de la escena; E2E: anillo detectado alrededor del punto del clic; marcas por tipo en el *sidecar* |
| R04 | Rótulo de teclas y escritura; texto sensible/secreto como `•••`, campo desconocido = recuento | TDD de `typed_reveal`/`typing_caption`; E2E: rótulos del *sidecar* y secreto ausente de *sidecar* y `status` |
| R05 | La capa solo está en el vídeo | la escena se dibuja en el trabajador; `screenshot` no cambia |
| R06 | Rendimiento: el trabajador mide `encodeAvgUs`/`encodeMaxUs` con la capa | E2E: media < 33 ms a 15 y 30 fps |
| R07 | `format` `webm`/`mp4`, `mp4` → VP9, `mp4`+`vp8` y `webm`+`h264` = `INVALID_ARGUMENT` | TDD; E2E |
| R08 | MP4 VP9 válido y reproducible en Chromium | ffprobe (vp9, fotogramas = `encoded`, duración), decodificación limpia, `<video>` en un espacio con `loadedmetadata` y 1280×800 |
| R09 | H.264 con el `ffmpeg` del sistema, *faststart*; sin `ffmpeg` → `RECORDING_CODEC_UNAVAILABLE` con motivo | E2E con `ffmpeg` (`libx264` aquí) y con `PATH` sin `ffmpeg` |
| R10 | Mismos límites, *sidecar*, 0600, sha256 y categoría `recordings` | E2E |
| R11 | Formato/códec por defecto guardado (`setDefaults`) | E2E: `record` sin `format` → MP4 VP9 |
| R12 | Carpetas por tipo con precedencia flag > env > guardada > `NAUTAZ_ARTIFACTS` > por defecto | TDD; E2E con dos procesos |
| R13 | `artifacts dirs/setDirs/reset/setDefaults` en caliente, con `via` | E2E: la siguiente grabación/captura va a la nueva carpeta sin reiniciar |
| R14 | Validación de carpetas (D10) y sin rutas por comando | TDD + E2E (`/etc/nautaz`, `/`, perfil, enlace, relativa) |
| R15 | Cuotas y `nautaz artifacts prune` sobre las carpetas efectivas sin tocar archivos ajenos | TDD + E2E (`holiday.png` sobrevive) |
| R16 | `capabilities` informa carpetas, formatos, códecs y `ffmpeg` | E2E |
| R18 | Sesiones largas: 30 min por defecto, tope 2 h (reloj real), 1 GiB/4 GiB, tamaño por defecto ajustado a la cuota | TDD (`long_sessions_limits_and_defaults`, `record_budget`); E2E: 1 h aceptada, > 2 h rechazada |
| R19 | Pausas sin actividad recortadas por defecto (`idle`, `idleThresholdMs`), `keep` las conserva | TDD de `IdleCompactor`/`frame_change`; E2E: pausa de 5 s recortada (duración ≪ reloj), `keep` ≥ 5 s, también con H.264 |
| R20 | Cola tras `stop` (`tailMs`, 2 s) con `path`/`sha256` al terminar | TDD de `IdleCompactor::end`; E2E: +~2 s frente a `tailMs:0` |
| R21 | `stop`/`status`/*sidecar* informan reloj real, duración del vídeo y pausas recortadas | E2E |
| R17 | Preferencias «Grabaciones y capturas»: carpetas, abrir, restablecer, formato por defecto (H.264 desactivado con motivo sin `ffmpeg`), por el mismo camino que el protocolo (`source:"ui"`) | TDD del modelo; E2E de ventana con el hook `ui.artifacts` |

## Contrato

```json
{"method":"record","params":{"space":"SP","action":"start"}}
{"method":"record","params":{"space":"SP","action":"start","format":"mp4","fps":15}}
{"method":"record","params":{"space":"SP","action":"start","codec":"h264"}}
{"method":"record","params":{"space":"SP","action":"start","cursor":false,"actions":false}}
{"method":"artifacts","params":{"action":"dirs"}}
{"method":"artifacts","params":{"action":"setDirs","recordings":"/home/me/Vídeos/nautaz","screenshots":"/home/me/Imágenes/nautaz"}}
{"method":"artifacts","params":{"action":"reset","kinds":["recordings"]}}
{"method":"artifacts","params":{"action":"setDefaults","format":"mp4","codec":"vp9"}}
{"method":"artifacts","params":{"action":"setDefaults","reset":true}}
```

`record` (`stop`/`status`) añade `format`, `encoder` (`null` = libvpx), `actions` y
`synthesized`:

```jsonc
{"recording":{"id":"…","state":"stopped","format":"mp4","codec":"vp9","encoder":null,"fps":15,
  "width":1280,"height":800,"cursor":true,"actions":true,"durationMs":3466,"captured":21,
  "synthesized":40,"encoded":61,"droppedQueue":0,"droppedLimit":0,"bytes":181234,
  "encodeAvgUs":6502,"encodeMaxUs":11411,"stopReason":"requested",
  "path":"/…/recordings/<uuid>.mp4","sha256":"…"}}
```

*Sidecar* `<uuid>.json`: además de lo anterior, `overlay {cursor, actions, captionLocale,
captions[], marks{click,move,drag,wheel,touch,caption}, marksDropped, synthesizedFrames}`.

`artifacts` (todas las acciones devuelven la vista; las escrituras añaden `changed`):

```jsonc
{"dirs":{"recordings":{"path":"/home/me/Vídeos/nautaz","via":"config","saved":"/home/me/Vídeos/nautaz",
  "overriddenBy":null,"flag":"--recordings-dir","env":"NAUTAZ_RECORDINGS_DIR",
  "default":"/home/me/.local/share/nautaz/artifacts/recordings"},
  "screenshots":{…},"pdf":{…},"evidence":{…}},
 "base":"/home/me/.local/share/nautaz/artifacts","config":"/home/me/.config/nautaz/artifacts.json",
 "recordingDefaults":{"format":"mp4","codec":"vp9","via":"config"},"perCommandPaths":false,
 "changed":["recordings"]}
```

`<config>/artifacts.json` (0600): `{"version":1,"dirs":{"recordings":"/…"},"recording":{"format":"mp4","codec":"vp9"}}`.

Errores: `INVALID_ARGUMENT` (pares, rutas relativas o con `..`, campos ajenos),
`ARTIFACT_DIR_REFUSED`, `ARTIFACT_DIR_UNWRITABLE`, `CONFIG_UNAVAILABLE`,
`RECORDING_CODEC_UNAVAILABLE` (`codec`, `ffmpeg {available, path, encoder, version, reason,
source}`, `alternatives`).

`capabilities.recording`: `formats`, `containers`, `codecs` (h264 solo si hay `ffmpeg` útil),
`defaultFormat`, `defaultCodec`, `ffmpeg`, `cursor {default, glideMs}`, `actions {default,
marks, typedText}`, `mp4Index`, `h264Timeline`, `dir`. `capabilities.artifacts`: `folders`
(la vista de `dirs`), `command`, `actions`.

Flags (`serve`, ventana, stdin): `--screenshots-dir`, `--recordings-dir`, `--pdf-dir`,
`--evidence-dir`. Env: `NAUTAZ_SCREENSHOTS_DIR`, `NAUTAZ_RECORDINGS_DIR`, `NAUTAZ_PDF_DIR`,
`NAUTAZ_EVIDENCE_DIR`, `NAUTAZ_FFMPEG`, `NAUTAZ_CONFIG_DIR`.

## TDD

- `nautaz-protocol` (23 nuevas): pares formato/códec y valores por defecto guardados,
  opciones de `stop`/`status`, comando `record` en el cable; `artifacts` (acciones y campos,
  rutas, `setDefaults`, tipos); deslizamiento y *easing*, cursor desde el centro y entre
  objetivos (monótono), clic sin deslizamiento, tipos de clic, arrastre/rueda/táctil, rótulos
  y su registro, historial acotado, redacción del texto escrito, rótulos de teclas e idioma,
  rasterizado (anillo, fuera de marco, BGRA), caja del rótulo; MP4 (cajas, tabla de muestras
  VFR, `vp09`/`vpcC`, marcas de tiempo, estimación del índice, niveles VP9).
- `nautaz-runtime` (12 nuevas): precedencia, ruta de configuración, carpetas rechazadas,
  `check_dir` (0700, enlaces, padre enlazado a `/etc`, archivo, perfil), registro (guardar,
  aplicar, reiniciar, env que gana, todo o nada, defaults, 0600), archivo corrupto, flags;
  `ffmpeg` (lista de codificadores, `PATH`, ausencia, argv); `scan_layout` estricto.
- `nautaz-theme` (1): tintas de la capa y contraste del rótulo.
- `nautaz-interfaces`: flags `--<tipo>-dir` de `serve`; MCP `inspect artifacts` solo lectura.
- `nautaz-desktop` (10): filas desde la vista `dirs`, origen en palabras ES/EN, opciones de
  formato con H.264 desactivado y su motivo, consultas `setDirs`/`reset`/`setDefaults`,
  campo vacío/relativo/`..`, ruta acortada por el centro.

## Evidencia

Binario `--features desktop,recording`, Linux, 2026-11-28.

- `cargo test --locked`: 479 (103 raíz + 2 arquitectura + 3 contrato + 24 import + 15
  interfaces + 185 protocolo + 102 runtime + 10 theme + 35 update); `cargo test --locked -p
  nautaz-desktop`: 142 (132 antes; 10 del modelo de la sección).
- `cargo fmt --all --check`, `cargo clippy --all-targets --locked -- -D warnings`, `cargo
  clippy -p nautaz-cef -p nautaz-desktop --all-targets --locked -- -D warnings`, `cargo clippy
  -p nautaz-cef --features recording --all-targets --locked -- -D warnings`, `cargo check
  --locked --features cef-check,desktop`: limpios.
- `scripts/audit.sh`: licencias, *bans* y fuentes OK; `ab_glyph` ya estaba en el árbol (egui).
  Único aviso `url` 2.5.8 (RUSTSEC-2026-0592), previo a esta spec.
- `check_examples.py` (binario sin CEF con `--target-dir` propio): 305 ejemplos, 0 fallos.
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_recording019.py target/debug/nautaz`:
  **41/41** (con `ffmpeg` del sistema y `libx264`): cursor en ≥ 12 posiciones, anillo del clic
  y chip del rótulo detectados en los fotogramas decodificados, rótulos del *sidecar*
  (`Escribiendo «hola nautaz»`, `Ctrl+A`, `Escribiendo •••`) y el secreto ausente; MP4 VP9
  válido y cargado por `<video>` en Chromium (como el WebM); H.264 *faststart* a tasa
  constante; precedencia con dos procesos; `PATH` sin `ffmpeg` → `RECORDING_CODEC_UNAVAILABLE`;
  carpetas rechazadas; poda sin tocar `holiday.png`. Métricas (1280×800, 15 fps, máquina
  libre): media de codificación 6,5 ms, máximo 11–60 ms, 70–73 fotogramas sintetizados de
  84–86; el primer clic esperó ~0,4 s por el deslizamiento. Con la máquina cargada por otros
  procesos (carga media 30) la media subió a 98–112 ms y una parada tardó más de 2 s
  (`stopping`): el E2E espera ese caso.
- Regresiones: `e2e_s2_recording.py` (headless; ahora acepta correr sin `DISPLAY`) **30/30**
  con el cursor por defecto (30 fps, media 8,4 ms); `e2e_s2.py --headless` **171/171** en la
  tercera corrida (la primera se cortó en F22 por `focus.after:null` y la segunda dio 170/171
  en F54 `act navigate` con `phase:"loading"`: fallos de temporización distintos, sin grabación
  activa, con la máquina cargada).
- Ventana (`DISPLAY=:1`, sockets propios, sin `--xephyr`): `e2e_s3_artifacts_ui.py` **27/0** con
  `ffmpeg` (H.264 elegible) y **27/0** con `NAUTAZ_FFMPEG` inexistente (H.264 desactivado con
  motivo, `OPTION_DISABLED`), `e2e_s3_layout.py`
  **34/34**, `e2e_s3_session_ui.py` **30/0**.
- Vídeos de muestra (`--samples DIR`): el mismo recorrido (deslizamientos, onda de clic,
  `fill` con rótulo, `Enter`, arrastre, doble clic) en WebM VP8 y MP4 VP9, ~4 s.

### Sesiones largas (2026-12-06)

Binario `--features cef-engine,recording`, Linux, *headless*.

- `cargo test --locked`: 498 (106 raíz + 2 arquitectura + 3 contrato + 24 import + 15
  interfaces + 195 protocolo + 108 runtime + 10 theme + 35 update). TDD nuevo:
  `long_sessions_limits_and_defaults`, `idle_and_tail_params`, `status_reports_idle_and_tail`,
  `recording_idle::*` (`frame_change`, `IdleCompactor`, `end`, espera de parada) y
  `s019_record_budget_clamps_the_default_size_to_the_quota_left`.
- `cargo clippy --all-targets --locked -- -D warnings`, `cargo clippy -p nautaz-cef --features
  recording --all-targets --locked -- -D warnings`, `cargo check --locked --features
  cef-check,desktop`: limpios.
- `e2e_s3_recording019.py` **50/50** (nueve comprobaciones nuevas, apartado D): pausa de 5 s
  recortada (5,34 s reales → 1,74 s de vídeo, `idleSkips` ≥ 1, *sidecar* con `wallMs` e
  `idle`), `idle:"keep"` → 5,35 s, H.264 también recortado, cola: 2,32 s con cola frente a
  0,31 s con `tailMs:0` y la parada respondió con `path`/`sha256` a los 2,08 s; 1 h y 3 GiB
  aceptados, > 2 h rechazado.
- `e2e_s2_recording.py` **30/30** (varias corridas). Ajustes: la comprobación del timeline de
  ~4 s para con `tailMs:0`; la de `spaceClosed` espera el *sidecar* (cerrar sigue esperando
  como mucho 2 s y, con la máquina cargada, termina justo después).
- Corregido de paso: `glide_cursor` restaba `wait - elapsed` tras bombear CEF y con la máquina
  cargada el hilo principal entraba en pánico (`overflow when subtracting durations`); ahora
  `saturating_sub`. Era previo a este cambio (aparecía como un cuelgue de 60 s del E2E).
- La duración del vídeo nunca supera `maxDurationMs` aunque el trabajador detecte el límite
  tarde.

## Riesgos

- **Latencia al grabar (D1).** Cada acción de puntero espera hasta 400 ms mientras se graba
  con `cursor:true`; una página que cambia en ese intervalo puede invalidar el *hit-test*.
  Mitigación: acotado, solo grabando, `cursor:false` lo evita.
- **Texto escrito en el vídeo.** Lo que se teclea en un campo normal aparece en el rótulo (y
  ya aparecía en la página). La redacción depende de `sensitive` y del registro de secretos;
  un secreto en un campo no marcado como sensible y no registrado se vería (igual que en la
  página). `actions:false` lo evita.
- **`ffmpeg` del usuario.** Versión, codificadores y licencia son suyos; si falla a mitad, la
  grabación termina con `error` y el *stderr* recortado. `h264_nvenc`/`h264_qsv` pueden
  listarse y no funcionar sin hardware: el error llega al parar.
- **Carpetas del usuario.** Se escribe en carpetas que también usa el usuario; la poda solo
  toca nombres de Nautaz. Cualquiera con acceso al socket puede cambiarlas, el mismo límite de
  confianza que el resto del protocolo.
- **MP4 con `moov` al final.** Algunos reproductores en *streaming* sin rangos no lo
  reproducirán hasta descargarlo entero; H.264 sí sale con *faststart*.

## Límites conocidos

- Los fotogramas sintetizados y los pintados reales pueden superar algo los `fps` pedidos.
- El cursor del vídeo es el del agente (no el del usuario en la ventana).
- `xdg-open` y las carpetas son Linux; Windows/macOS compilan pero no se han probado.
- La sección de Preferencias relee las carpetas al abrirse si pasaron 30 s; un cambio hecho por
  un agente justo antes no se ve hasta entonces. «Abrir carpeta» se desactiva si la carpeta aún
  no existe; el lanzamiento real de `xdg-open` solo se probó en simulación (`dryRun`).
- La ventana solo expone capturas y grabaciones; PDF y evidencia se cambian por protocolo.
