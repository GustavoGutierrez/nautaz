# 041 — QA de diseño: estilos calculados, estados, fuentes, alineación y puntero por localizador

> **Estado:** done — 2026-12-08 — verificada en Linux con CEF real
> (`e2e_s3_design_qa.py` 57/0 headless). Verificado manualmente por el usuario (2026-12-08):
> los dos defectos de la primera QA en Angular Material no se reprodujeron tras aplicar
> las correcciones de la 0.6.1. Amplía Canopy ([015](015-herramientas-de-diseno-canopy.md)),
> el `find` del núcleo ([024](024-snapshot-ax-find-y-delta.md), [030](030-snapshot-ax-seguimiento.md))
> y el localizador compartido de `expect` ([023](023-expect-aserciones-deterministas.md)).

## Problema

En una QA de diseño contra Figma el agente acababa usando `evaluate` (apagado por defecto) o
capturas para leer radios, bordes, colores de `:hover`/`:focus`, el peso real de una fuente y la
alineación de una cabecera con sus celdas. `canopy inspect` da un elemento cada vez y no fuerza
estados; `canopy font` devolvía el nombre de la fuente de la plataforma (una Manrope variable a
600 se llama `ExtraLight`), que se leía como el peso; `hover` solo aceptaba `ref` o `x`/`y`; y
`find` con el nombre visible de un botón de Angular Material (`add Create new universe` por la
ligadura del icono) no encontraba nada sin decir por qué.

## Requisitos

| ID | Requisito | Aceptación | Estado |
| --- | --- | --- | --- |
| R1 | `canopy style`: CSS calculado de solo lectura por `ref`, `selector`, `role`+`name` o `text`; `properties` de una lista cerrada (conjunto por defecto si se omite; desconocida → `INVALID_ARGUMENT` con el motivo y la lista), `pseudo`, `state`, `limit` 20 (≤ 100); sin lease ni JavaScript arbitrario; nunca `content` | TDD de la lista, atajos y plegado; E2E radio 4px, borde 0.5px, `::before`, límites | Hecho |
| R1b | `state` (`hover`, `focus`, `active`, `focus-visible`, `focus-within`, `visited`) por DevTools `CSS.forcePseudoState` solo durante la lectura, nunca queda forzado, tampoco con error | E2E: color de `:hover`/`:focus` y lectura normal después; sin `mouseenter` ni cambio de foco | Hecho |
| R2 | `canopy font`: familia/peso/estilo/`stretch`/`variationSettings` declarados, caras `@font-face` con `src` redactado, cara elegida por el algoritmo de CSS (TDD en el protocolo), `variable`, `synthesized:{bold,italic}` con las reglas de Chromium, `mismatch`/`note`; `rendered` documentado como nombre de plataforma | TDD (5 pruebas); E2E 600 → 700, cursiva sintetizada, negrita sintetizada, fuente variable real | Hecho |
| R3 | `hover` y las demás acciones de puntero con la misma forma de objetivo que `click` más un localizador; arreglar el nombre exacto de `find` de la forma que menos rompa | TDD de validación; E2E por `selector`, `role`+`name`, `text`, `drag`, `act`, `plan`, MCP | Hecho |
| R4 | `canopy align {from,to,axis,mode,tolerance?,limit?}`: uno contra muchos o por índice con el mismo número; si no, `INVALID_ARGUMENT`; coordenadas por pareja, `delta = to − from` y resumen; geometría pura con TDD en `canopy_math.rs` | TDD (3 pruebas); E2E con el hueco de la barra de desplazamiento | Hecho |
| R5 | `expect` `url` con un campo desconocido lista los campos y los modos de `match`; receta de enlaces profundos de SPA | TDD; receta 26 | Hecho |
| R6 | MCP: lecturas por `inspect`, cambios por `act`; catálogo ≤ 14 500 B salvo necesidad documentada | `e2e_s2_mcp.py --headless`; prueba del tamaño del catálogo | Hecho (14 546 B, tope 14 600) |

## Decisiones

### API

- `canopy style` recibe un **conjunto** de elementos (todas las coincidencias, hasta `limit`):
  `ref` (+`revision`) o una consulta `selector`/`text`/`role`+`name` con la regla de Canopy
  `find` (subcadena sin distinguir mayúsculas). Incluye coincidencias ocultas (`visible:false`)
  porque un estilo de un elemento oculto también es un dato de QA. Resultado
  `{matches:[{index,ref,tag,selector,name,rect,visible,values}],total,truncated,limit,properties,pseudo,state?}`;
  `state` lleva `{forced,nodes,restored,via:"CSS.forcePseudoState"}`.
- Lista cerrada en `crates/nautaz-protocol/src/canopy_style.rs`: 22 atajos (cada uno se lee como
  sus propiedades largas; `background` solo su color, `font` sin `font-variant`) y unas 90
  propiedades largas de maquetación/aspecto. Excluidas con motivo: `content`, `quotes`,
  `counter-*` (texto de la página), `background-image`, `mask*`, `list-style-image`,
  `border-image*` (URLs) y las propiedades personalizadas. Un atajo cuyos lados coinciden se
  devuelve una vez (`"border-radius":"4px"`); si no, por lado.
- Chromium ajusta un borde menor que un píxel de dispositivo a un píxel de dispositivo: `0.5px`
  calcula `1px` a DPR 1 (comprobado en el E2E). Se documenta; no se «corrige».
- El estado forzado va por la sesión DevTools compartida: `DOM.getDocument`, el nodo por
  `Runtime.evaluate` del runtime de Canopy (`styleTargets[i]`) y `DOM.requestNode`, luego
  `CSS.forcePseudoState`. La limpieza (`forcedPseudoClasses:[]`, soltar el grupo de objetos,
  `CSS.disable`/`DOM.disable`) corre en todos los caminos, también si la lectura falla. Un fallo
  al forzar → `DEVTOOLS_UNAVAILABLE` sin nada forzado.
- `canopy align`: `from`/`to` con la misma forma que `style` (solo coincidencias visibles),
  `axis` obligatorio (`x`/`y`), `mode` `center` (por defecto), `start` o `end`, `tolerance`
  0–1000 px, `limit` 50 (≤ 200 parejas; el resumen cubre todas). Un lado vacío → `NO_MATCH`;
  `1×N` → `oneToMany`, `N×N` → `byIndex`, otro caso → `INVALID_ARGUMENT` con los dos recuentos.
  Coordenadas de documento en px CSS.
- Puntero por localizador: `locator` (el objeto de `find`/`expect`, sin `ref` dentro) en
  `click`, `hover`, `scrollTo`, los extremos de `drag`, el clic de `act` y sus pasos de plan, y
  en MCP `act` `click`/`hover`/`scrollTo`. Exactamente uno de `ref`, `x`/`y` o `locator`. El
  host lo resuelve con el `find` del núcleo a la **única coincidencia visible** y sigue por el
  camino de la ref (scroll, hit-test, `TARGET_OBSCURED`, `target`); ninguna →
  `ELEMENT_NOT_FOUND`, varias → `AMBIGUOUS_ELEMENT` con `candidates` (≤ 5) y `total` (los
  mismos códigos que el runner Gherkin). `touch` sigue con `ref`/`x,y`. Un `selector` suelto
  sigue rechazado: va dentro de `locator`.

### Nombre exacto en `find`

Opciones: (a) cambiar la regla por defecto a subcadena, (b) normalizar quitando ligaduras de
iconos, (c) mantener la coincidencia exacta y, cuando no hay resultado, sugerir candidatos.
(a) rompe a quien depende de la exactitud (`expect` y Gherkin la comparten desde la 025) y (b)
es una heurística frágil (no hay forma fiable de saber qué texto es un icono). Se elige **(c)**:
`find` con un nombre exacto sin coincidencias añade `near` (≤ 5 `{ref, role, name}` cuyo nombre
contiene el texto, sin distinguir mayúsculas) y `nearRule`; `ELEMENT_NOT_FOUND` de un localizador
de puntero lleva lo mismo en `details.near`. Nada cambia para quien ya acierta.

### Selección de cara y síntesis (Chromium)

`crates/nautaz-protocol/src/font_match.rs`, puro y con TDD, sigue CSS Fonts 4 §5.2 y Blink:

- Orden: `font-stretch`, luego `font-style`, luego `font-weight`
  (`third_party/blink/renderer/platform/fonts/font_selection_algorithm.cc`,
  `IsBetterMatchForRequest`). Un rango que incluye el valor pedido es distancia 0 (cara
  variable). Peso: pedido 400–500 busca primero hacia arriba hasta 500, luego abajo, luego
  arriba; < 400 abajo y luego arriba; > 500 arriba y luego abajo. Estilo: cursiva/oblicua
  prefiere oblicuas ≥ pedido, luego menores, luego normales.
- Síntesis (`third_party/blink/renderer/core/css/css_segmented_font_face.cc`, `GetFontData`;
  constantes de `platform/fonts/font_selection_types.h`): negrita sintética si el máximo de peso
  de la cara es < 600 (`kBoldThreshold`) y el pedido ≥ 600; cursiva sintética si la pendiente
  máxima de la cara es < 14 (`kItalicSlopeValue`) y el pedido ≥ 14; `font-synthesis` las
  desactiva.
- Familia: la primera de la pila con caras `@font-face` (`document.fonts`, más `src` de las
  reglas legibles). Sin caras = fuente del sistema (`selected:null`, nota). `src` redactado como
  las demás URLs (consultas sensibles) y `data:` reducido a su tipo.
- `rendered` (DevTools `CSS.getPlatformFontsForNode`) es el nombre guardado en el archivo: una
  fuente variable da el de su instancia por defecto (Manrope a 600 → `Manrope ExtraLight`), y
  archivos estáticos de una familia pueden compartir nombre (el E2E muestra `Manrope ExtraLight`
  con `postScriptName` `Manrope-Bold`). `renderedNote` lo dice en el resultado.

### MCP

Lecturas `style`/`align` por `inspect` `action:"canopy"` (ya existente); `locator` en `act`. El
catálogo pasa de 14 486 a **14 546 B** (14 554 B con la envoltura `tools` que
miden los E2E): `style`/`align` en los dos enums de `canopy` y el campo `locator` de `act` suman
60 B y son inevitables para que existan por MCP, así que el tope sube a **14 600** (prueba
`s021_r11_tools_list_fits_the_size_budget`, con el motivo en el comentario). La descripción de `act` no cambia.

## Verificación (Linux, 2026-12-07)

- `cargo test --locked`: 757 pruebas (106 raíz + 2 arquitectura + 3 contrato + 38 import + 95 interfaces + 347 protocolo + 120 runtime + 11 theme + 35 update) y 149 de `nautaz-desktop`.
- `cargo clippy --all-targets --locked -- -D warnings`, `cargo clippy -p nautaz-cef -p
  nautaz-desktop --all-targets --locked -- -D warnings` y `cargo fmt --all --check` limpios.
- Build real `cargo build --locked --features desktop,recording`.
- `examples/e2e_s3_design_qa.py` 57/0 headless (51/6 con la 0.6.0 instalada: los seis fallos son los dos defectos) (fixture local con caras Manrope del manual de
  marca, OFL, sin red): estilos y plegado, `::before`, límites y errores de la lista; `:hover` y
  `:focus` forzados, sin estado residual, sin `mouseenter`; 600 → 700 con `mismatch`, cursiva y
  negrita sintetizadas, fuente variable real (`Manrope.ttf`, `wght` 200–800) sin `mismatch`;
  `align` con un hueco de barra de desplazamiento de 15 px (−11,25 px en la segunda columna =
  ¾ del hueco); `near`; `hover`/`click`/`scrollTo`/`drag`/`act`/`plan` por localizador con
  `mouseenter` observado; `AMBIGUOUS_ELEMENT`; mensaje de `expect` `url`; MCP.
- Regresiones: `e2e_s3_canopy.py` 60/0, `e2e_s2.py --headless` 171/171, `e2e_s2_mcp.py --headless` 73/73, `e2e_s3_expect.py` 117/0/0, `e2e_s3_snapshot_ax.py` 119/0/0, `e2e_s3_gherkin025.py` 23/23 (la comprobación del catálogo de `e2e_s2_mcp.py` y `e2e_s3_snapshot_ax.py` sube a 14 600 B con este cambio).
- `skills/nautaz-browser/scripts/check_examples.py` con un binario sin CEF: 484 ejemplos, 0 fallos.

## Correcciones de la 0.6.1

La QA real de una aplicación Angular Material con la 0.6.0 instalada encontró dos defectos:

1. **`state` leía el inicio de la transición.** Un botón con `transition: background-color
   .12s` y `:hover{background-color:#FFCF89}` devolvía con `state:"hover"` el color normal
   `rgb(249, 160, 29)` (y un enlace con `.2s`, un intermedio `rgba(75, 114, 137, 0.004)`):
   forzar la pseudoclase arranca la transición y `getComputedStyle` da su primer fotograma.
   Corrección: antes de leer, el runtime termina (`Animation.finish()`) las `CSSTransition` de
   los elementos, sus pseudoelementos y descendientes (`getAnimations({subtree:true})`, que
   recalcula el estilo antes); tras quitar el estado, termina también las transiciones de
   vuelta, así que no queda nada desvaneciéndose ni una lectura posterior a medias. Se eligió
   esto frente a una hoja de inspector con `transition:none!important` porque no necesita
   selectores para cada nodo, llega a shadow DOM y no reinicia animaciones de la página. Las
   animaciones con `@keyframes` no se paran: `state.runningAnimations` las cuenta. El resultado
   dice `state.transitions:"finished"`, `transitionsFinished` y `transitionsFinishedAfter`.
2. **`font` elegía una cara sin cargar con `unicode-range`.** Google Fonts declara una cara por
   subconjunto y peso (cirílico, latín extendido, latín…); para «Universes» a 600 salía
   `selected` = la cara 600 cirílica `unloaded`. Corrección en `font_match.rs` (TDD): el
   algoritmo elige primero el grupo de caras con los mismos descriptores (el
   `CSSSegmentedFontFace` de Blink) y dentro del grupo cada carácter del texto del elemento usa
   la última cara declarada cuyo `unicode-range` lo cubre (puntos de código distintos sin
   espacios, ≤ 512 de los primeros 2000 caracteres; no salen en el resultado). `selected` es la
   cara de más caracteres (la cargada en empate) y `selectedFaces` lista todas; si ninguna cara
   del grupo cubre el texto, `selected:null` con nota (lo pinta la siguiente familia). Cada cara
   lleva `unicodeRange`; su `src` se empareja con la regla del mismo rango. Se leen hasta 96
   caras por familia (antes 32).

Fixtures en `e2e_s3_design_qa.py`: transiciones de 2 s en `:hover`/`:active` de un botón y en
`:hover` de un enlace, y una familia con dos caras 600 de rangos disjuntos (cirílico declarado
primero, latín después).

## Verificación manual (2026-12-08)

El usuario confirmó que probó ambas correcciones en la aplicación Angular Material real y que funcionaron. Esta confirmación es independiente de las 57 pruebas automatizadas ejecutadas con el binario local.

## Fuera de alcance

- Estados forzados dentro de iframes cross-origin (`style`/`align` con refs `f<n>:r<m>` →
  `UNSUPPORTED_FRAME`, como el resto de Canopy).
- Localizador en `touch` y en los puntos de `drag` por MCP.
- Variaciones (`font-variation-settings`) en la selección de cara: se informan, no cambian la
  cara elegida.
