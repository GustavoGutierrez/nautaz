# Comparación con Chrome DevTools (spec 051)

Evidencia del criterio de la spec 051: «comparación registrada con Chrome DevTools sobre las
mismas fixtures: elemento de LCP, culpables de CLS y constructores del heap coinciden».

**Qué es y qué no es.** Es una comparación **automática** contra el protocolo de Chrome DevTools
(CDP) de un Google Chrome instalado, no una sesión manual con la interfaz gráfica de DevTools.
El script lee lo mismo que muestran los paneles (las entradas `largest-contentful-paint` y
`layout-shift` del Performance panel; el *heap snapshot* del panel Memory) y agrupa el heap con
las reglas de la vista «Summary» de DevTools, escritas en Python a partir del código de
devtools-frontend, no con el resumidor de Nautaz.

## Método

Script: `examples/compare_devtools051.py`.

```bash
cargo build --locked --features cef-engine,recording
export LD_LIBRARY_PATH=$PWD/target/debug
env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/compare_devtools051.py $PWD/target/debug/nautaz --json out.json
```

- **Fixtures:** las de `examples/e2e_s3_insights051.py` (el script importa su servidor): `/perf`
  (imagen LCP pesada servida en 2,7 s y CSS que bloquea el render), `/cls` (un banner insertado a
  los 400 ms empuja `#content`) y `/leak` (un clic crea 6000 objetos `Listener` y 300 `<div>`
  desconectados que quedan retenidos). Servidor local en 127.0.0.1, sin red externa.
- **Chrome, independiente de Nautaz:** `google-chrome --headless=new --remote-debugging-pipe`
  con un perfil desechable en una carpeta temporal; el script habla CDP por la tubería (sin puerto
  abierto, sin Playwright ni scripts auxiliares inyectados en la página). Una pestaña nueva por
  fixture (`Target.createTarget`), igual que Nautaz abre un espacio nuevo, para que la caché
  atrás/adelante no deje documentos anteriores en el heap. Viewport 1280 × 800.
  - LCP: `PerformanceObserver` `largest-contentful-paint` con `buffered:true` → id y etiqueta del
    elemento y `url`.
  - CLS: entradas `layout-shift` sin `hadRecentInput`; suma por nodo de `sources[].node`.
  - Heap: escribir el secreto en `#pin` y pulsar `#leak` con `Input.*`, después
    `HeapProfiler.takeHeapSnapshot` (trozos de `addHeapSnapshotChunk`).
- **Reglas de «Summary» (devtools-frontend `HeapSnapshot.ts`, `getNodeClassIndex` y
  `buildAggregates`):** `hidden` → `(system)`; `object`/`native` → nombre del nodo, con
  `<tag atributos>` recortado a `<tag>`; `code` → `(compiled code)`; `closure` → `Function`;
  `regexp` → `RegExp`; cualquier otro tipo → `(tipo)`; los nodos sin tamaño propio no cuentan.
  Recuento y tamaño propio por clase.
- **Nautaz:** el binario `cef-engine,recording` en modo servicio sin pantalla, mismas fixtures y
  mismas acciones (`metrics`, `insights`, `fill`/`click` por ref, `policy heap:"allow"`,
  `heap snapshot {top:100}`). Su `.heapsnapshot` también se agrupa con las reglas de DevTools de
  arriba, para separar dos preguntas: ¿resume Nautaz como DevTools? y ¿coincide el motor de
  Nautaz con Chrome?

## Versiones

| | Versión |
| --- | --- |
| Google Chrome | 158.0.8127.107 (`HeadlessChrome/158.0.0.0`) |
| Nautaz | 0.9.0 + rama `insights-051`; CEF 154.5.0+154.0.34, Chromium 154.0.8037.98 |
| Sistema | Linux x86_64 (Ubuntu, kernel 6.8), Python 3.10.12 |
| Fecha | 2026-12-11 |

## Resultados

Dos ejecuciones con el método final; las cifras son de la última (la otra dio los mismos elementos,
el mismo CLS, los mismos recuentos de `Listener` y `<div>` y los mismos 10 primeros grupos).

| Comprobación | Chrome 158 (CDP) | Nautaz (CEF 154) | ¿Coincide? |
| --- | --- | --- | --- |
| Elemento de LCP (`/perf`) | `#hero` `<img>`, `/img/hero.png`, 2748 ms | `#hero` (`img` «Hero banner»), `/img/hero.png`, 2860 ms | Sí |
| Culpables de CLS (`/cls`) | `#content`: 0,1128 | `metrics`: `#content`; `insights clsCulprits`: `#content`; CLS 0,1128 | Sí |
| `Listener` en el heap (`/leak`) | 6000 objetos, 312 000 B | 6000 objetos, 312 000 B | Sí (exacto) |
| `<div>` desconectados | 300, 31 200 B | 300, 31 200 B (`Detached <div>`) | Sí (exacto) |
| Resumen de Nautaz frente a las reglas de DevTools sobre el mismo `.heapsnapshot` | — | los 10 primeros por tamaño propio en el mismo orden, mismos recuentos y bytes | Sí (exacto) |
| 5 primeros constructores JavaScript de la página | `Listener`, `Function`, `HTMLDocument`, `Performance`, `Object` | `Listener`, `Function`, `HTMLDocument`, `Object`, `Performance` | Mismo conjunto |

Los 10 primeros grupos por tamaño propio en cada motor (reglas de «Summary»):

| # | Chrome 158 | Nautaz (CEF 154) |
| --- | --- | --- |
| 1 | `Listener` 6000 / 312 000 B | `Listener` 6000 / 312 000 B |
| 2 | `system / FunctionTemplateInfo` 2483 / 158 912 B | `system / FunctionTemplateInfo` 2608 / 166 912 B |
| 3 | `(object shape)` 1494 / 98 296 B | `(object shape)` 1562 / 101 256 B |
| 4 | `(array)` 49 / 91 540 B | `(array)` 67 / 98 660 B |
| 5 | `Function` 1887 / 53 612 B | `Function` 1917 / 54 508 B |
| 6 | `blink::ImmutableCSSPropertyValueSet` 434 / 44 592 B | `blink::ImmutableCSSPropertyValueSet` 416 / 43 184 B |
| 7 | `blink::StyleRule` 412 / 42 496 B | `blink::StyleRule` 392 / 40 592 B |
| 8 | `system / ArrayList` 46 / 37 136 B | `system / ArrayList` 59 / 39 204 B |
| 9 | `blink::UniqueElementData` 300 / 33 600 B | `(compiled code)` 665 / 37 944 B |
| 10 | `<div>` 302 / 31 400 B | `(string)` 1256 / 36 536 B |

## Discrepancias y su explicación

- **Tiempo del LCP (2748 frente a 2860 ms).** Mismo elemento y misma imagen; la diferencia es
  del arranque de cada navegador y del servidor de la fixture (la imagen tarda 2,7 s a
  propósito). El criterio es el elemento, no el tiempo.
- **Grupos internos del motor (puestos 2–10).** Los ocho primeros son los mismos y en el mismo
  orden; sus recuentos difieren entre un 1,6 % y un 37 % y los puestos 9–10 cambian. Son objetos
  de V8 y Blink (`FunctionTemplateInfo`, formas de objeto, código compilado, reglas de estilo):
  dependen de la versión del motor (Chromium 158 frente a 154) y de lo que cada navegador carga
  en la página (Nautaz ejecuta sus *probes* en un mundo aislado). No son constructores de la
  página y no se exige ± 1 % en ellos.
- **Lo que sí se exige ± 1 %** (constructores de la página y nodos desconectados): `Listener` y
  los `<div>` desconectados coinciden exactamente en recuento y bytes.
- **Nombre de los nodos desconectados.** Nautaz los llama `Detached <div>` (lo que pinta
  DevTools al marcarlos con `detachedness`); el script de comparación los cuenta por su nombre de
  nodo (`<div>`) y por el campo `detachedness` por separado.
- **Corregido al comparar.** La primera ejecución mostró que el resumidor de Nautaz no seguía del
  todo las reglas de «Summary»: llamaba `(closure)` y `(regexp)` a lo que DevTools llama
  `Function` y `RegExp`, contaba nodos sin tamaño propio (12 774 «strings» frente a 1256),
  juntaba `(concatenated string)` y `(sliced string)` en `(string)` y conservaba los atributos
  del nombre (`Detached <div class="row">`). Se alineó con DevTools en
  `crates/nautaz-protocol/src/heap.rs` (pruebas `h01_devtools_summary_rules_skip_zero_size_and_trim_tag_names`
  y `h01_group_names_follow_devtools`); de paso, los valores de los atributos ya no llegan al
  resumen. Tras el cambio, el resumen de Nautaz y las reglas de DevTools dan exactamente lo mismo
  sobre el mismo archivo.
- **Primera versión del método descartada.** Con Playwright y una sola pestaña, el heap de Chrome
  traía los scripts que inyecta Playwright (385 KB de cadenas) y los documentos anteriores de la
  caché atrás/adelante (cuatro `HTMLDocument`). El método final habla CDP directamente y abre una
  pestaña por fixture.

## Conclusión

Elemento de LCP, culpables de CLS y constructores principales del heap coinciden con Chrome
DevTools en las fixtures de la spec 051 (8/8 comprobaciones del script). La comparación es
automática por CDP, no una inspección manual en la interfaz de DevTools.
