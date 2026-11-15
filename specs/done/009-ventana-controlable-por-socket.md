# 009 — Ventana de escritorio controlable por socket

> **Estado:** done — 2026-11-15 — `examples/e2e_s3_desktop_socket.py` 47 PASS / 0 FAIL con la ventana real (`desktop,recording`, `DISPLAY=:0`); `e2e_s3_layout.py` 34/34, `e2e_s2_cli.py` 30/30 y `e2e_s2_cancel.py` 13/13 sin regresión; `cargo test --locked` 291 y `cargo test --workspace --locked` 317 en verde.

## Problema

La ventana Nautaz (`nautaz` sin subcomando, build `desktop`) solo leía órdenes por stdin y
`nautaz serve` no tiene ventana. Un agente con `nautaz cli` o `nautaz mcp` no podía manejar la
ventana que el usuario está mirando; había que escribir un driver de stdin.

## Resultado esperado

Con la ventana abierta, `nautaz cli …`, `nautaz mcp` y `nautaz gherkin` hablan con ella por el
socket del daemon, y stdin sigue funcionando igual (demos y E2E existentes).

## Alcance / no alcance

Alcance: socket del daemon en la ventana (Linux), opt-out, socket ocupado/stale, cierre ordenado,
`capabilities.window`, mismo camino de comandos (incluido `HostEngine`: cuotas y hechos del host).

No alcance: Windows/macOS (la ventana sigue con su gate), `--service` (no tiene ventana y no
abre socket), un socket por espacio, TCP, reenviar los ganchos `ui.*` de stdin por el socket.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| W1 | La ventana escucha en el mismo endpoint que `serve` (`$XDG_RUNTIME_DIR/nautaz/nautaz.sock`, `--socket PATH`); `--no-socket` o `NAUTAZ_NO_SOCKET=1` la dejan solo con stdin | `parse_window_socket`: default, `--socket`/`--socket=`, flag > env, `--socket` gana a env, `--service` sin socket, errores `INVALID_ARGUMENT`/`SOCKET_PATH_TOO_LONG`; E2E `--no-socket` → `socket.status:"disabled"` |
| W2 | Las órdenes del socket van por el mismo camino que stdin y `serve` (`HostEngine` → motor, en el hilo de UI) | E2E: `space.create`, `navigate`, `wait`, `screenshot fullPage`, `pdf`, `layout maximize/status/restore` por CLI contra la ventana; stdin ve los espacios y el layout a la vez |
| W3 | `cancel` lo responde el hilo del listener sin esperar a la UI | Test `w2_listener_bridge_feeds_an_external_engine_loop`; E2E: `cancel` en 0,02–0,03 s aborta un `wait` largo con `CANCELLED` |
| W4 | Un socket stale se recupera (solo si es un socket del usuario); uno vivo nunca se roba | Test `w4_window_bind_recovers_a_stale_socket_but_never_a_live_one_or_a_file`; E2E con fichero stale previo |
| W5 | `capabilities.window` informa de la ventana y del socket | `present`, `control` (`socket+stdin`/`stdin`), `socket.{path,status,error}`; `layout.desktop:true`; `serve`/`--service` dan `present:false` |
| W6 | Socket ocupado: la ventana abre igualmente, avisa por stderr y queda solo con stdin | E2E: segunda ventana en el mismo socket, `status:"busy"`, `SOCKET_BUSY` en stderr, el socket de la primera sigue sirviendo |
| W7 | `shutdown` (socket o stdin), cerrar la ventana y SIGTERM cierran en orden y borran el fichero del socket | E2E: los tres caminos (cierre por `WM_DELETE_WINDOW`), salida 0 y socket ausente; `shutdown` por stdin 0,17 s, por CLI 0,21 s |

## Diseño

- `nautaz-runtime::daemon`: `spawn_listener` (hilo de accept + `cancel` en el listener) devuelve
  un `Receiver<SocketRequest>`; `answer_socket_request` ejecuta una petición en el hilo dueño del
  motor. `serve` usa ambos; la ventana también (`Viewer::drain_socket`, hasta 8 por frame).
- `transport::bind_socket_recovering_stale`: solo la ventana; `serve` sigue rechazando stale con
  `SOCKET_STALE` (sin cambio de contrato).
- `nautaz-cef::bootstrap`: enlaza el socket antes de iniciar CEF; un fallo nunca es fatal. Tras
  cerrar la ventana para el listener y borra el socket antes de `shutdown()` de CEF.
- La ventana pasa a usar `HostEngine` (antes llamaba al motor directo): cuotas F47 y
  `capabilities.display`/`artifacts`/`window` también en escritorio, como ya decía `host.rs`.

## TDD

Rojo verificado antes de implementar: `w1_window_socket_defaults_overrides_and_opt_out`
(`nautaz-interfaces`), `w2_listener_bridge_feeds_an_external_engine_loop` y
`w4_window_bind_recovers_a_stale_socket_but_never_a_live_one_or_a_file` (`nautaz-runtime`).

## Riesgos y límites

- La ventana atiende el socket desde su bucle de UI (~60 Hz). Si el compositor deja de pedir
  frames a una ventana oculta, las peticiones esperan (igual que stdin). Minimizada en este
  entorno (X11) sí responde.
- Un `process::exit` por timeout de cierre de CEF deja el fichero del socket; el siguiente
  arranque de la ventana lo recupera como stale.
- Investigación de `shutdown` por stdin que no cerraba (0.1.2): no reproducido con el binario
  instalado ni con el nuevo (1 y 3 espacios, páginas reales, grabación activa, ventana
  minimizada): siempre sale en 0,16–0,31 s.
