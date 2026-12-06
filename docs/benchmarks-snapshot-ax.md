# Benchmark: modos de snapshot, `delta` y `find` (spec 024)

Medido el 2026-12-06 en Linux con CEF 154 real, binario de depuración
(`cargo build --locked --features cef-engine,recording`), *headless* nativo, viewport
1280×800. Script: `bench/snapshot_modes.py` (5 corridas, mediana). Datos en bruto:
`bench/results/2026-12-06-snapshot-ax/snapshot_modes.json`.

```bash
export LD_LIBRARY_PATH=$PWD/target/debug
env -u DISPLAY -u WAYLAND_DISPLAY python3 bench/snapshot_modes.py $PWD/target/debug/nautaz --runs 5
```

- **Bytes**: JSON compacto del `result` del daemon. **MCP**: la vista compacta de `observe`
  (spec 021) de la misma llamada.
- **Tokens**: `tiktoken` `o200k_base` (`bench/tokenizers.py`). Es un *proxy*, no el tokenizador
  de Claude; sirve para comparar modos entre sí.
- Todas las llamadas con `limit:500` (sin truncar). `delta` = `mode:"ax", interactiveOnly:true,
  delta:true, since` tras un clic que muestra un aviso (`role=alert`) y desplaza lo que hay debajo.
  `find` = `{role:"button", name:<uno>}`.

## Resultados

| Página (nodos dom / ax / ax interactivos) | Modo | Bytes | Tokens | MCP bytes | MCP tokens | ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Catálogo de 60 artículos (195 / 258 / 130) | `dom` | 42 459 | 14 350 | 18 111 | 6 502 | 20,5 |
| | `ax` | 42 622 | 14 315 | 18 290 | 6 516 | 60,5 |
| | `ax` + `interactiveOnly` | 27 194 | 9 128 | 11 012 | 3 957 | 55,2 |
| | `delta` | 1 028 | 437 | 1 047 | 441 | 51,1 |
| | `find` | 223 | 72 | 202 | 64 | 10,4 |
| Formulario de 80 campos (88 / 89 / 85) | `dom` | 17 199 | 5 601 | 8 986 | 3 012 | 19,2 |
| | `ax` | 17 277 | 5 632 | 9 059 | 3 043 | 50,9 |
| | `ax` + `interactiveOnly` | 16 282 | 5 318 | 8 622 | 2 895 | 52,8 |
| | `delta` | 794 | 317 | 813 | 321 | 56,3 |
| | `find` | 225 | 70 | 204 | 62 | 10,5 |
| Artículo largo (143 / 143 / 65) | `dom` | 43 474 | 12 873 | 18 371 | 5 805 | 20,7 |
| | `ax` | 43 270 | 12 847 | 18 401 | 5 836 | 51,5 |
| | `ax` + `interactiveOnly` | 13 772 | 4 695 | 5 731 | 2 103 | 40,7 |
| | `delta` | 640 | 251 | 659 | 255 | 51,4 |
| | `find` | 226 | 70 | 187 | 57 | 10,3 |
| SPA con lista virtual de 10 000 filas (54 / 54 / 26) | `dom` | 12 667 | 4 195 | 4 903 | 1 747 | 20,6 |
| | `ax` | 12 798 | 4 204 | 5 151 | 1 822 | 32,1 |
| | `ax` + `interactiveOnly` | 6 044 | 1 969 | 2 255 | 808 | 39,0 |
| | `delta` | 381 | 140 | 400 | 144 | 45,5 |
| | `find` | 220 | 71 | 181 | 58 | 10,3 |

Latencia con `limit:100` en el catálogo (7 corridas): `dom` 20,3 ms, `ax` 46,1 ms.

## Hipótesis de D8

| Hipótesis | Resultado |
| --- | --- |
| `interactiveOnly` ≤ 50 % del compacto DOM | Parcial (tokens MCP de `ax`+`interactiveOnly` frente al DOM compacto): artículo 36 % y SPA 46 % sí; catálogo 61 % y formulario 96 % no (casi todo es interactivo). |
| `find` ≤ 5 % del snapshot completo | Sí: 0,5–1,7 % del `dom` completo; 1–4 % del DOM compacto MCP. |
| `delta` tras un cambio pequeño ≤ 10 % | Sí: 2,4–6,1 % del `ax` `interactiveOnly` completo, gracias a `moved` (ver abajo). |
| `ax` ≤ 2× la latencia de `dom` con 100 nodos | Casi: 2,3× (46 ms frente a 20 ms, binario de depuración). Con 258 nodos, 3×. |

Notas:

- `ax` sin filtro cuesta lo mismo que `dom` en bytes: el ahorro llega con `interactiveOnly`,
  `scopeRef`, `delta` y `find`. Su ventaja es la calidad (rol y nombre accesibles reales,
  `states`, `aria-hidden` y `role=presentation` respetados, shadow cerrado incluido).
- `delta` sin `moved`: en la primera medición cada nodo desplazado por el aviso aparecía en
  `changed` con su `rect` nuevo (124 entradas, 8 018 B en el catálogo, el 30 % del completo).
  Los cambios solo de posición se listan ahora como refs en `moved` (1 028 B).
- El aviso (`role=alert`) no aparece en `added` con `interactiveOnly` porque no es interactivo;
  sin el filtro sí aparece.
- El coste de `ax` es el mapeo AX → ref (DevTools en tubería + un probe), lineal en los nodos
  de la página devuelta; `find` en modo DOM no usa DevTools.

## Spec 030: latencia, filas de acción y orden (2026-12-06)

Mismo script, ampliado: `dom-100`/`ax-100` (`limit:100`), `engineMedianMs` (el `duration_ms`
que el propio daemon mide al ejecutar la orden, sin el *tick* de sondeo del socket que redondea
la latencia de pared de una orden rápida a ~10/20 ms) y `order` (P6). 15 corridas, mediana,
*headless*, máquina con carga media 5–8. «Antes» = binario de depuración de `develop` a7b75ad;
«después» = esta rama, depuración y release (`cargo build --release --locked --features
cef-engine,recording`). Datos en bruto: `bench/results/2026-12-06-snapshot-ax-030/`
(`before-debug.json`, `after-debug.json`, `after-release.json`).

```bash
export LD_LIBRARY_PATH=$PWD/target/release
env -u DISPLAY -u WAYLAND_DISPLAY python3 bench/snapshot_modes.py $PWD/target/release/nautaz --runs 15
```

### R1: latencia de `ax` frente a `dom`

Perfil (traza `ax timings` con `NAUTAZ_LOG=nautaz_cef=debug`, catálogo, `limit:100`, depuración):
antes ~42 ms dentro del motor: `Accessibility.getFullAXTree` ~20 ms (de ellos ~8 ms en
convertir ~300 KB de JSON a `Value`), cierre (`releaseObjectGroup` + `Accessibility.disable`
en serie) 5,8 ms, búsqueda del host de Canopy 2,2 ms, `DOM.resolveNode` 3–4 ms,
`Runtime.callFunctionOn` (uno por nodo) 4–6 ms y el probe de mapeo 6–9 ms. Cambios: el árbol se
deserializa a estructuras tipadas (`parse_ax_tree_bytes`) en vez de `Value`; el árbol y la
búsqueda de Canopy van en una sola tubería; todos los elementos del documento principal se
aparcan con un único `Runtime.callFunctionOn`; el probe ya no recalcula nombre ni rol (vienen
del árbol AX); el cierre se envía sin esperar respuesta. Después: árbol 8 ms, *parse* 5 ms,
`callFunctionOn` 2,9 ms, cierre 1,5 ms, Canopy 0.

Mediana en ms (motor / pared):

| Página | Build | `dom-100` | `ax-100` | `ax-100`/`dom-100` | `dom` | `ax` | `ax`/`dom` |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Catálogo | antes, depuración | 12,5 / 20,5 | 45,1 / 51,6 | 3,6× / 2,5× | 17,9 / 28,3 | 61,0 / 69,1 | 3,4× / 2,4× |
| | después, depuración | 14,2 / 20,7 | 28,1 / 35,7 | 2,0× / 1,7× | 19,7 / 28,1 | 40,5 / 49,5 | 2,1× / 1,8× |
| | después, release | 11,6 / 18,5 | 19,6 / 24,5 | 1,7× / 1,3× | 12,3 / 20,2 | 25,8 / 33,1 | 2,1× / 1,6× |
| Formulario | antes, depuración | 14,2 / 20,1 | 42,5 / 50,3 | 3,0× / 2,5× | 14,5 / 21,0 | 42,8 / 51,8 | 3,0× / 2,5× |
| | después, depuración | 14,3 / 20,3 | 28,2 / 35,3 | 2,0× / 1,7× | 14,7 / 20,6 | 30,8 / 37,9 | 2,1× / 1,8× |
| | después, release | 11,6 / 20,2 | 22,3 / 27,3 | 1,9× / 1,4× | 11,8 / 20,4 | 20,8 / 30,3 | 1,8× / 1,5× |
| Artículo | antes, depuración | 12,3 / 20,1 | 44,8 / 54,1 | 3,6× / 2,7× | 13,3 / 20,8 | 48,8 / 55,6 | 3,7× / 2,7× |
| | después, depuración | 13,3 / 21,6 | 29,0 / 39,5 | 2,2× / 1,8× | 14,5 / 20,8 | 33,8 / 41,5 | 2,3× / 2,0× |
| | después, release | 7,7 / 12,3 | 19,2 / 22,2 | 2,5× / 1,8× | 9,1 / 15,1 | 22,7 / 30,0 | 2,5× / 2,0× |
| SPA | antes, depuración | 9,0 / 15,0 | 26,1 / 33,1 | 2,9× / 2,2× | 6,8 / 15,0 | 26,5 / 33,3 | 3,9× / 2,2× |
| | después, depuración | 7,5 / 11,5 | 19,4 / 27,2 | 2,6× / 2,4× | 8,4 / 14,5 | 20,1 / 26,8 | 2,4× / 1,8× |
| | después, release | 4,9 / 10,2 | 14,2 / 21,0 | 2,9× / 2,1× | 7,0 / 10,6 | 13,4 / 20,5 | 1,9× / 1,9× |

`ax` baja un 25–35 % en depuración (catálogo `ax-100` 45 → 28 ms de motor). La meta ≤ 2× se
cumple en pared en catálogo, formulario y artículo, y en motor en catálogo y formulario; no en
las páginas pequeñas (SPA, artículo en release), donde `dom` tarda 5–9 ms y `ax` conserva un
coste fijo de ~10 ms: el árbol (5–8 ms) más la ida y vuelta del probe de mapeo. Quitar esa ida
y vuelta (aparcar y mapear en una sola evaluación) queda para la spec 036.

### R2: `interactiveOnly` como filas de acción

En la vista compacta MCP, con `interactiveOnly:true` cada nodo es una fila de acción (`ref`,
`role`, `name`, `states`, `value` y marcas no por defecto; sin `depth`, `rect` ni el
`editable:true` que ya implica un rol de texto). La respuesta del daemon no cambia. Tokens MCP
de `ax`+`interactiveOnly` frente al DOM compacto:

| Página | Antes | Después |
| --- | ---: | ---: |
| Catálogo | 61 % | 31 % |
| Formulario | 96 % | 45 % |
| Artículo | 36 % | 20 % |
| SPA | 46 % | 26 % |

Meta ≤ 60 % cumplida en las cuatro. Además las opciones de un `<select>` nativo (que viven en
el desplegable del agente de usuario y se eligen con `select` sobre el combobox) salen de
`interactiveOnly` (catálogo 130 → 128 nodos). E2E: en una página con 12 controles (texto,
búsqueda, número, área, casilla, radio, `select`, botones, enlace, `role=button`, `role=tab` y
un botón fuera de la vista), cada fila se acciona por su ref y todos los manejadores se
disparan.

### P6: orden por documento o por caja

`order` compara el orden de documento de los nodos `ax`+`interactiveOnly` con el orden de
pintado/caja (arriba-abajo, luego izquierda-derecha, como browser-use):

| Página | Nodos | Pares invertidos |
| --- | ---: | ---: |
| Catálogo | 128 | 0,75 % |
| Formulario | 85 | 0,03 % |
| Artículo | 65 | 0 % |
| SPA | 26 | 0 % |

(En el catálogo 122 nodos cambian de índice porque el desplazamiento de unos pocos corre a los
demás, pero solo el 0,75 % de los pares se invierte.) Los bytes no dependen del orden.
Decisión: orden de documento, que es el de lectura de las tecnologías de asistencia y el mismo
de `dom`.

## Spec 036: coste fijo, OOPIF y tabla para decidir el modo por defecto (2026-12-06)

Mismo script, ampliado con `crossOriginFrames` (R5: una página con 1 y con 4 iframes de otro
sitio, `localhost` frente a `127.0.0.1`, cada uno un OOPIF con cinco controles). 15 corridas,
mediana, *headless*, carga media 3–6. «Antes» = `develop` df232fd; «después» = esta rama.
Depuración y release (`cargo build [--release] --locked --features cef-engine,recording`).
Datos en bruto: `bench/results/2026-12-06-snapshot-ax-036/` (`before-debug.json`,
`after-debug.json`, `before-release.json`, `after-release.json`; la primera línea es el aviso
de sesión del script, el JSON empieza en `{`).

### R2: aparcar y mapear en una sola evaluación

Antes, tras `DOM.resolveNode`, un `Runtime.callFunctionOn` aparcaba los elementos en `window`
y un segundo probe por `execute_java_script` + canal `console.log` los mapeaba. Ahora el probe
de siempre (misma plantilla, registro de refs de la 007, suelo de refs y redacción) es el cuerpo
de ese único `Runtime.callFunctionOn`: los elementos van como argumentos y la carga vuelve por
valor (`returnByValue`). Si esa llamada falla, se aparcan uno a uno y se usa el probe por
consola como antes (no se pierde ningún nodo). La resolución de un `scopeRef` también pasa de
probe + `Runtime.evaluate` a un solo `Runtime.evaluate`.

Mediana en ms, `limit:500` (motor / pared) y razón `ax`/`dom`:

| Página | Build | `dom` antes | `ax` antes | razón antes | `dom` después | `ax` después | razón después |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| SPA | release | 5,2 / 10,1 | 11,6 / 20,3 | 2,2× / 2,0× | 5,2 / 10,2 | 9,3 / 10,2 | **1,8× / 1,0×** |
| | depuración | 6,5 / 10,7 | 18,7 / 24,0 | 2,9× / 2,2× | 6,5 / 10,2 | 13,8 / 20,4 | 2,1× / 2,0× |
| Artículo | release | 7,6 / 10,5 | 19,6 / 28,7 | 2,6× / 2,7× | 7,6 / 16,6 | 17,3 / 20,2 | 2,3× / 1,2× |
| | depuración | 12,0 / 20,9 | 30,1 / 40,4 | 2,5× / 1,9× | 13,8 / 21,2 | 29,4 / 41,0 | 2,1× / 1,9× |
| Catálogo | release | 10,0 / 20,1 | 23,5 / 31,7 | 2,4× / 1,6× | 10,3 / 20,2 | 20,9 / 30,6 | 2,0× / 1,5× |
| | depuración | 14,8 / 20,4 | 35,0 / 40,7 | 2,4× / 2,0× | 14,7 / 20,5 | 33,3 / 40,8 | 2,3× / 2,0× |
| Formulario | release | 11,6 / 20,1 | 18,5 / 21,5 | 1,6× / 1,1× | 11,5 / 20,3 | 15,9 / 20,5 | 1,4× / 1,0× |
| | depuración | 13,9 / 20,3 | 22,8 / 30,1 | 1,6× / 1,5× | 13,7 / 20,3 | 24,3 / 30,6 | 1,8× / 1,5× |

(La latencia de pared redondea al *tick* de sondeo del socket, ~10 ms; las diferencias de
±1–2 ms en depuración son ruido de una máquina con carga.)

Perfil del artículo después (release, traza `ax timings`, 15 corridas): árbol AX 6,8 ms,
*parse* 0,5, `DOM.resolveNode` 2,3, la llamada de mapeo 6,8 ms (2,4 fijos —ida y vuelta,
compilación y argumentos— medidos con un cuerpo vacío, y 4,4 del trabajo por nodo, el mismo JS
que hace el probe DOM) y cierre 0,5. Ya no hay ida y vuelta por consola (`mapProbe` no aparece).
Lo que queda por encima de 2× en el artículo es `Accessibility.getFullAXTree` de Chromium
(143 nodos con párrafos largos) más `DOM.resolveNode`, ninguno evitable sin perder el mapeo a
las refs de la 007. Hipótesis descartada: dejar `Accessibility` habilitado entre llamadas (sin
`Accessibility.disable` en el cierre) no abarata el árbol (6,7–6,8 ms igual), así que el cierre
sigue apagándolo.

Resultado: `ax` ≤ 2× `dom` en tiempo de motor en release en la SPA (1,8×), el formulario (1,4×)
y el catálogo (2,0×); el artículo queda en 2,3× (2,1× en depuración) y la SPA en depuración en
2,1×. En pared, ≤ 2× en todas las páginas y builds.

### R5: coste de `crossOriginFrames` en `ax`

Mediana en ms (motor / pared). `dom-frames` = `dom` con `crossOriginFrames:true`; `ax-frames`
= `ax` con `crossOriginFrames:true`; `ax` = sin frames, como referencia.

| Iframes | Build | `ax` (sin frames) | `dom-frames` | `ax-frames` antes | `ax-frames` después |
| --- | --- | ---: | ---: | ---: | ---: |
| 1 | release | 9,9 / 13,9 | 16,0 / 19,3 | 33,1 / 40,0 | 36,2 / 41,8 |
| | depuración | 15,2 / 20,0 | 15,1 / 18,0 | 32,8 / 40,7 | 44,2 / 48,2 |
| 4 | release | 19,0 / 23,8 | 19,2 / 25,0 | 120,2 / 126,5 | 105,4 / 112,2 |
| | depuración | 23,1 / 30,3 | 15,1 / 20,4 | 106,9 / 111,5 | 106,6 / 110,6 |

Cada OOPIF leído por su propia sesión cuesta ~20–25 ms (release y depuración por igual:
`Target.attachToTarget`, la resolución del `<iframe>` anfitrión, `DOM.describeNode`, el árbol,
`DOM.resolveNode`, el mapeo y `Target.detachFromTarget`, cada uno con ida y vuelta al renderer
del iframe), frente a 2–3 ms del relleno DOM; es lineal en el número de iframes. Los 5 nodos de
cada iframe salen de su árbol AX (`axFrameNodes` 5 y 20, ningún relleno `dom-js`). Bytes: 2 957
frente a 3 140 (1 iframe) y 8 336 frente a 8 456 (4); tokens MCP compactos 599 frente a 608 y
1 653 frente a 1 641: el coste es solo de latencia. Con `crossOriginFrames` en páginas con
muchos iframes conviene `scopeRef` sobre el iframe que interesa (spec 036 R4) o `find`.

### Tabla para decidir el modo por defecto (R1, pendiente del usuario)

Release, después, mediana de 15 corridas. Bytes y tokens del resultado del daemon; «MCP» =
tokens de la vista compacta de `observe` (lo que lee el modelo); latencia motor / pared en ms.

| Página (nodos dom / ax / ax interactivos) | Modo | Bytes | Tokens | Tokens MCP | ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Catálogo (195 / 258 / 128) | `dom` | 42 460 | 14 350 | 6 502 | 10,3 / 20,2 |
| | `ax` | 42 622 | 14 315 | 6 516 | 20,9 / 30,6 |
| | `ax` + `interactiveOnly` | 26 773 | 8 991 | 2 032 (31 %) | 15,6 / 20,1 |
| Formulario (88 / 89 / 85) | `dom` | 17 199 | 5 601 | 3 012 | 11,5 / 20,3 |
| | `ax` | 17 278 | 5 632 | 3 043 | 15,9 / 20,5 |
| | `ax` + `interactiveOnly` | 16 306 | 5 323 | 1 349 (45 %) | 15,8 / 22,0 |
| Artículo (143 / 143 / 65) | `dom` | 43 475 | 12 873 | 5 805 | 7,6 / 16,6 |
| | `ax` | 43 271 | 12 847 | 5 836 | 17,3 / 20,2 |
| | `ax` + `interactiveOnly` | 13 796 | 4 700 | 1 146 (20 %) | 14,1 / 20,2 |
| SPA (54 / 54 / 26) | `dom` | 12 668 | 4 195 | 1 747 | 5,2 / 10,2 |
| | `ax` | 12 799 | 4 204 | 1 822 | 9,3 / 10,2 |
| | `ax` + `interactiveOnly` | 6 068 | 1 974 | 449 (26 %) | 7,5 / 10,4 |

(Porcentaje = tokens MCP frente a los del `dom` compacto.) Lectura: `ax` completo pesa lo mismo
que `dom` en bytes y tokens; cuesta 1,4–2,3× de motor en release (1,0–1,5× en pared) y aporta
rol/nombre accesibles reales, `states`, shadow cerrado y el árbol AX de los iframes
cross-origin. El ahorro llega con `ax` + `interactiveOnly` (20–45 % de los tokens del `dom`
compacto, con latencia de pared igual a `dom`). Cambiar el modo por defecto cambiaría el
`derivation` del resultado y el conjunto y el orden de nodos para quien no pase `mode`: es
decisión del usuario (R1 de la spec 036, 2026-12-06): `dom` sigue por defecto; para ver qué se puede accionar, `ax` + `interactiveOnly`.
