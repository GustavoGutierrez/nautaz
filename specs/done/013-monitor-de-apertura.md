# 013 — Monitor de apertura de la ventana de escritorio

> **Estado:** done — 2026-11-15 — Linux/X11 (GNOME/Mutter, 4 monitores en dos GPU, uno vertical): `--monitor`/`NAUTAZ_MONITOR`/preferencia guardada/cursor, selector «Abrir en monitor» en la barra, `capabilities.window.monitors`/`window.monitor`; 311 tests (`cargo test --locked`), `nautaz-desktop` 51; `e2e_s3_monitor.py` 70/0 (una primera corrida 68/2 por foco, ver Evidencia); regresiones `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34, `e2e_s3_memory.py --window` 41/0. Wayland y Windows/macOS: la opción se ignora con aviso.

## Problema y resultado esperado

Con varios monitores, la ventana de Nautaz se abría en el monitor donde estaba el cursor y se llevaba el foco: aparecía delante de la persona e interrumpía su trabajo cuando un agente la arrancaba. Se quiere elegir en qué monitor se abre (por flag, variable de entorno o desde la UI, persistido) sin robar el foco. Sin configuración, el comportamiento no cambia.

## Alcance y no-objetivos

- Alcance: selección del monitor al arrancar la ventana `desktop` en X11, precedencia, colocación centrada y acotada, no activación, fallback, selector en la barra con persistencia en `desktop.json`, hecho `capabilities.window`, hook de pruebas `ui.settings`.
- No-objetivos: Wayland (el compositor no permite a las aplicaciones posicionar ventanas; se ignora con aviso), Windows/macOS (compile-only, se ignora con aviso), recordar tamaño/posición exactos de la última sesión, seguir la ventana si se desconecta el monitor con ella abierta, comando de protocolo para moverla (no forma parte del protocolo; solo el hook `ui.settings` de stdin).

## Diseño

**Selector.** Nombres de conector RandR (`HDMI-1-0`, `eDP-1`; coincidencia exacta y, si no, sin distinguir mayúsculas), `primary` y `cursor`. Sin índices numéricos: RandR ordena los monitores de forma que cambia al conectar o desconectar uno, y un índice guardado elegiría otro monitor sin avisar. Validación: `[A-Za-z0-9._-]`, 1–64 caracteres.

**Precedencia.** `--monitor <sel>` (o `--monitor=<sel>`) > `NAUTAZ_MONITOR` (vacío = sin definir) > `monitor` guardado en `desktop.json` > por defecto (`cursor`: decide el gestor de ventanas, como antes). Un valor inválido de flag o variable termina con `INVALID_ARGUMENT` y código 2 antes de iniciar CEF; con `--service` (sin ventana) no se mira.

**Enumeración antes de crear la ventana.** `winit` no da `available_monitors()` antes de que eframe cree su bucle de eventos, así que `monitor_x11.rs` usa `x11rb` (conexión Rust pura, la misma versión 0.13.2 con `randr` que ya enlaza winit; `Cargo.lock` solo gana dos aristas, ningún paquete nuevo; `cargo deny` limpio): RandR 1.5 `GetMonitors` (lo mismo que `xrandr --listmonitors`) y `Xft.dpi` de `RESOURCE_MANAGER` para la escala (96 dpi = 1). Nunca se ejecuta `xrandr`.

**Geometría.** Tamaño interior 1400×900 (el de siempre, por escala), acotado al 85 % de cada lado del monitor y nunca por debajo de 720×480 salvo que el monitor sea menor; centrado en el monitor. 0,85² ≈ 0,72 del área queda bajo el umbral de auto-maximizado de Mutter (80 %), así que GNOME no la maximiza (en 1440×900 sale 1224×765; en el vertical 1200×1920, 1020×900). Se pasa por `ViewportBuilder::with_position`/`with_inner_size` en puntos (píxeles / escala). Mutter respeta la posición del programa (verificado en los 4 monitores, incluidos el vertical y los de la GPU NVIDIA); no hizo falta recolocar tras el primer frame.

**Sin robar el foco.** `ViewportBuilder::with_active(false)` no hace nada en X11 con winit 0.30 (no lo implementa). eframe crea la ventana oculta y la muestra tras el primer frame; en el creador de la app (ventana aún sin mapear) se pone `_NET_WM_USER_TIME = 0` (EWMH: «no activar al mapear») en la ventana cliente, obtenida con `raw-window-handle`. Solo se hace cuando hay un monitor configurado; sin configuración el comportamiento es el anterior.

**Fallback.** Monitor no conectado, `primary` sin primario, RandR no disponible o sin X: se abre donde decide el gestor (cursor) y se escribe un aviso en stderr (`nautaz desktop: warning: monitor "HDMI-9-9" not found (connected: …)`), nunca un error. En Wayland o fuera de X11, aviso «ignored». `NAUTAZ_LOG=info` añade la línea de colocación elegida.

**UI.** En la barra Abisal, a la izquierda del control de tema: botón con el estilo de los segmentos de idioma, «Abrir en monitor: <nombre>»; abre un menú con «Donde está el cursor» y cada monitor (`HDMI-1-0 · 1200×1920`, `· principal` en el primario); un guardado que no está conectado aparece como «<nombre> (no conectado)». Elegir guarda en `desktop.json` (aplica al próximo arranque, lo dice el tooltip) y, si es un monitor conectado, mueve la ventana ya (`ViewportCommand::Maximized(false)`, `InnerSize`, `OuterPosition`). Si este arranque lo fija `--monitor`/`NAUTAZ_MONITOR`, el tooltip lo dice. Solo aparece en X11 con monitores detectados. Textos ES/EN en `i18n.rs` (match exhaustivo).

**Lanzador `.desktop`.** Sigue con `Exec=nautaz`; la preferencia guardada se aplica ahí.

## Requisitos

| ID | Requisito |
| --- | --- |
| MO1 | `--monitor <nombre|primary|cursor>` y `NAUTAZ_MONITOR` eligen el monitor; flag > env > guardado > cursor. |
| MO2 | Valores inválidos: código 2 + `INVALID_ARGUMENT` antes de iniciar CEF. |
| MO3 | La ventana queda dentro del monitor elegido (área cliente y marco), centrada, sin maximizar, respetando el mínimo 720×480. |
| MO4 | Abrir en un monitor configurado no cambia la ventana activa (`_NET_ACTIVE_WINDOW`). |
| MO5 | Monitor ausente → cursor + aviso en stderr; Wayland → ignorado con aviso. |
| MO6 | Selector «Abrir en monitor» en la barra, persistido en `desktop.json` (`monitor`, omitido si es `cursor` para no cambiar ficheros previos); ES/EN. |
| MO7 | `capabilities.window.monitors` (`name`, `x`, `y`, `width`, `height`, `primary`) y `capabilities.window.monitor` (`requested`, `source` `flag|env|saved|cursor`, `saved`, `placed`, `placement`, `fallback`, `backend`, `detectError`, `focus` `notActivated|windowManager`). |
| MO8 | Sin configuración, comportamiento previo (posición y foco los decide el gestor). |

## Contrato

`capabilities.window` (solo la ventana `desktop`) añade:

```json
"monitors": [{"name":"DP-1","x":1920,"y":638,"width":1920,"height":1080,"primary":true}, …],
"monitor": {"requested":"HDMI-1-0","source":"flag","saved":"cursor","placed":"HDMI-1-0",
            "placement":{"x":3930,"y":510,"width":1020,"height":900},"fallback":null,
            "backend":"x11","detectError":null,"focus":"notActivated"}
```

`monitors` es la lista detectada al arrancar. `saved` se actualiza al elegir en la UI. `desktop.json`: `{"version":1,"theme":…,"locale":…,"monitor":"HDMI-1-0"}`; un valor inválido solo reinicia ese campo con aviso. Hook stdin de pruebas (no protocolo): `ui.settings` con `"monitor"` y `"moveNow":true`, responde `monitor` y `movedTo`.

## TDD

Lógica pura en `crates/nautaz-desktop/src/monitor.rs`, `settings.rs`, `monitor_ui.rs` y `nautaz-runtime/src/host.rs` (`merge_fact`). Rojo verificado: los tests de `settings` y `host` no compilaban antes de existir `monitor`/`set_monitor`/`merge_fact`; los de `monitor.rs` se escribieron junto al módulo y se comprobó que fallan (4 de 11) con una implementación mutada (geometría sin acotar, sin coincidencia sin mayúsculas) antes de restaurarla.

- `spec013_selector_accepts_names_primary_and_cursor`, `spec013_flag_parsing`, `spec013_precedence_flag_env_saved_cursor`.
- `spec013_choose_by_name_primary_and_case`, `spec013_missing_monitor_falls_back_to_cursor_with_reason`, `spec013_wayland_ignores_the_option_with_a_warning`, `spec013_backend_detection`.
- `spec013_geometry_is_centered_and_inside_each_monitor` (los 4 monitores reales), `spec013_geometry_respects_minimum_and_tiny_monitors`, `spec013_scale_from_xft_dpi`, `spec013_launch_facts_report_choice_source_and_fallback`.
- `spec013_monitor_preference_round_trips_and_is_omitted_for_cursor`, `spec013_bad_monitor_value_resets_only_that_field`, `spec013_prefs_persist_the_monitor_choice`.
- `spec013_labels_show_name_resolution_and_primary_mark`, `spec013_tooltip_says_next_launch_and_names_an_override`.

## Evidencia (Linux X11, GNOME/Mutter, 2026-11-15, binario debug `desktop,recording`)

Monitores (`xrandr --listmonitors`): `DP-1` 1920×1080+1920+638 (primario), `eDP-1` 1920×1080+0+1079 (Intel), `DP-1-0` 1440×900+480+179 y `HDMI-1-0` 1200×1920+3840+0 vertical (NVIDIA).

`examples/e2e_s3_monitor.py` (python-xlib, independiente de Nautaz; socket en `/tmp/claude-1000/`):

| Monitor | Área cliente | Marco (`_NET_FRAME_EXTENTS`) | Dentro | Maximizada | Foco |
| --- | --- | --- | --- | --- | --- |
| DP-1 | 1400×900+2180+765 | 1400×937+2180+728 | sí | no | sin cambio |
| eDP-1 | 1400×900+260+1206 | 1400×937+260+1169 | sí | no | sin cambio (2.ª corrida) |
| DP-1-0 | 1224×765+588+283 | 1224×802+588+246 | sí | no | sin cambio |
| HDMI-1-0 | 1020×900+3930+547 | 1020×937+3930+510 | sí | no | sin cambio |

Además: lista de monitores = RandR; `NAUTAZ_MONITOR` (`source:"env"`), preferencia guardada (`saved`), flag sobre env y guardado, `primary` → DP-1; nombre desconectado → `placed:null`, `fallback` y aviso en stderr; flag/env inválidos → código 2 en < 5 s; `ui.settings` `monitor`+`moveNow` mueve la ventana de DP-1 a HDMI-1-0, lo guarda y actualiza `capabilities`; `cursor` borra la clave. Resultado: 70 PASS / 0 FAIL. La primera corrida dio 68/2: en `env` la ventana activa cambió a otra que no era Nautaz (actividad de la persona usando la máquina) y en `eDP-1` Nautaz quedó activa una vez; una sonda de foco aparte (5 aperturas en eDP-1/DP-1/HDMI-1-0, `_NET_WM_USER_TIME=[0]` presente, `_NET_ACTIVE_WINDOW` muestreado 8 veces en 2 s) no la reprodujo y la segunda corrida completa pasó 70/0. Se documenta como posible interacción manual, no confirmada.

Regresiones: `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34, `e2e_s3_memory.py --window` 41/0. Captura de la barra revisada en ES/oscuro y EN/claro (1400 px) y a 1020 px de ancho: el selector cabe junto al tema y el idioma.

## Riesgos y límites

- Solo X11. En Wayland (sesión GNOME por defecto en muchas distribuciones) la opción se ignora: el compositor elige. XWayland no se fuerza.
- La escala sale de `Xft.dpi` (global en X11); monitores con escalas distintas no existen en X11 puro.
- `monitors` es la foto del arranque; conectar o desconectar después no la actualiza.
- `_NET_WM_USER_TIME=0` depende del gestor: Mutter lo respeta; otros gestores pueden activar igualmente. Si el lanzador pasa un `DESKTOP_STARTUP_ID` (clic en el `.desktop`), el gestor puede activarla, que es lo esperado cuando la abre la persona.
- El menú no se probó con clics reales (moverían el ratón de la persona); el camino que usa es el mismo que el hook `ui.settings` probado.
- Sin configuración (`--with-default`, opt-in en el E2E porque puede llevarse el foco) no se ejecutó en esta sesión; el código no toca posición ni foco en ese caso (`placed:null`, `focus:"windowManager"`, cubierto por tests).
