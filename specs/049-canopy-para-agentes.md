# 049 — Canopy para agentes: diagnóstico, medidas, cascada, anotaciones y referencia

> **Estado:** in-progress — 2026-12-08 — P0 (R01–R07, R09) y P1 (R08) implementados y verificados en Linux con el motor real; R10 con prueba de modelo, sin E2E de ventana. Rama `canopy-agents`, sin fusionar. Para una versión posterior a la 0.7.0.

## Objetivo

Que un agente de IA que implementa interfaz o corrige un defecto visual obtenga de Canopy, en
pocas llamadas y pocos tokens, los **hechos** que no puede sacar de una captura ni del código:
por qué un elemento se ve cortado, tapado o desalineado, qué regla CSS fijó un valor, cuánto
se aparta de la referencia de diseño y si su arreglo lo corrigió. Y que pueda **enseñar** al
usuario lo que encontró con una captura anotada.

Continúa las specs 015 (Canopy), 041 (QA de diseño) y 043 (auditoría, `compare`); no las reabre.

## Investigación

### Cómo trabaja un agente con la interfaz y dónde falla

1. **El bucle «cambio → captura → mirar» es lento y poco fiable.** Los agentes operan sobre
   texto; la captura les sirve, pero poco: en FronTalk el desarrollo front-end por turnos es
   bastante más difícil con realimentación visual que con textual (brecha del 24,1 % frente al
   12,5 %) [S1], y dar la captura a un agente que depura interfaz solo sube el éxito del
   21,68 % al 28,29 % [S2]. La fidelidad visual y la corrección funcional están poco
   correlacionadas [S3]. Las guías de trabajo recomiendan acompañar la captura con estructura
   del DOM [S4] y los practicantes describen el ciclo de «arreglo → captura → descubro que
   rompí otra cosa» [S5].
2. **Espaciado, jerarquía y alineación son el punto débil** tanto al especificar como al
   verificar [S6][S7]: un modelo no distingue 12 px de 16 px en una imagen reescalada; sí lo
   distingue en un número.
3. **Lo que falta no son píxeles sino causas.** Un elemento cortado se ve en la captura; que
   lo corta un antepasado con `overflow:hidden` a tres niveles, o que lo tapa otro elemento
   por un contexto de apilamiento, no. DevTools lo resuelve para humanos con el panel de
   estilos (reglas que casan, tachadas las vencidas), el modelo de caja y las superposiciones
   de flex/grid; por protocolo existen `CSS.getMatchedStylesForNode` (reglas, origen, hoja y
   rango de cada declaración, herencia) [S8], `DOM.getBoxModel` y el dominio `Overlay`.
   Chrome DevTools MCP expone captura, snapshot y `evaluate_script`, no estas lecturas
   compuestas [S9].
4. **Herramientas para humanos y lo que enseñan.** VisBug: distancias al pasar el ratón,
   estilos, accesibilidad y alineación sobre la página real [S10]. PerfectPixel: imagen de
   referencia semitransparente encima de la página, opacidad y modos de mezcla (diferencia)
   [S11]. Las extensiones de anotación para agentes pasan al modelo metadatos estructurados
   del elemento señalado, no solo la imagen [S12]; algún servidor MCP ya numera elementos en
   la captura y devuelve la leyenda [S9]. WCAG 2.2 SC 2.5.8 fija 24 × 24 px CSS como tamaño
   mínimo de objetivo (con excepción por separación) [S13].

### Qué solo puede hacer Canopy (el motor), y qué no hace falta añadir

| Capacidad | ¿La necesita un agente? | ¿Ya se puede? | Decisión |
| --- | --- | --- | --- |
| Geometría real (subpíxel, tras layout, con transformaciones) entre dos elementos | Sí, a diario | `measure` por `ref`/`selector`/punto | Mejorar: localizadores `role`/`name`/`text`, `to:{box:"parent"\|"viewport"}`, captura en la misma llamada |
| Separaciones entre hermanos y su coherencia | Sí: es el defecto más común | Solo con N `measure` | **Nuevo `spacing`** |
| Modelo de caja | Sí | `inspect` (respuesta grande) | Incluido compacto en **`diagnose`** |
| Por qué está cortado/oculto/tapado/desbordado, truncado de texto, tamaño de objetivo | Sí; no se deduce de la captura | No (`xray` da un resumen global; `audit` reglas fijas de a11y/overflow) | **Nuevo `diagnose`** |
| Contexto flex/grid del elemento y su padre | Sí | `cssGrid` (solo grid) y `style` a mano | Incluido en `diagnose.layout` |
| Qué regla, hoja y línea fijó un valor; variables CSS resueltas | Sí: sin esto se edita la regla equivocada | No | **Nuevo `cascade`** (DevTools, solo lectura) |
| Estados forzados (`:hover`…) | Sí | `style state` (041) | Sin cambios |
| Comparar con una maqueta o captura de referencia | Sí: es el criterio de «terminado» | `expect screenshot` solo contra referencias hechas por Nautaz, sin regiones ni elementos | **Nuevo `reference`** (P1) |
| Anotar y enseñar al usuario | Sí | `draw`/`highlight` con `step` a mano, sin leyenda ni localizador por rol/texto | **Nuevo `annotate`** con leyenda y captura en una llamada |
| Verificar un arreglo (antes/después) | Sí | No; el agente compara dos JSON a mano | `save`/`against` en `diagnose` y `spacing` |
| Atribución de *layout shift* | A veces | `metrics` da CLS; `trace` existe | Fuera (P2): requiere observar durante la carga |
| Edición en vivo de estilos | Tentador, pero el arreglo va al código | `evaluate` restringido | Fuera: Canopy no muta la página |

Solo el motor tiene: el layout real y el píxel pintado, el *hit-test* (`elementsFromPoint`)
que decide quién tapa a quién, las reglas que casan según Blink, los estados forzados y una
superposición dibujada en la página que sale en las capturas.

### Ergonomía del comando actual

- **Viajes:** medir y enseñarlo eran 3 llamadas (`measure draw` → `status`/espera → `screenshot`);
  diagnosticar un recorte, 4–8 (`inspect` del elemento y de cada antepasado + `style`).
- **Tokens:** `inspect` devuelve ~1,6–2,2 KB por elemento (colores en tres formatos, hijos,
  estilos); para trabajo de interfaz sobra la mitad y falta la causa.
- **Localizadores:** `style`/`align` aceptaban `role`/`name`/`text`; `inspect`, `measure`,
  `font`, `color`, `cssGrid`, `highlight` y `draw` no.
- **Errores:** `NO_MATCH` sin pista del siguiente paso.
- **Unidades:** las lecturas nuevas dan números en px CSS (no cadenas `"16px"`), coordenadas
  de documento declaradas y orden determinista.

## Alcance / no alcance

Alcance: acciones `diagnose`, `spacing`, `cascade`, `annotate`, `reference`; mejoras de
`measure`; localizadores uniformes; `screenshot` en la misma llamada; comprobación
antes/después; aspecto de las superposiciones; MCP; ventana; documentación y skill.

No alcance (explícito):

- No se editan estilos ni DOM de la página (Canopy sigue siendo de solo lectura + superposición).
- No se interpreta Figma ni se leen maquetas por API: la referencia es un PNG en `<uploads>`.
- No hay atribución de *layout shift* ni línea de tiempo de animaciones (P2).
- `cascade` no reimplementa la cascada completa con capas `@layer` y `!important` cruzados:
  usa el orden de Blink y avisa cuando hay capas (ver límites).
- Iframes cross-origin: como el resto de Canopy (`UNSUPPORTED_FRAME`).
- Sin redimensionado libre de la referencia: solo factores enteros 2× y 3× (maquetas @2x/@3x).

## Requisitos

| ID | Prioridad | Requerimiento | Criterio de aceptación |
| --- | --- | --- | --- |
| R01 | P0 | `diagnose`: lectura compacta por localizador (1–20 elementos) con rect, caja, layout (propio y del padre), apilamiento e `issues` con causa y pista | En la fixture rota detecta `clipped` (con el antepasado que recorta y los px por lado), `overlapped` (con quién tapa y por qué gana), `truncated`, `spills`, `smallTarget`, `hidden` y `outsideDocument`; en la fixture corregida, cero `issues` |
| R02 | P0 | `spacing`: separaciones entre hermanos o entre un conjunto, moda, atípicos, alineación del eje cruzado, márgenes interiores; `draw` dibuja las reglas | Detecta la separación distinta (24 frente a 16) y el elemento desalineado 4 px; con `draw`, una regla etiquetada por hueco |
| R03 | P0 | `cascade`: declaración ganadora por propiedad (valor, selector, origen, hoja y línea), vencidas, herencia y variables `var()` resueltas | Señala la regla y el archivo/línea correctos frente a otra de menor especificidad; resuelve `--token` hasta su definición; URLs redactadas |
| R04 | P0 | `annotate`: llamadas numeradas ancladas a elementos por localizador, leyenda en la respuesta, persistentes al hacer scroll/redimensionar; `screenshot` en la misma llamada | 4 anotaciones → leyenda 1–4 con `selector` y `rect`; siguen al elemento tras el scroll; el PNG las contiene; `hideOverlays` las oculta |
| R05 | P0 | Antes/después: `save`/`against` en `diagnose` y `spacing` | Tras el arreglo, `changes.fixed` lista cada defecto y `verdict:"fixed"`; un defecto nuevo da `regressed` |
| R06 | P0 | Ergonomía: `role`/`name`/`text` en `inspect`, `color`, `font`, `cssGrid`, `highlight`, `draw` y en `from`/`to` de `measure`; `to:{box}`; `screenshot` en las acciones que dibujan; errores con `hint` | Una llamada mide, dibuja y devuelve la ruta del PNG; ambigüedad → `AMBIGUOUS_ELEMENT` con candidatos |
| R07 | P0 | Superposiciones: halo de contraste, líneas ajustadas al píxel, etiquetas que no se pisan ni salen del viewport, paleta de marca | Capturas en página clara, oscura, densa y viewport estrecho revisadas a mano; CSP estricta + Trusted Types sin errores de consola |
| R08 | P1 | `reference`: compara el viewport con un PNG de `<uploads>` (1×/2×/3×), regiones con el elemento afectado, PNG de diferencias, superposición `onion`/`difference` | Con una maqueta que difiere en dos zonas devuelve dos regiones con su elemento; ruta fuera de `<uploads>` → `PATH_NOT_ALLOWED` |
| R09 | P0 | MCP: lecturas por `inspect`, cambios por `act`; catálogo dentro del tope o subida mínima documentada | `tools/list` medido; `e2e_s2_mcp.py --headless` en verde |
| R10 | P1 | Ventana: las anotaciones y la referencia aparecen en el chip/menú de Canopy (ES/EN, ambos temas) | E2E de ventana o prueba de modelo |

Reglas transversales: las lecturas no piden lease; lo que cambia la superposición sí. La
superposición sigue en un único host con *shadow root* cerrado, `pointer-events:none`, sin
`innerHTML`/`eval`/estilos en línea, fuera de `snapshot`/`text`/`html` y del contador de
mutaciones.

## Diseño

- **Lógica pura (TDD)** en `crates/nautaz-protocol/src/canopy_agents.rs`: clasificación de
  `issues` a partir de los hechos medidos en la página, informe de `spacing` (eje, líneas,
  moda, atípicos, alineación), traza de `cascade` desde el JSON de DevTools, diferencias
  antes/después, regiones de diferencia de píxeles y reducción entera de la referencia.
  Validación de los parámetros nuevos en `canopy.rs`.
- **Runtime** (`canopy_runtime.js`, versión 2): operaciones `diagnoseFacts`, `spacingFacts`,
  `cascadeTarget`, `regionElements`, `referenceLayer`; motor de etiquetas con colocación sin
  solapes; forma `callout`.
- **Motor** (`engine/canopy.rs` + `engine/canopy_agents.rs`): resuelve localizadores con el
  `find` del núcleo, DevTools para `cascade` (con los eventos `CSS.styleSheetAdded` para la URL
  de cada hoja), captura del frame para `reference`, estado guardado de comprobaciones por
  espacio (máx. 8 nombres) y `screenshot` encadenado.

## TDD

Casos que fallan primero (en `canopy_agents.rs` y `canopy.rs`):

1. `s049_r01_*`: recorte por antepasado, tapado con explicación de apilamiento, truncado,
   desborde, objetivo pequeño, oculto; elemento sano sin `issues`.
2. `s049_r02_*`: eje automático, moda y atípicos, tolerancia, líneas con *wrap*, alineación.
3. `s049_r03_*`: ganadora por orden y `!important`, estilo en línea, herencia, variable
   resuelta, valores con URL redactados, propiedad sin declarar.
4. `s049_r05_*`: `fixed`/`new`/`remaining`/`moved`, veredictos.
5. `s049_r08_*`: regiones conectadas ordenadas, reducción 2×, tamaños incompatibles.
6. `s049_r04/r06_*`: validación de `annotate`, `items`, localizadores nuevos, `screenshot`,
   campos rechazados por acción, `is_mutating`.

## Procedimiento TDD seguido (tal como ocurrió)

- La lógica pura (`canopy_agents.rs`, validación en `canopy.rs`) se escribió con las pruebas
  primero y se comprobó con mutaciones a mano (8 mutantes; 2 sobrevivieron y se reforzaron las
  pruebas).
- Dos decisiones de esa lógica resultaron equivocadas al ejecutarlas contra Chromium real y se
  corrigieron con una prueba roja primero:
  1. **Cascada.** El JSON supuesto en las pruebas no era el de Blink:
     `CSS.getMatchedStylesForNode` lista las declaraciones del fuente (con `range`) y después la
     vista CSSOM del mismo bloque (sin `range`), con los atajos expandidos y, si el atajo usa
     `var()`, los *longhands* vacíos. Las copias contaban como segundas declaraciones, el
     ganador salía con el valor resuelto y sin línea, y `background: var(--brand)` no existía
     para `background-color`. Prueba `s049_r03_cssom_copies_are_not_second_declarations` con
     el JSON capturado del motor.
  2. **Alineación.** «El borde con más coincidencias» elegía el derecho en una columna donde un
     elemento sangrado por un margen es más estrecho (todos los bordes derechos coinciden).
     Ahora en una columna manda el borde inicial cuando la mayoría lo comparte. Prueba
     `s049_r02_an_edge_most_items_share_flags_the_one_that_does_not`.
- Una prueba antigua (`s049_r03_the_last_matching_rule_wins…`) fijaba que los valores por
  defecto del navegador aparecieran entre las declaraciones vencidas; se cambió la decisión
  (ruido para el agente) y la prueba con ella.
- El runtime (`canopy_runtime.js`) y el adaptador del motor no tienen pruebas unitarias: se
  validan con el E2E real y con la revisión de las capturas.

## Evidencia (2026-12-08, Linux, motor real)

- `cargo test --locked`: 1069 (537 de protocolo; 28 de `canopy_agents`); `-p nautaz-desktop`:
  231; `cargo fmt --all --check` y los dos `clippy` del CI con Rust 1.100.0, limpios.
- `examples/e2e_s3_canopy_agents.py` headless: **82 PASS / 0 FAIL**. Fixtures locales sin red:
  layout roto (cortado, tapado por z-index y por contexto de apilamiento, truncado, objetivo de
  16 px, elemento flex que desborda, separación de 24 frente a 16, elemento desalineado 6 px),
  su versión corregida (todos los defectos guardados → `fixed`), página con CSP
  `script-src 'none'` + `require-trusted-types-for 'script'` (todas las herramientas, cero
  errores de consola), maqueta 1× y 2×, MCP.
- Regresiones: `e2e_s3_canopy.py` 60/0, `e2e_s3_design_qa.py` 57/0, `e2e_s3_review043c.py` 34/0,
  `e2e_s3_audit043.py` 64/0, `e2e_s2_mcp.py --headless` 114/114, `e2e_s3_snapshot_ax.py`
  119/0/0, `e2e_s2_refs007.py` 78/78 (una primera corrida, con otro motor ejecutándose a la
  vez, falló 2 comprobaciones de clic; sola pasa completa).
- Capturas revisadas a mano (página clara, oscura, densa de 96 celdas y viewport de 360 px) y
  corregidas en tres rondas: las etiquetas de `diagnose` quedaban bajo los contornos
  posteriores (ahora contornos primero, etiquetas encima); las llamadas de `annotate` tapaban
  su propio elemento y los de otras (ahora encima del borde, a la izquierda del distintivo si
  la página acaba ahí, y evitando las cajas anotadas); los distintivos se deslizaban lejos de
  su caja en rejillas densas; la marca de desalineación estaba en el borde contrario; las
  etiquetas de huecos mostraban `3.99`/`4.01`.
- Un solo formato para las distancias dibujadas (`measure`, `spacing`, reglas): px CSS con un
  decimal como máximo, sin `.0` final y siempre con la unidad (`24px`, `4.5px`; desvíos con
  signo, `+6px`). Antes `measure` escribía `127.86px` y `spacing` `16`/`+6`. Vive en
  `canopy_distance_label`/`canopy_offset_label` (`canopy_math.rs`, TDD); el runtime de la
  página ya no formatea números. Los números de las respuestas siguen con dos decimales.
- `skills/nautaz-browser/scripts/check_examples.py`: 573 ejemplos, 0 fallos.
- Catálogo MCP: 14 705 → 14 803 B; tope 14 750 → 14 850 (`docs/mcp-current-state.md`).

## Decisiones tomadas al implementar

- `cascade` informa el valor **tal como se escribió** (`var(--brand)`) y aparte `computed`; un
  *longhand* fijado por un atajo lleva `via`. Los valores por defecto del navegador solo
  aparecen como vencidos si el ganador también lo es.
- `overlapped` exige cobertura real (muestreo de puntos del elemento con el hit-test de la página) y explica el
  motivo comparando las cadenas de contextos de apilamiento.
- `reference` parte la diferencia en zonas conectadas sobre celdas de 16 px; un cambio que
  desplaza varios elementos vecinos da varias zonas (no se fusionan).
- La imagen de referencia viaja como bytes y se decodifica con `createImageBitmap` en un
  `<canvas>` del *shadow root*: no pasa por `img-src`.
- Los errores llevan `hint` en el objeto de error (junto a `candidates`).

## Pendiente

- R10: E2E de ventana de la capa «Referencia (maqueta)» y de las anotaciones en el distintivo
  (hoy: prueba de modelo de `canopy_ui.rs` y compilación; i18n ES/EN completa).
- `annotate`/`reference` como paso de `plan` no se han probado en E2E.
- `reference`: solo el viewport (sin página completa) y sin tolerancia específica para texto.
- `cascade`: capas `@layer` con `!important` cruzado no se rederivan (se avisa con `note`).
- P2: atribución de *layout shift*, animaciones.

## Dependencias y riesgos

- `CSS.getMatchedStylesForNode` es estable en el protocolo; el orden de `matchedCSSRules`
  (de menor a mayor precedencia) es el que usa el propio DevTools.
- Decodificar la referencia dentro de la página bajo CSP: se usa un `<canvas>` del *shadow
  root* (no pasa por `img-src`).
- Tope del catálogo MCP: cinco nombres de acción nuevos (+98 B); sube de 14 750 a 14 850 B.

## Fuentes

- [S1] FronTalk: *multi-turn front-end coding with visual feedback* — https://arxiv.org/html/2601.04203
- [S2] VF-Coder, realimentación visual en depuración de GUI — https://arxiv.org/abs/2604.19750
- [S3] VISTA, fidelidad visual frente a corrección funcional — https://arxiv.org/html/2605.26144v2
- [S4] Tweag, *Visual Feedback Workflow with AI Agents* — https://tweag.github.io/agentic-coding-handbook/WORKFLOW_VISUAL_FEEDBACK
- [S5] *The eyes have it: closing the agentic design loop* — https://dev.to/ashmortar/the-eyes-have-it-closing-the-agentic-design-loop-3819
- [S6] https://arxiv.org/pdf/2507.22827 (el espaciado y el layout son difíciles de especificar en un prompt)
- [S7] https://arxiv.org/pdf/2602.18548 (inconsistencias de jerarquía y espaciado)
- [S8] Chrome DevTools Protocol, dominio CSS — https://chromedevtools.github.io/devtools-protocol/tot/CSS/ y `CSS.pdl` — https://chromium.googlesource.com/devtools/devtools-frontend/+/HEAD/node_modules/devtools-protocol/pdl/domains/CSS.pdl
- [S9] Chrome DevTools MCP, referencia de herramientas — https://chromium.googlesource.com/devtools/devtools-frontend/+/refs/heads/main2/for_agents/docs/tool-reference.md ; `browser-devtools-mcp` (captura con `annotate`) — https://unpkg.com/browser-devtools-mcp/README.md
- [S10] VisBug — https://addons.mozilla.org/firefox/addon/visbug
- [S11] PerfectPixel — https://addons.mozilla.org/en-US/firefox/addon/perfectpixel/
- [S12] *Annotation-first UI pair programming* — https://dev.to/tushar_shukla_b5ad964210c/annotation-first-ui-pair-programming-a-new-workflow-pattern-25j
- [S13] WCAG 2.2, *Understanding SC 2.5.8 Target Size (Minimum)* — https://www.w3.org/WAI/WCAG22/Understanding/target-size-minimum

Las cifras de [S1]–[S3] vienen de los resúmenes de los artículos; no se han reproducido aquí.
