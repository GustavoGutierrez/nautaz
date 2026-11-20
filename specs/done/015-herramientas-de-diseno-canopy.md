# 015 — Herramientas de diseño Canopy y modal «Acerca de»

> **Estado:** done — 2026-11-15 — comando `canopy` (20 acciones) con runtime en la página aislado en un shadow root cerrado, estado en el host, exclusiones probadas y modal «Acerca de»; 365 tests (`cargo test --locked`) + 111 `nautaz-desktop`, `e2e_s3_canopy.py` 60/0 headless, 17/0 sitios reales y 14/0 ventana; regresiones en verde; [capturas](../../docs/screenshots/) `canopy-*`/`about-*`.

## Problema y resultado esperado

Un agente que revisa una interfaz necesita las mismas herramientas que una persona con
**Canopy Ruler** (extensión de Chrome del mismo autor, MIT): inspeccionar un elemento, medir
distancias, ver el color pintado de verdad, saber qué fuente se renderizó, buscar elementos,
superponer rejillas y reglas, ver el «rayos X» del layout y anotar la página para explicar o
grabar un recorrido. Nautaz ejecuta Chromium por CEF en OSR: no carga extensiones, y la
extensión además tenía defectos (ver «Diferencias»).

Resultado: un comando de protocolo `canopy` por espacio, con respuestas JSON compactas, y un
runtime inyectado que dibuja superposiciones visibles en `screenshot`/`record`/evidencia pero
invisibles para `snapshot`/`text`/`html`/`meta`/`wait`/refs y para el hit-test de los clics.
El estado vive en el host (sobrevive a la navegación si se pide). La ventana muestra las capas
activas por panel, permite activarlas desde el menú «…» y añade un modal «Acerca de» con
Nautaz y Canopy Ruler.

## Alcance

1. Runtime Canopy en la página (`crates/nautaz-cef/src/canopy_runtime.js`).
2. Comando `canopy` con validación pura (`nautaz-protocol/src/canopy.rs`) y matemática pura
   (`canopy_math.rs`): medición, color/contraste, breakpoints, paleta, tecnologías.
3. Superficies: CLI, MCP (`act`/`inspect`), pasos de `plan`, evidencia, `activity`,
   `capabilities.canopy`; `screenshot` `hideOverlays`.
4. Ventana: indicador por panel, sección Canopy del menú «…» (`source:"ui"`), modal «Acerca de».
5. Skill para agentes (`skills/nautaz-browser`).

## Fuera de alcance

- Cargar extensiones de Chrome en CEF.
- Frames de otro origen: las refs `f<n>:r<m>` dan `UNSUPPORTED_FRAME` (los iframes del mismo
  origen sí se inspeccionan, buscan y dibujan).
- Shadow roots cerrados de la página (como el resto de probes).
- Barra flotante o panel lateral propio de Canopy y selector de idioma propio: la ventana usa
  el i18n de Nautaz; las personas siguen en modo observación (ratón y teclado no llegan a la
  página).
- El cuentagotas nativo (`EyeDropper` necesita un gesto del usuario): lo sustituye `color`,
  que lee el píxel del frame OSR.

## Dependencias y supuestos

- Probes por `execute_java_script` + canal `console.log` con nonce (`PROBE_TEMPLATE`),
  registro de refs `__nautazRefRegistryV2` (spec 007), DevTools por `BrowserHost`.
- `execute_java_script` corre en el mundo principal y no lo bloquea la CSP de la página; lo que
  el runtime crea sí está sujeto a CSP/Trusted Types, por eso no usa `innerHTML`, `<style>` en
  línea ni `eval`.

## Requisitos funcionales

| ID | Requisito |
| --- | --- |
| R01 | Runtime idempotente (`window.__nautazCanopy`, versionado): todo dentro de UN host `<nautaz-canopy>` con shadow root **cerrado** colgado de `<html>`, creado solo con APIs DOM; estilos por CSSOM (`style.setProperty`), `pointer-events:none`, z-index máximo. Nunca modifica elementos de la página (sin `data-*`; elementos por `WeakRef`). |
| R02 | Capas: `grid`, `pageRulers`, `xray`, `breakpoints` (herramientas) y `rulers`, `drawings`, `marks` (contenido). Coexisten; `disable` oculta sin borrar; `reset` borra. Escuchas de scroll/resize solo mientras alguna capa las necesita. |
| R03 | Coordenadas de documento para el contenido anclado al documento (sigue al scroll sin ampliar el área desplazable) y de viewport para lo anclado al viewport; formas ligadas a un elemento (`ref`/`selector`) se recolocan al hacer scroll o cambiar el tamaño. |
| R04 | Estado por espacio en el host (`CanopyState`): tras una navegación vuelven las capas de herramientas y lo marcado `persist:true`; lo demás (y lo ligado a una `ref`) se descarta. Se re-renderiza al terminar la carga (`Engine::tick`) y cada probe lleva la escena por si el documento perdió el runtime. |
| R05 | `inspect`: etiqueta, selector único robusto, ref, rect (viewport y documento), margin/padding/border/contenido, estilos clave, colores (hex/rgb/hsl), fondo efectivo y contraste WCAG 2.2 (AA/AAA según tamaño), padre e hijos (acotado); `highlight` dibuja el modelo de caja. |
| R06 | `measure {from,to}` (refs, selectores o puntos): huecos por eje, bordes, centros, solapamiento, relación e insets; `draw` dibuja las cotas. |
| R07 | `ruler` (`verb` add/list/remove/clear, `anchor`), `pageRulers` (`on`). |
| R08 | `color`: el píxel REAL del frame OSR del host (DPR y scroll tenidos en cuenta), ocultando las superposiciones para ese frame salvo `includeOverlays`; más colores CSS y contraste. |
| R09 | `font`: pila declarada, métricas calculadas y la fuente realmente renderizada por DevTools `CSS.getPlatformFontsForNode`; si DevTools no responde, `rendered:null` + motivo; URL del archivo por `@font-face` legible o `preload`. |
| R10 | `xray` (`on`, `maxElements`): un solo `<canvas>` de contornos, resumen acotado (recuento por etiqueta, desbordes, elementos fuera del ancho del documento, tamaño cero con hijos). |
| R11 | `find` (`selector`/`text`/`role`+`name`, `limit`, `frames`, `highlight` con insignias numeradas), resultado acotado con `truncated`. |
| R12 | `grid` configurable (`size`, `color`, `columns`, `gutter`, `maxWidth`, `margin`); `cssGrid` (pistas calculadas de un contenedor grid). |
| R13 | `breakpoints` (media queries de hojas legibles, rango actual, hojas no legibles contadas; `draw`), `viewport` (viewport, DPR, documento, orientación, preferencias, breakpoint actual), `page` (tecnologías heurísticas con categorías en inglés y paleta por área pintada; remite a `meta` para SEO). |
| R14 | `draw` (`rect`, `ellipse`, `line`, `arrow`, `text`, `marker`, `highlight`; `list`/`remove`/`undo`/`clear`; color, grosor, relleno, opacidad, etiqueta, paso; `anchor`; `persist`), `highlight` (elemento con etiqueta/número de paso) y `laser` (puntero transitorio). Límites: 200 formas, 50 reglas. |
| R15 | Visibilidad: en `screenshot`, `record` y frames de evidencia; `screenshot` `hideOverlays:true` captura sin ellas. Excluidas de `snapshot`, `text`, `html`, `meta`, coincidencias de `wait` texto/selector, refs y hit-test de `click`; insertar el host no cuenta como mutación para las refs estrictas (`revision`). |
| R16 | Lease: las acciones que cambian la superposición exigen el lease activo; las lecturas no. MCP: lecturas por `inspect`, cambios por `act` (un error de herramienta es `-32602`). Pasos de `plan` planos (`op:"canopy"`, subacción `verb`). Evidencia: los cambios se registran con `effects` y se reejecutan; las lecturas no. `activity` registra `canopy` sin parámetros. `capabilities.canopy`. |
| R17 | Ventana: chip por panel con las capas activas (texto + glifo, nombre accesible), sección Canopy del menú «…» por el mismo camino de comandos con `source:"ui"` (los errores de lease se muestran), sin dock ni panel propio. |
| R18 | Modal «Acerca de» desde el pie de Preferencias: icono y nombre de Nautaz Browser, descriptor, versión de Nautaz; sección Canopy Ruler con su logo, lema en el idioma activo, autor, licencia MIT y botón «Instalar en Chrome»/«Install in Chrome» que abre la Chrome Web Store en el navegador del sistema (`xdg-open`, URL fija, nunca en un espacio). **Sin versión de Canopy.** Esc, clic fuera, botón cerrar, foco atrapado, teclado, ES/EN, claro/oscuro. |
| R19 | Colores de la superposición desde tokens (`nautaz_theme::CANOPY_OVERLAY`), legibles sobre páginas blancas (≥ 4,5:1) y etiquetas Tinta/Sal. |

## Criterios de aceptación

| ID | Criterio | Evidencia |
| --- | --- | --- |
| AC-01 | Validación y modelo de estado puros con TDD | `canopy.rs` 15 tests, `canopy_math.rs` 9 tests (rojo verificado con `todo!()`), wiring de comando/plan/evidencia/MCP |
| AC-02 | Valores conocidos del fixture: hueco 24 px, contraste 5,79 AA, caja 16/10/20/2, color pintado `#d6ae60`, fuente renderizada `Manrope-Bold` (webfont), breakpoints 640/767,98/1024, pistas grid | `e2e_s3_canopy.py` K2–K6 |
| AC-03 | Capas coexisten, `disable` no borra, `undo` exacto, visibles en captura e idénticas al original con `hideOverlays` (diferencia de píxeles 0) | K7 |
| AC-04 | Exclusiones: snapshot/text/html/meta/wait sin rastro; clic a través de un resaltado llega al botón; ref estricta válida tras insertar el host | K8 |
| AC-05 | Navegación: vuelven grid, regla y resaltado persistidos y se pintan; lo demás se descarta | K9 |
| AC-06 | Página con `script-src 'none'` + `require-trusted-types-for 'script'`: todas las herramientas funcionan, sin violaciones registradas | K10 + captura `canopy-csp-trusted-types.png` |
| AC-07 | Lease, plan, evidencia (reejecución con el resaltado, sin la búsqueda ni el lease), grabación WebM válida (ffprobe), activity, MCP, errores tipados | K11 |
| AC-08 | Sitios reales (MDN ES, rust-lang.org, alisioair.com, tracewright.stanify.app) | `--real` 17/0 |
| AC-09 | Ventana: chip, menú, `source:"ui"`, «Acerca de» ES/EN claro/oscuro | `--window` 14/0 + capturas |
| AC-10 | Coste solo con capas activas; bench sin Canopy igual a spec 014 | ver «Rendimiento» |

## TDD

Casos escritos antes de la implementación y vistos en rojo: los 9 de `canopy_math.rs`
(stubs `todo!()`), `s015_evidence_replays_overlay_changes_but_not_reads` y
`s015_canopy_reads_go_through_inspect_and_changes_through_act` (MCP). Los 13 primeros tests de
`canopy.rs` se escribieron en la misma unidad que el modelo (sin fase roja observada; se deja
constancia). La lógica de página se valida con E2E real.

## Diferencias con la extensión (y defectos corregidos)

- Shadow root cerrado en vez de nodos sueltos en la página (los estilos de la página ya no
  rompen la UI y la UI no contamina el DOM).
- Sin `innerHTML` ni estilos en línea: funciona con CSP estricta y Trusted Types.
- Activar una herramienta ya no borra reglas ni dibujos (`deactivateAllTools`).
- Las superposiciones siguen al scroll/resize; el contenido anclado al elemento se recoloca.
- Sin `data-ruler-id` sobre elementos de la página; refs y `WeakRef`.
- Iframes del mismo origen además del documento principal.
- X-Ray en un único `<canvas>` (la extensión creaba un `div` por elemento).
- Rejilla configurable (la extensión fijaba 50 px).
- Fuente: además de la declarada, la renderizada por Chromium.
- Color: el píxel pintado del frame OSR, no `EyeDropper` (que necesita gesto).
- Tecnologías: reglas portadas con categorías en inglés; corregido el falso positivo
  «Google Tag Manager» con solo `gtag.js` y sin reglas que miren texto del cuerpo.
- Selector único verificado con `querySelectorAll` y sin clases con hash.
- Al cerrar ya no quedan escuchas huérfanas: las escuchas se quitan cuando no hay capas.

## Rendimiento

Sin capas activas Canopy no instala nada en la página (las lecturas como `inspect` no crean el
host) y no hay escuchas. Con capas: el contenido anclado al documento se mueve con un único
`transform` por evento de scroll; X-Ray, reglas de página y formas ligadas a elementos se
redibujan como mucho una vez por `requestAnimationFrame`. Tras cada cambio de superposición el
motor espera (≤ 1 s, best effort) un frame nuevo para que la siguiente captura lo muestre.
Bench de ventana (release `desktop,recording`, `bench/desktop_render.py`, nueva opción
`--canopy` = rejilla + reglas de página + una regla + tres dibujos en cada espacio; resultados en
`bench/results/2026-11-15-spec015/`), fase de reposo:

| Caso | fps | CPU navegador | CPU árbol | RTT p50 |
| --- | --- | --- | --- | --- |
| spec 014, 1 animado | 62,9 | 22,6 % | 29,2 % | 10,9 ms |
| Canopy apagado, 1 animado | 64,3 | 22,3 % | 29,4 % | 11,5 ms |
| Canopy encendido, 1 animado | 92,5 | 20,0 % | 26,2 % | 10,2 ms |
| spec 014, 4 animados | 67,1 | 34,8 % | 70,3 % | 11,3 ms |
| Canopy apagado, 4 animados | 84,0 | 35,2 % | 69,6 % | 12,5 ms |
| Canopy encendido, 4 animados | 73,6 | 34,4 % | 69,2 % | 11,1 ms |

Sin Canopy los números coinciden con la spec 014 dentro del ruido (redimensionado incluido:
CPU árbol 43,1 % frente a 45,2 % con 1 animado, 65,5 % frente a 65,3 % con 4). Con las capas
estáticas encendidas no hay coste medible: el contenido anclado al documento es SVG que pinta
Chromium. Límite: las páginas del bench no hacen scroll, así que no se mide el redibujado por
scroll (reglas de página, X-Ray, formas ligadas a elementos), acotado a un rAF por frame.

## Evidencia

Comandos y resultados (Linux, 2026-11-15):

- `cargo test --locked`: 365 = 103 raíz + 2 arquitectura + 3 contrato + 15 interfaces + 133
  protocolo + 65 runtime + 9 theme + 35 update; `cargo test --locked -p nautaz-desktop`: 111.
- `cargo clippy --all-targets --locked -- -D warnings` y
  `cargo clippy --locked --features cef-check,desktop --all-targets -- -D warnings`: limpios;
  `cargo fmt --all`.
- `skills/nautaz-browser/scripts/check_examples.py` con un binario sin CEF: 279 ejemplos, 0 fallos.
- `cargo build --locked --features cef-engine,recording`:
  `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_canopy.py target/debug/nautaz` 60/0;
  `--real` (MDN ES, rust-lang.org, alisioair.com, tracewright.stanify.app) 17/0;
  regresiones `e2e_s2.py --headless` 171/171, `e2e_s3_activity.py` 29/0, `smoke.py` PASS,
  `e2e_s2_text.py` 63/0, `e2e_s2_refs007.py` 78/0 (necesita `DISPLAY`; sin display el script no
  arranca, ajeno a esta spec).
- `cargo build --locked --features desktop,recording` (ventana en un monitor sin el puntero del
  usuario, sin robar el foco): `e2e_s3_canopy.py --window` 14/0, `e2e_s3_desktop_socket.py` 47/0,
  `e2e_s3_layout.py` 34/34, `e2e_s3_redesign.py --real` 83/0, `e2e_s3_activity.py --window` 31/0,
  `smoke.py --desktop` PASS.
- Sitios reales: tecnologías detectadas (MDN: Lit; rust-lang: Highlight.js; alisioair: Vue.js,
  VitePress, Cloudflare, Google Fonts; tracewright: Cloudflare), X-Ray 197–685 elementos,
  3–11 breakpoints; superposiciones visibles en la captura y ausentes con `hideOverlays`.

Capturas en [`docs/screenshots/`](../../docs/screenshots/) (ventana real, PNG de 8 bits):

| Archivo | Qué muestra |
| --- | --- |
| `canopy-measure-en.png`, `canopy-measure-es.png` | rust-lang.org enfocado: rejilla de 12 columnas, reglas de página, breakpoints, distancia entre enlaces y modelo de caja; chip «Canopy · 4» |
| `canopy-annotations-en.png`, `canopy-annotations-es.png` | alisioair.com: pasos numerados sobre las llamadas a la acción, flecha y nota (explicación guiada) |
| `canopy-xray-en.png`, `canopy-xray-es.png` | tracewright: X-Ray y resultados de `find` numerados |
| `canopy-menu-en.png`, `canopy-menu-es.png` | Sección Canopy del menú «…» del panel |
| `about-en.png`, `about-es.png` | Modal «Acerca de» (Nautaz + Canopy Ruler, sin versión de Canopy) |
| `canopy-fixture-overlays.png` | `screenshot` del fixture: reglas, cota de 24 px, modelo de caja, resaltado, flecha y nota |
| `canopy-csp-trusted-types.png` | Página con `script-src 'none'` + Trusted Types con todas las capas |

## Límites conocidos

- `fullPage` repite en cada tramo las capas ancladas al viewport (como cualquier `position:fixed`).
- Si `<html>` tiene `transform`/`filter`, el host `position:fixed` queda relativo a `<html>`.
- La página ve un `childList` en `<html>` al insertar el host (sus propios MutationObserver).
- `font.rendered` cubre el texto propio del nodo (o el primer descendiente con texto, indicado
  en `renderedFrom`); el `familyName` es el de la tabla de nombres del archivo de fuente.
- Hojas de estilo de otro origen sin CORS no se leen (breakpoints y `@font-face`; se cuentan).
- Tecnologías: heurística, puede haber falsos positivos/negativos.
