# Operación, control y evidencia — Nautaz Browser

> **Tipo:** documentación operativa y evidencia — S1, Linux, 2026-10-20. No es una spec; se conserva como referencia del producto.

Registro de cómo se compiló, ejecutó y controló Nautaz Browser en Linux (2026-10-20), con resultados observados. Complementa S1; no sustituye sus gates.

## 1. Compilar y ejecutar

| Objetivo | Comando | Resultado observado |
| --- | --- | --- |
| Núcleo | `cargo test --locked` | 11 pruebas pasan |
| Motor CEF | `cargo build --locked --features cef-engine` | Compila; descarga CEF (~2 min con red) |
| Motor + UI | `cargo build --locked --features desktop` | Compila; ventana funcional |

Requisitos de ejecución:

- **`LD_LIBRARY_PATH=target/debug`** (o `release`). `libcef.so` queda junto al binario y el loader no la encuentra sin esto (`error while loading shared libraries: libcef.so`).
- Display X11/Wayland disponible, incluso con `--service` (offscreen no es headless).
- `NAUTAZ_ARTIFACTS=<dir>` para controlar dónde se guardan los PNG (por defecto `artifacts/`).
- Aviso inofensivo de CEF: `Please customize CefSettings.root_cache_path`.

## 2. Control del navegador (cómo se manejó)

El protocolo es JSONL por stdin/stdout (ver S1). Reglas prácticas descubiertas:

1. **Un único proceso persistente.** Cerrar stdin (EOF) apaga la app y se pierden todos los espacios. Una llamada de shell aislada (`echo ... | nautaz`) no sirve.
2. **`shutdown` no lleva `params`.** `{"id":"9","method":"shutdown"}`. Con `"params":{}` devuelve `COMMAND_ERROR: expected unit variant Command::Shutdown`.
3. **Observar solo por captura.** No hay DOM ni selectores: `screenshot` → mirar la imagen → calcular coordenadas → `click`/`type`.
4. **Protocolo de frescura, no esperas a ciegas.** `loaded` no implica frame fresco. Leer `status.frameGeneration` (baseline) antes de la acción; tras ella, sondear `status` hasta que supere el baseline (y, para estabilidad, deje de cambiar ~300 ms); capturar con `screenshot` + `min_generation = baseline + 1`. CEF fusiona pinturas: una acción puede dar un solo frame (medido con clic+texto+clic), por eso no se exige baseline+2. La garantía es "hubo un frame pintado tras leer el baseline"; no prueba que el efecto ya esté pintado. Probar el efecto en la página (ver `examples/smoke.py`: el fixture reporta el valor tecleado a un servidor local). Ejemplo en `smoke.py`; `e2e_s1.py` comprueba `STALE_FRAME`.
5. **Stdout solo JSON**; los logs de CEF van a stderr.

### Driver persistente para herramientas sin pipe abierto

Cuando el controlador solo puede ejecutar comandos sueltos (un agente, un CI), usar `examples/session_driver.py` + `examples/send.sh`: el driver es dueño del proceso y expone dos archivos (`in.cmd` de entrada, `o.out` de respuestas).

```bash
export LD_LIBRARY_PATH=$PWD/target/debug NAUTAZ_ARTIFACTS=$PWD/artifacts
D=/ruta/a/sesion
python3 examples/session_driver.py $PWD/target/debug/nautaz $D &   # sin --service: abre la ventana

examples/send.sh $D '{"id":"1","method":"space.create","params":{"viewport":{"width":1280,"height":800}}}'
# copiar result.space a SP
examples/send.sh $D '{"id":"2","method":"navigate","params":{"space":"SP","url":"https://example.com"}}' 6
examples/send.sh $D '{"id":"3","method":"status","params":{"space":"SP"}}'
examples/send.sh $D '{"id":"4","method":"screenshot","params":{"space":"SP"}}' 2   # devuelve result.path (PNG)
examples/send.sh $D '{"id":"5","method":"shutdown"}' 6                            # el driver termina con código 0
```

Detalles que costaron tiempo:

- `send.sh` **añade** (`>>`) a `in.cmd`; truncarlo desincroniza el offset del driver y produce `invalid type: string ","`.
- Los procesos lanzados con `&` dentro de una llamada de shell pueden morir al terminar la llamada; en herramientas con modo "segundo plano" usar ese modo para el driver.
- No usar `pkill -f` con un patrón que aparezca en el propio comando; usar `[d]river.py`.

## 3. Ejemplo verificado: traducir en DeepL

Flujo completo por coordenadas (viewport 1280×800), cada paso confirmado con captura:

| Paso | Comando | Verificación visual |
| --- | --- | --- |
| 1 | `space.create` 1280×800 | `result.space` |
| 2 | `navigate` `https://www.deepl.com/es/translator` | `status.phase = loaded`; página y aviso de cookies |
| 3 | `click` (479,743) | Cierra el aviso de cookies |
| 4 | `click` (368,172) | Abre el selector de idioma de origen |
| 5 | `type` `español` | Filtra la lista (los acentos se envían bien) |
| 6 | `click` (209,291) | Origen: español, destino: inglés (americano) |
| 7 | `click` (240,400) + `type` `hola mundo` | Texto en el cuadro de origen |
| 8 | esperar frame nuevo y estable (la sesión usó 5 s antes del protocolo) + `screenshot` | **Traducción: "Hello, world"** (alternativas "Hello, World!", "Hello, World") |

Las coordenadas dependen del layout de DeepL en ese momento y no son contrato: siempre tomar una captura antes de cada clic.

## 3b. Cierre de pendientes S1: `examples/e2e_s1.py`

Prueba de aceptación automatizada. La página bajo prueba informa a un servidor local (`/report`) lo que observa, así las aserciones no dependen de capturas. Resultado: **26/26** en `--desktop` y en `--service` (ver nota sobre el ratón).

```bash
export LD_LIBRARY_PATH=$PWD/target/debug NAUTAZ_ARTIFACTS=$PWD/artifacts
python3 examples/e2e_s1.py $PWD/target/debug/nautaz            # servicio
python3 examples/e2e_s1.py $PWD/target/debug/nautaz --desktop  # con ventana
```

| Req. | Qué se comprueba | Resultado |
| --- | --- | --- |
| F04 | Dos espacios, mismo origen: A fija cookie y localStorage y los lee (control); B no ve ninguno | ✅ |
| F13 | `window.open` devuelve `null` y `/popup-target` nunca se pide; el enlace de descarga no escribe fichero en `~/Descargas` y la página se mantiene; cámara denegada, geolocalización `denied:1`, notificaciones no concedidas; el diálogo de archivos se cancela sin elegir nada | ✅ |
| F09 | `status.cursor` = último click; el de otro espacio no cambia; un click fuera del viewport se rechaza sin alterar el cursor; la UI dibuja el cursor (flecha verde en la tarjeta, verificado en captura) | ✅ |
| UC02 | El puntero X físico no cambia en ninguna ventana [click, click+1.2 s] | ✅ |
| Extra | Error de carga → `failed` + error y la app sigue viva; noveno espacio rechazado; `shutdown` con salida 0 | ✅ |

Notas de método:

- **El ratón físico se mide en un X privado aislado.** Para tests automáticos usar `--service` sobre el display existente (`DISPLAY=:1`) sin `--xephyr`: no se abre ventana y no se interrumpe al usuario. Si se necesita un X privado, usar Xvfb (sin ventana) cuando esté instalado; Xephyr abre una ventana visible y puede robar foco/cursor, así que queda solo para inspección visual manual. El script muestrea el puntero a 20 Hz y solo falla si cambia dentro de la ventana de un click.
- La app no genera eventos X de ratón: los clicks van a `BrowserHost` por OSR. Experimento de control (servicio, 800×600, 6 pasos): con clics, el puntero queda fijo en (700,450); **sin clics** apareció un barrido suave (1074,0)→… en una de dos ejecuciones. Es el puntero real del host cruzando la ventana de Xephyr, no la app. Si el check falla, mirar la trayectoria impresa: un barrido continuo es humano; un salto aislado coincidente con un click sería defecto real.
- Un fallo de este check en un display compartido no es evidencia contra la app; repetirlo sin tocar el ratón.
- `--desktop` en Xephyr funciona con render por software (`vulkan: No DRI3 support`, solo aviso).

## 4. Defectos encontrados y corregidos

| Defecto | Causa | Corrección |
| --- | --- | --- |
| `--features desktop` entraba en pánico al arrancar: `No wgpu backend feature ... was enabled` | `eframe` con `default-features = false` no activaba ningún backend wgpu | `Cargo.toml`: dependencia opcional `wgpu` 27 (`vulkan`, `gles`) dentro de la feature `desktop`; `Cargo.lock` solo añade crates de backend |
| Mosaico: imagen desplazada, tarjetas de 893 px y etiqueta a la derecha; con 8 espacios la segunda columna salía recortada | Las celdas de `egui::Grid` usan layout horizontal: cabecera, imagen y etiqueta se colocaban en fila | `crates/nautaz-desktop/src/lib.rs`: contenido de la tarjeta envuelto en `ui.vertical`. Verificado con 1 y 8 espacios en 1400×900 |
| Espacio con error de carga pasaba de `failed` a `loading` y se quedaba ahí | La página de error de Chromium dispara otra `on_loading_state_change(loading=1)`, que sobrescribía la fase | `crates/nautaz-cef/src/engine.rs`: con `error` presente no se cambia la fase; `begin_navigation` ya limpia el error. Cubierto por el check "sigue failed tras la página de error" |
| `shutdown` en `desktop` no terminaba el proceso | `update` enviaba `ViewportCommand::Close`; eframe lo devolvía como `close_requested` y el código lo cancelaba (`CancelClose`) en bucle (~15 000 iteraciones) | `crates/nautaz-desktop/src/lib.rs`: no cancelar el cierre cuando CEF ya terminó de cerrar |

## 5. Limitaciones observadas (sin resolver)

- Frescura: resuelta la captura atrasada del smoke (antes: con 0.3 s de espera salía el input vacío). Ahora `smoke.py` usa el protocolo de generaciones y confirma el efecto por callback de la página; 5/5 corridas OK (servicio y escritorio). Queda: el frame validado puede ser uno en vuelo anterior a la acción, y no hay `navigationId`/`viewportRevision` ni espera por condición (S2).
- Mosaico: no se capturó el caso de 4 espacios ni ventanas más estrechas (una columna, umbral 850 px).
- **Una sola instancia por usuario:** `root_cache_path` no está configurado (el aviso de CEF), así que dos procesos `nautaz` se disputan el mismo perfil. El segundo falla con `CEF initialize failed` (CEF muestra "Se está abriendo en una sesión de navegador existente"). Observado al lanzar el driver mientras corrían otras pruebas. Para varios agentes en paralelo hará falta un perfil temporal distinto por instancia; no implementado.
- No verificado: popups/selects OSR compuestos, Windows/macOS, headless real.
- Capacidades S1 limitadas: `type` inserta en el foco sin borrar; click solo por coordenadas; sin teclas especiales, selectores DOM, hover/drag ni zoom/DPR.
- Las capturas pueden contener datos sensibles de la página; tratarlas como evidencia sensible.

## 6. Red: qué intercepta `route` (medido, specs 026 y 032)

- **Interceptado:** `fetch`/XHR de la página, subrecursos y navegaciones (por el
  `RequestHandler` de CEF), y desde la spec 032 también el `fetch` de un *service worker*.
- **Cómo se resolvió el *service worker* (R6 de la 032).** En CEF 154 su `fetch` no pasa por el
  `RequestHandler` del navegador (GAP de la 026). Antes de tocar el motor se midió con Chrome
  158 y un *script* propio: una sesión DevTools del *target* de la página (lo mismo que da
  `send_dev_tools_message` en CEF) con `Target.setAutoAttach {flatten:true}` recibe
  `Target.attachedToTarget` del *worker*; `Fetch.enable` en esa sesión hijo pausa su `fetch` y
  `Fetch.fulfillRequest` lo contesta sin que llegue al servidor. El motor hace lo mismo al
  añadir la primera regla de un espacio (`engine/network.rs`, `ServiceWorkerRoutes`): cada
  petición pausada se decide con las mismas reglas (`fulfill` → `Fetch.fulfillRequest`,
  `abort` → `Fetch.failRequest`, `continue` → `Fetch.continueRequest` con las cabeceras) y deja
  su evento en `status.routeEvents`. `e2e_s3_network.py`: la página recibe el cuerpo de la regla,
  el servidor no recibe la petición (`/sw-upstream` 0 veces) y hay evento de ruta;
  `capabilities.network.routes.serviceWorkers:true`.
- **Coste:** mientras el espacio tenga el observador (desde la primera regla hasta cerrarlo),
  cada petición del *worker* hace un viaje de ida y vuelta por DevTools aunque ninguna regla
  coincida.
- **No interceptado:** el *handshake* de WebSocket (medido: llega al servidor) ni WebRTC.
