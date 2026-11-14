# Benchmarks S2: tokens y control

Este documento cubre el benchmark de tokens y control de la spec 003 (sección "Consumo de tokens" y la frase de "Gates": corpus público reproducible, sin credenciales reales, resultados publicados con fallos, versiones y metodología). Recoge **todas** las configuraciones ejecutadas, también las que fallan, las no puntuables y las que no aplican. No hay selección de corridas.

> **Qué mide y qué no.** El harness mide **políticas scriptadas y deterministas** (sin LLM), no el comportamiento de un modelo. Cuenta los bytes y tokens exactos que entrarían en el contexto de un modelo si ejecutara esa misma secuencia de llamadas. Las "rondas" son llamadas de herramienta de la política, no turnos reales de un modelo. Para medir rondas reales hace falta un modelo; el hook `live_model_policy` de `bench/run.py` está documentado, pero no se ejecuta.

## Versiones y entorno

| Elemento | Valor |
|---|---|
| Commit del motor medido | `e67aacb` (main). El harness estaba sin commitear en el árbol de trabajo cuando se ejecutó (`dirty: true` en el JSON); se commitea en la rama `bench-s2` sin tocar el motor. |
| CEF crate | `cef = "=154.5.0"` (`154.5.0+154.0.34` en `Cargo.lock`) |
| Binario CEF | `cef_binary_154.0.34+g14c5a08+chromium-154.0.8037.98_linux64_minimal` |
| Build | `cargo build --locked --features cef-engine` (debug) |
| Python | 3.10.12; stdlib más `tiktoken` 0.9.0 |
| Tokenizers | `tiktoken:o200k_base` (proxy). `anthropic-count-tokens` implementado y omitido (sin `ANTHROPIC_API_KEY`) |
| MiniWoB++ | commit `33c3b4ddef8c6eb67c57a29663d844b1eda7e614`, MIT |
| SO | Linux 6.8.0-149-generic x86_64, 20 CPU, display existente `:0`, sin Xephyr ni Xvfb |
| Viewport | 1280×800 por espacio; un espacio nuevo por ejecución |
| Fecha | 2026-11-14 |

## Corpus

Todo se sirve en local desde `bench/server.py` (stdlib, `127.0.0.1`, puerto fijo 8765 para que las URLs, y por tanto los bytes, sean idénticos entre corridas). En tiempo de ejecución no se usa la red. Las credenciales son sintéticas (`Nz-BENCH-FAKE-SECRET-42`). Cada tarea tiene una comprobación de éxito determinista que se evalúa **fuera de banda**: registros del servidor (POST validados o balizas `/report`) o una verdad de referencia comparada con la respuesta de la política. Esa comprobación nunca entra en el contexto medido.

### Corpus propio (`bench/corpus/`)

| Tarea | Habilidad | Comprobación de éxito |
|---|---|---|
| T1-login | Formulario con secreto (email + contraseña) | El servidor valida el POST `/login` (`login=ok`) |
| T2-search | Buscar y leer el top-3 (UC15); resultados renderizados por JS 700 ms después | Títulos == verdad de referencia |
| T3-wizard | Formulario multipaso con `select` y `checkbox`; el paso 1 se sustituye en el DOM | El servidor valida `name=Ada`, `country=pt`, `terms=on` |
| T4-table | Extracción de tabla (8 filas × 3 columnas) | Filas == verdad de referencia |
| T5-spa | Cambio de ruta SPA (`pushState`, render a 300 ms) | URL `/app/orders` y respuesta `12` |
| T6-consent | Modal de consentimiento que tapa el botón | Baliza `consent=reject` y `continue=1` (nunca `accept`) |
| T7-long | Botón en y=5200 de una página de 6000 px | Baliza `long=confirmed` |
| T8-resources | Diagnóstico de recursos (UC08): 3 JS + 2 CSS al cargar y un `import()` dinámico 1,5 s después | `{js:3, css:2, late:["/assets/late.mjs"]}` |
| T9-iframe | Formulario dentro de un iframe same-origin | El servidor valida el POST `/frame/check` |

### Subconjunto MiniWoB++ (`bench/corpus/miniwob/`)

Se vendorizan 10 tareas de [MiniWoB++](https://github.com/Farama-Foundation/miniwob-plusplus) (Farama Foundation, licencia MIT, `bench/corpus/miniwob/LICENSE`), en el commit `33c3b4ddef8c6eb67c57a29663d844b1eda7e614` (2026-08-13). Los ficheros se copian byte a byte (`bench/corpus/miniwob/VENDORED.txt` lista cuáles): `click-button`, `click-link`, `enter-text`, `login-user`, `choose-list`, `click-checkboxes`, `use-autocomplete`, `scroll-text`, `click-tab` y `search-engine`. `book-flight` y `social-media` se dejaron fuera para acotar el tamaño vendorizado.

- **Reset del episodio.** El servidor inyecta `<script src="/miniwob-bench.js">` antes de `</body>` al servir la tarea; el fichero en disco no cambia. Ese bootstrap (código Nautaz, no MiniWoB) hace lo mismo que el entorno Python de MiniWoB en `reset`: `Math.seedrandom('nautaz-bench-<seed>')` (seedrandom viene en `core.js`), fija el límite del episodio y llama a `core.startEpisodeReal()` sin la portada "START". El harness abre la tarea fuera de banda, así que la página ya está abierta cuando empieza la política.
- **Semilla y temporizador.** La semilla es el número de corrida (1, 2, 3): las cuatro estrategias y los dos transportes ven el mismo episodio dentro de una corrida, y la dispersión entre corridas incluye tanto la variación del episodio como la del motor. El límite pasa de 10 s (por defecto en MiniWoB) a 120 s, porque un proceso CLI por llamada más una captura por paso puede superar 10 s. El contador visual "Time left" de 1 s se detiene por defecto (`countdown=0`): reescribe el DOM cada segundo e invalida todas las refs (ver G1 más abajo). El temporizador del episodio (`core.EP_TIMER`) sigue activo. `--miniwob-countdown` lo mantiene y hay una tabla con esa variante.
- **Instrucción.** El enunciado (`core.getUtterance()`) entra en el prompt de la tarea y se cuenta, igual que el entorno se lo entrega a un agente.
- **Éxito.** Se usa la recompensa del propio MiniWoB: el bootstrap envuelve `core.endEpisode` y envía al servidor `WOB_RAW_REWARD_GLOBAL`, `WOB_REWARD_GLOBAL` (con penalización por tiempo) y `WOB_REWARD_REASON`. Éxito = recompensa bruta > 0. No hay comprobación DOM reimplementada.

## Estrategias (políticas scriptadas)

| Estrategia | Política |
|---|---|
| A — baseline | Coordenadas + captura `viewport` (PNG 1280×800) tras **cada** paso; nunca `snapshot`. Las coordenadas son constantes del layout fijo del corpus (en MiniWoB, salen de un snapshot oráculo fuera de banda que no se cuenta). Modela un modelo de visión que lee cada coordenada sin error. Una respuesta de texto exigiría leer píxeles: en las tareas de extracción A queda "no puntuada" (n/p). |
| B — snapshot+refs | Snapshot compacto filtrado (`role`/`scope`/`text`/`limit`), acciones por `ref`+`revision` y nuevo snapshot solo cuando hace falta: un `STALE_REFERENCE` provoca un snapshot y un reintento, ambos contados. |
| C — plan | `plan` tipado. Si no se necesitan refs por adelantado, una sola llamada; si no, un plan para observar (navigate+wait+snapshot) y otro por cada cambio del DOM. En MiniWoB la página ya está abierta: se observa con un `snapshot` directo y se agrupan las acciones en un plan; si un plan necesita varios clics, usa el centro del `rect` del snapshot, porque cada clic invalida las refs (G1). |
| D — act | F54 `act` (acción + espera + observación en una llamada). Lo que `act` no cubre (`select`, `scrollTo`) va como comando directo. |

Cada estrategia se ejecuta por **CLI** (`nautaz cli`, un proceso por petición) y por **MCP** (`nautaz mcp`, stdio JSON-RPC) cuando aplica. D no aplica por MCP: la tool MCP `act` reenvía comandos directos y no expone F54 `act`. C y D no aplican en T8: `resources` no es paso de `plan` ni acción de `act`.

## Qué se cuenta

Todo lo que entraría en el contexto de un modelo, con sus bytes exactos:

- **Contexto fijo.** CLI: el texto de la skill `skills/nautaz-browser/SKILL.md`, que es como un agente aprende la CLI (las cifras de 2026-11-14 midieron la versión 1.0 de la skill, entonces en `.agents/skills/nautaz-browser/`). MCP: el resultado de `tools/list` (catálogo de herramientas) en JSON compacto. Se informan por separado; un host que cargue ambos debe sumarlos.
- **Prompt de la tarea** (incluye el id del espacio y, en MiniWoB, el enunciado).
- **Petición** (= tokens de **salida**, lo que el modelo genera). CLI: `nautaz cli <method> '<json>'` (el `--socket` se añade al ejecutar y no se cuenta). MCP: `{"name":<tool>,"arguments":{...}}`.
- **Respuesta** (= tokens de **entrada**). CLI: la línea de stdout. MCP: `result.content[0].text`.
- **Imágenes**, como elementos separados. Ningún transporte incrusta el PNG (ambos devuelven la ruta); se asume que el agente carga cada captura como una imagen.

Métricas por ejecución:

- `llamadas`: llamadas de herramienta (rondas de la política). `errores`: respuestas `ok:false` o planes incompletos, también los esperados y recuperados (`STALE_REFERENCE`, `NO_FRAME`).
- `tokens salida`: suma de peticiones. `tokens respuesta`: suma de respuestas de texto.
- `entrada única` = fijo + prompt + respuestas + imágenes (cada elemento una vez).
- `entrada acumulada sin caché` = Σ sobre las n+1 invocaciones del modelo (n llamadas + la respuesta final) del transcript completo en ese punto. Así se ve el coste de las rondas cuando cada turno relee todo y no hay caché de prompt. Con caché de prefijo el coste real queda entre "única" y "acumulada".
- `tiempo`: reloj de pared de la política en esta máquina (no incluye el reset fuera de banda).
- Cada configuración se ejecuta 3 veces; las celdas son mediana (mín–máx). Éxito `k/3` cuenta éxitos; `n/p` = no puntuada; fallo = el check dio falso o la política abortó.

### Tokenizadores

Interfaz enchufable en `bench/tokenizers.py`. Nunca se usan caracteres como tokens.

- `tiktoken:o200k_base` (tiktoken 0.9.0): **tokenizer PROXY**, no es el de Claude. Es el que se ejecutó aquí.
- `anthropic-count-tokens`: el endpoint oficial `POST /v1/messages/count_tokens` con `urllib` (stdlib), modelo `NAUTAZ_BENCH_ANTHROPIC_MODEL` (por defecto `claude-opus-5-5`). Cuenta texto e imágenes PNG reales, restando una línea base de un mensaje de un carácter. **Solo** se activa si `ANTHROPIC_API_KEY` está definida al ejecutar. En esta ejecución no lo estaba: el backend se omitió y el harness lo dice en stderr.
- Columna de bytes crudos, solo como bytes.

**Estimación de tokens de imagen** (solo con el tokenizer proxy, y marcada como estimación): `ceil(w·h / 750)` tras reducir la imagen a ≤ 1568 px de lado largo y ≤ 1,15 MP, según la aproximación publicada por Anthropic. Una captura 1280×800 cuenta 1366 tokens estimados.

## Comandos exactos

```bash
git switch bench-s2
cargo build --locked --features cef-engine
export LD_LIBRARY_PATH=$PWD/target/debug
export DISPLAY=${DISPLAY:-:1}          # display existente; nunca --xephyr
python3 bench/run.py --runs 3 --tokenizer tiktoken --tokenizer anthropic-count-tokens \
  --json bench-s2.json --markdown bench-s2.md
# variante MiniWoB con el contador visual de 1 s activo (G1)
python3 bench/run.py --runs 3 --suite miniwob --strategies B,C,D --miniwob-countdown \
  --json bench-s2-countdown.json --markdown bench-s2-countdown.md
```

Opciones: `--suite corpus|miniwob|corpus,miniwob`, `--tasks T1,MW-click` (prefijos), `--strategies A,B`, `--transports cli,mcp`, `--port`, `--keep` (conserva PNG y logs del daemon).

### Repetir con el tokenizer de Anthropic

```bash
export ANTHROPIC_API_KEY=...                       # clave propia; no se guarda en ningún fichero
export NAUTAZ_BENCH_ANTHROPIC_MODEL=claude-opus-5-5   # opcional
python3 bench/run.py --runs 3 --tokenizer anthropic-count-tokens --tokenizer tiktoken \
  --json bench-s2-anthropic.json --markdown bench-s2-anthropic.md
```

El primer tokenizer de la lista es el que usan las tablas Markdown; el JSON guarda todos. Con clave, cada elemento distinto (texto o PNG) se cuenta una vez y se cachea por hash durante la corrida. El coste es de llamadas de conteo, no de inferencia.

## Resultados

Ejecución del 2026-11-14: 3 corridas de cada configuración, 390 ejecuciones (corpus propio + MiniWoB++), más 150 de la variante con contador de MiniWoB. Tokenizer `tiktoken:o200k_base` (**proxy**); `anthropic-count-tokens` se omitió por no haber `ANTHROPIC_API_KEY`. Los datos crudos (por corrida y por llamada, sin los PNG) están en `bench/results/2026-11-14-s2.json` y `bench/results/2026-11-14-s2-countdown.json`.

### Resumen

Corpus propio, las 8 tareas comunes a las cuatro estrategias (T1–T7, T9). Mediana de 3 corridas; "variable" = entrada única menos el contexto fijo (8 × skill o catálogo).

| Estrategia | Transporte | Llamadas | Éxito / n/p / fallo | Salida | Entrada variable | Entrada única | Acumulada sin caché | Imágenes (tokens est.) |
|---|---|---:|---|---:|---:|---:|---:|---|
| A baseline | CLI | 94 | 5 / 3 / 0 | 3595 | 68963 | 117459 | 1134525 | 43 (58738) |
| A baseline | MCP | 98 | 5 / 3 / 0 | 4199 | 67008 | 85176 | 750457 | 43 (58738) |
| B snapshot+refs | CLI | 53 | 8 / 0 / 0 | 2496 | 7875 | 56371 | 410766 | 0 |
| B snapshot+refs | MCP | 53 | 8 / 0 / 0 | 2635 | 6701 | 24869 | 175112 | 0 |
| C plan | CLI | 16 | 8 / 0 / 0 | 1589 | 8488 | 56984 | 161904 | 0 |
| C plan | MCP | 16 | 8 / 0 / 0 | 1615 | 8127 | 26295 | 70376 | 0 |
| D act | CLI | 30 | 8 / 0 / 0 | 1909 | 25697 | 74193 | 300570 | 0 |
| D act | MCP | n/a | MCP no expone F54 `act` | | | | | |

MiniWoB++, 10 tareas (semillas 1–3):

| Estrategia | Transporte | Llamadas | Éxito / n/p / fallo (por corrida) | Salida | Entrada variable | Entrada única | Acumulada sin caché | Imágenes (tokens est.) |
|---|---|---:|---|---:|---:|---:|---:|---|
| A baseline | CLI | 65 | 9 / 1 / 0 (mín. 8 / 2 / 0) | 2343 | 60513 | 121133 | 761777 | 38 (51908) |
| A baseline | MCP | 65 | 9 / 1 / 0 (mín. 8 / 2 / 0) | 2653 | 59090 | 81800 | 472863 | 38 (51908) |
| B snapshot+refs | CLI | 42 (38–51) | 10 / 0 / 0 (corrida 1: 9 / 0 / 1) | 1714 | 9377 | 69997 | 351596 | 0 |
| B snapshot+refs | MCP | 42 (38–51) | 10 / 0 / 0 (corrida 1: 9 / 0 / 1) | 1957 | 8581 | 31291 | 152324 | 0 |
| C plan | CLI | 24 (24–26) | 10 / 0 / 0 (corrida 1: 9 / 0 / 1) | 1428 | 9775 | 70395 | 226321 | 0 |
| C plan | MCP | 24 (24–26) | 10 / 0 / 0 (corrida 1: 9 / 0 / 1) | 1519 | 9199 | 31909 | 96648 | 0 |
| D act | CLI | 56 (52–65) | 10 / 0 / 0 (corrida 1: 9 / 0 / 1) | 2810 | 24865 | 85485 | 510556 | 0 |
| D act | MCP | n/a | MCP no expone F54 `act` | | | | | |

Lectura:

- **Las rondas mandan, no el transporte.** Con caché nula, la entrada acumulada crece con el número de llamadas: C (16 llamadas) relee ~2,5 veces menos que B (53) y ~7 veces menos que A (94), aunque su entrada variable es parecida a la de B. Es lo que anticipa la spec.
- **CLI vs MCP es sobre todo contexto fijo.** La skill (6062 tokens proxy) pesa 2,7 veces el catálogo MCP (2271). Por llamada, las respuestas MCP son algo más cortas (sin el sobre `{id,ok,result}`) y las peticiones algo más largas (`{"name","arguments"}`). Un host que cargue skill y catálogo paga los dos.
- **A gasta casi todo en imágenes:** 58738 de 68963 tokens variables (estimación) en el corpus propio. Además no puede devolver texto sin visión: 3 de sus 8 tareas comunes quedan sin puntuar.
- **D (`act`) cuesta más entrada que B** pese a tener menos llamadas: cada respuesta de `act` trae el objeto `status` completo (~1,3 KB con eventos, políticas, descargas…) y, con `include.snapshot`, un snapshot sin filtros. No admite `limit`/`scope`/`fields`.
- **MiniWoB amplifica G1:** cada clic invalida todas las refs (E2). B y D pagan un `STALE_REFERENCE` y un snapshot extra por clic encadenado (click-checkboxes: hasta 17 llamadas y 5 errores); C esquiva el problema con coordenadas del `rect` dentro de un plan (2 llamadas). **Cerrado en la spec 007**: ver «MiniWoB tras la spec 007».
- **Tiempos:** son de una sola máquina. El CLI paga un proceso por petición; MCP reutiliza la conexión stdio. El tiempo de pared del corpus propio lo dominan las esperas de la página (JS a 300–1500 ms), no el transporte.

### Todos los fallos, n/p y n/a

| Configuración | Resultado | Causa |
|---|---|---|
| T8-resources A/B por MCP | 0/3 | `inspect resources` por MCP fuerza `summaryOnly` y no acepta `cursor`: se obtienen los conteos (3 JS, 2 CSS), pero no se pueden listar los imports dinámicos (UC08). |
| MW-scroll-text B, C (CLI y MCP), D (CLI), semilla 1 | fallo en 1/3 | Recompensa MiniWoB −1: el texto pasa de 500 caracteres y el snapshot corta `value` a 500 sin marcarlo (E1), así que la "última palabra" leída es incorrecta. Con las semillas 2 y 3 el texto es más corto y pasa. |
| A en T2, T4, T5 | n/p 3/3 | La respuesta es texto que solo se lee en la captura; una política scriptada sin visión no puede puntuarla. Las acciones sí llegan al estado final. |
| MW-choose-list A | n/p 3/3 | El `<select>` cerrado no abre popup en OSR y el oráculo DOM no expone la opción elegida: no hay forma determinista de verificar por coordenadas. |
| MW-scroll-text A, semilla 1 | n/p 1/3 | El oráculo DOM también ve solo 500 caracteres (E1). Una captura sí mostraría el final tras hacer scroll. |
| D por MCP (todas) | n/a | La tool MCP `act` reenvía comandos directos; F54 `act` no está expuesto por MCP. |
| C y D en T8 | n/a | `resources` no es paso de `plan` ni acción de `act`. |
| A por MCP: errores `NO_FRAME` | recuperado | 14 respuestas `NO_FRAME` en 3 corridas: captura inmediatamente después de `wait load` en un espacio nuevo (E4). La política reintenta y cuenta el error. |
| B/D: errores `STALE_REFERENCE` | recuperado | Esperados: T6 (el overlay se elimina) y MiniWoB (cada clic marca el elemento, E2). Un snapshot y un reintento por error. |

No hubo fugas del secreto sintético en ninguna respuesta: en T1, `secretLeaks` = 0 en todas las ejecuciones; el valor solo aparece en las peticiones, que lo envían.

### Variante MiniWoB con el contador visual activo (`--miniwob-countdown`)

B, C y D, 3 corridas, con el "Time left" de 1 s reescribiendo el DOM:

| Estrategia | Transporte | Llamadas | Errores | Éxitos | Fallos | Salida | Entrada única | Acumulada | Tiempo ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| B | CLI | 42 (38–51) | 3 (1–6) | 10 (9–10) | 0 (0–1) | 1803 | 70041 | 352170 | 1721 |
| B | MCP | 42 (38–51) | 3 (1–6) | 10 (9–10) | 0 (0–1) | 1975 | 31258 | 152365 | 898 |
| C | CLI | 24 (24–26) | 0 | 10 (9–10) | 0 (0–1) | 1466 | 70387 | 226524 | 1247 |
| C | MCP | 24 (24–26) | 0 | 10 (9–10) | 0 (0–1) | 1522 | 31920 | 96693 | 796 |
| D | CLI | 56 (52–65) | 8 (6–11) | 10 (9–10) | 0 (0–1) | 2669 | 86089 | 511983 | 7977 |

Sin diferencias medibles: cada episodio scriptado dura menos de 1 s (B y C) o unos pocos segundos (D), así que casi ningún tic cae entre un snapshot y su acción. Un modelo real tarda segundos por turno: con el contador activo, cada turno encontraría las refs caducadas. Por eso el contador se apaga por defecto y la variante queda documentada. Los únicos fallos son los mismos de scroll-text con la semilla 1 (E1).

### MiniWoB tras la spec 007 (2026-11-14)

Las refs ya no caducan por mutaciones ajenas ni del propio elemento; `revision` es opt-in (estricto). Las políticas B/C/D envían ahora la ref **sin** `revision` (como recomienda la skill) y C encadena los clics por ref dentro del `plan` en vez de usar coordenadas; `run.py --strict-refs` reproduce las políticas anteriores. Una corrida (`--suite miniwob --runs 1 --strategies B,C,D --transports cli`, semilla 1), mismo binario:

| Estrategia | Llamadas (estricto → identidad) | Errores | Éxitos | click-checkboxes (llamadas/errores) |
|---|---:|---:|---:|---|
| B | 51 → 39 | 6 → 0 | 9/10 → 9/10 | 17/5 → 7/0 |
| C | 24 → 24 | 0 → 0 | 9/10 → 9/10 | 2/0 → 2/0 (por ref) |
| D | 65 → 43 | 11 → 0 | 9/10 → 9/10 | 17/5 → 7/0 |

El fallo restante es MW-scroll-text con la semilla 1 en las tres estrategias (no relacionado con refs; las políticas no piden `valueMaxChars`). Sin `STALE_REFERENCE` en ninguna tarea con refs de identidad. Es una sola corrida y solo CLI: no sustituye a las tablas de arriba.

## Hallazgos del motor

> **Estado (2026-11-14, spec 005):** E1, E3 y E4 corregidos tras publicar estos resultados; las cifras de abajo son del binario anterior y no se recalcularon. E1: `nameTruncated`/`valueTruncated`/`valueLength`, `fieldsTruncated` y `valueMaxChars` (1–20000). E3: scroll-into-view del ref y `OUT_OF_VIEWPORT` tipado. E4: `wait load` exige primer frame y `screenshot` lo espera hasta 1,5 s. `bench/repro_findings.py` daba entonces NOT-REPRODUCED para E1/E3/E4 y REPRO para E2; tras la spec [007](../specs/done/007-refs-estables-ante-mutaciones.md) (refs ligadas al elemento) da NOT-REPRODUCED para los cuatro. Evidencia: `examples/e2e_s2_gaps005.py`.

Se reproducen con `python3 bench/repro_findings.py` (misma configuración de entorno). Salida en este binario: los cuatro `REPRO`.

| Id | Hallazgo | Reproducción | Impacto en el benchmark |
|---|---|---|---|
| E1 | **Truncado silencioso en snapshot.** `value` se corta a 500 caracteres y `name` a 200 (`crates/nautaz-cef/src/engine.rs`, probe: `.slice(0, 500)` / `.slice(0, 200)`). El nodo no lleva marca de truncado y `snapshot.truncated` es `false`. | MiniWoB scroll-text semilla 1: `snapshot {"scope":"#area","includeValues":true}`; el `value` del textarea mide exactamente 500 y no hay ninguna clave `truncated` en el nodo. | MW-scroll-text falla en B/C/D con la semilla 1: el agente cree tener el texto completo. Un agente no puede distinguir un texto corto de uno cortado. |
| E2 | **(cerrado, spec 007)** **G1 medido: una escritura de atributo renueva todas las refs**, también las de nodos no tocados y las refs sin `revision`. | MiniWoB click-checkboxes: clic por ref en la casilla 1 (el core pone `data-tampered`); el clic por ref en la casilla 2 con la ref anterior da `STALE_REFERENCE`, con y sin `revision`; las refs pasan de `r6,r8,…` a `r32,r39,…`. | Es el gap G1 ya documentado en `docs/gates-s2.md`, no uno nuevo. Aquí cuesta un error y un snapshot extra por clic (B/D) e impide encadenar clics por ref dentro de un `plan`. |
| E3 | **Clic por ref fuera del viewport devuelve `COMMAND_ERROR` genérico** (`Point outside viewport`), sin scroll automático. `touch` sí usa el código tipado `OUT_OF_VIEWPORT`. | T7: `snapshot role=button` → ref con `rect.y=5220` → `click` por ref. | Las políticas hacen `scrollTo` antes (sin errores en las tablas). Un agente no puede distinguir este caso de otros `COMMAND_ERROR` sin leer el mensaje. |
| E4 | **`wait load` puede casar antes del primer frame:** un `screenshot` inmediato en un espacio nuevo da `NO_FRAME`. | 10 espacios nuevos por MCP: `navigate` → `wait load` → `screenshot` sin pausa; 2/10 dieron `NO_FRAME` en la ejecución de verificación. | 14 errores `NO_FRAME` recuperados en A por MCP (por CLI, el arranque del proceso basta como pausa). |

Observaciones de diseño, no bugs: la respuesta de `act` incluye el `status` completo sin opción de recortarlo; MCP no expone F54 `act`, ni `cursor`/registros en `resources`; el inventario de `resources` es acumulativo por espacio entre navegaciones (el benchmark usa un espacio nuevo por ejecución); y el snapshot no enumera elementos sin rol salvo que se filtre por `text` (los enlaces `span.alink` de MiniWoB click-link solo aparecen con `text`).

## Limitaciones

- **Tokenizer proxy.** `o200k_base` no es el tokenizer de Claude; los recuentos reales pueden diferir, sobre todo en JSON y en texto no inglés. Para cifras de Claude, repetir con `anthropic-count-tokens` (ver arriba). Las comparaciones relativas entre estrategias son más robustas que las cifras absolutas.
- **Sin modelo en vivo.** Son políticas scriptadas: miden el coste de una secuencia de llamadas determinada, no cuántas rondas necesitaría un modelo, ni sus errores de razonamiento o sus reintentos. El hook `live_model_policy` está documentado y no se ejecuta.
- **Imágenes estimadas.** Los tokens de imagen usan `ceil(w·h/750)` tras escalar a ≤ 1568 px y ≤ 1,15 MP: es una estimación, no un recuento. Las capturas son del viewport completo de 1280×800 (1366 tokens estimados); un `clip` del área de MiniWoB (160×210) costaría unos 45. A no se optimizó a propósito: es el baseline.
- **Oráculo de A.** En el corpus propio las coordenadas son constantes del layout; en MiniWoB salen de un snapshot fuera de banda. A modela una visión perfecta; un modelo real fallaría o necesitaría más capturas.
- **Contexto fijo separado.** La skill cuenta en CLI y el catálogo en MCP. No se suma un prompt de sistema del host ni el enmarcado de `tool_use`/`tool_result` del proveedor, que añade unos pocos tokens por llamada.
- **Tiempos de una sola máquina** (Linux 6.8, x86_64, 20 CPU, display compartido `:0`, build debug). No son comparables entre máquinas, y el CLI incluye el arranque de un proceso por llamada.
- **MiniWoB:** subconjunto de 10 tareas; límite de episodio de 120 s en lugar de 10 s; contador visual apagado por defecto; semilla = número de corrida (la dispersión mezcla episodio y motor). La recompensa con penalización por tiempo se guarda en el JSON, pero el éxito usa la recompensa bruta.

## Tablas completas

Generadas por `bench/run.py --markdown` en la misma ejecución (sin editar). Celda = mediana (mín–máx); `n/p` = no puntuada.

Tokenizer: `tiktoken:o200k_base`. Celdas: mediana (mín–máx) de 3 corridas.

### Contexto fijo

| Elemento | Bytes | Tokens |
|---|---:|---:|
| skill | 23415 | 6062 |
| catalog | 8830 | 2271 |

### Totales por estrategia y transporte

**Corpus propio: tareas comunes a las cuatro estrategias (T1–T7, T9)**

| Estrategia | Transporte | Tareas | Llamadas | Errores | Éxitos | No puntuadas | Fallos | Tokens salida | Tokens entrada únicos | Entrada acumulada sin caché | Imágenes | Tokens imagen (est.) | Tiempo ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A | cli | 8 | 94 | 0 | 5 | 3 | 0 | 3595 (3572–3645) | 117459 (117445–117501) | 1134525 (1134404–1135016) | 43 | 58738 | 12070 (11225–12164) |
| A | mcp | 8 | 98 (98–100) | 4 (4–6) | 5 | 3 | 0 | 4199 (4192–4302) | 85176 (85169–85224) | 750457 (747488–755085) | 43 | 58738 | 12194 (11986–12584) |
| B | cli | 8 | 53 | 1 | 8 | 0 | 0 | 2496 (2415–2525) | 56371 (56358–56371) | 410766 (410344–410891) | 0 | 0 | 6400 (5801–6889) |
| B | mcp | 8 | 53 | 1 | 8 | 0 | 0 | 2635 (2597–2772) | 24869 (24859–24883) | 175112 (175004–175938) | 0 | 0 | 7516 (7385–7609) |
| C | cli | 8 | 16 | 0 | 8 | 0 | 0 | 1589 (1558–1599) | 56984 (56969–56996) | 161904 (161784–161945) | 0 | 0 | 8843 (8522–8888) |
| C | mcp | 8 | 16 | 0 | 8 | 0 | 0 | 1615 (1609–1629) | 26295 (26287–26303) | 70376 (70356–70421) | 0 | 0 | 7020 (6865–7110) |
| D | cli | 8 | 30 | 0 | 8 | 0 | 0 | 1909 (1900–1956) | 74193 (74185–74260) | 300570 (300486–300920) | 0 | 0 | 11288 (11225–11545) |

**Corpus propio: todas las tareas aplicables (A y B incluyen T8)**

| Estrategia | Transporte | Tareas | Llamadas | Errores | Éxitos | No puntuadas | Fallos | Tokens salida | Tokens entrada únicos | Entrada acumulada sin caché | Imágenes | Tokens imagen (est.) | Tiempo ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A | cli | 9 | 101 | 0 | 6 | 3 | 0 | 3899 (3848–3942) | 128626 (128626–128676) | 1200580 (1200526–1201107) | 45 | 61470 | 14007 (13194–14314) |
| A | mcp | 9 | 105 (105–107) | 4 (4–6) | 5 | 3 | 1 | 4523 (4509–4619) | 90733 (90728–90781) | 781682 (778785–786279) | 45 | 61470 | 14124 (14020–14522) |
| B | cli | 9 | 58 | 1 | 9 | 0 | 0 | 2727 (2631–2751) | 63030 (63021–63032) | 449480 (448989–449578) | 0 | 0 | 8196 (7604–8688) |
| B | mcp | 9 | 58 | 1 | 8 | 0 | 1 | 2882 (2839–3019) | 27518 (27507–27531) | 190708 (190579–191528) | 0 | 0 | 9325 (9199–9534) |
| C | cli | 8 | 16 | 0 | 8 | 0 | 0 | 1589 (1558–1599) | 56984 (56969–56996) | 161904 (161784–161945) | 0 | 0 | 8843 (8522–8888) |
| C | mcp | 8 | 16 | 0 | 8 | 0 | 0 | 1615 (1609–1629) | 26295 (26287–26303) | 70376 (70356–70421) | 0 | 0 | 7020 (6865–7110) |
| D | cli | 8 | 30 | 0 | 8 | 0 | 0 | 1909 (1900–1956) | 74193 (74185–74260) | 300570 (300486–300920) | 0 | 0 | 11288 (11225–11545) |

**MiniWoB++ (10 tareas, semilla = nº de corrida)**

| Estrategia | Transporte | Tareas | Llamadas | Errores | Éxitos | No puntuadas | Fallos | Tokens salida | Tokens entrada únicos | Entrada acumulada sin caché | Imágenes | Tokens imagen (est.) | Tiempo ms |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| A | cli | 10 | 65 (65–66) | 0 | 9 (8–9) | 1 (1–2) | 0 | 2343 (2342–2473) | 121133 (120006–121433) | 761777 (760950–770007) | 38 (37–38) | 51908 (50542–51908) | 8866 (8670–8962) |
| A | mcp | 10 | 65 (65–66) | 0 | 9 (8–9) | 1 (1–2) | 0 | 2653 (2595–2694) | 81800 (80754–82049) | 472863 (466335–479683) | 38 (37–38) | 51908 (50542–51908) | 7728 (7576–7873) |
| B | cli | 10 | 42 (38–51) | 3 (1–6) | 10 (9–10) | 0 | 0 (0–1) | 1714 (1614–2158) | 69997 (69976–72825) | 351596 (325671–443819) | 0 | 0 | 1727 (1599–2011) |
| B | mcp | 10 | 42 (38–51) | 3 (1–6) | 10 (9–10) | 0 | 0 (0–1) | 1957 (1824–2351) | 31291 (31170–33788) | 152324 (141905–207889) | 0 | 0 | 944 (860–1025) |
| C | cli | 10 | 24 (24–26) | 0 | 10 (9–10) | 0 | 0 (0–1) | 1428 (1406–1518) | 70395 (69636–70500) | 226321 (225154–242849) | 0 | 0 | 1225 (1205–1232) |
| C | mcp | 10 | 24 (24–26) | 0 | 10 (9–10) | 0 | 0 (0–1) | 1519 (1478–1605) | 31909 (31198–32074) | 96648 (95432–105306) | 0 | 0 | 801 (778–854) |
| D | cli | 10 | 56 (52–65) | 8 (6–11) | 10 (9–10) | 0 | 0 (0–1) | 2810 (2551–3155) | 85485 (84924–89785) | 510556 (483480–622426) | 0 | 0 | 7816 (7358–8644) |

### Resultados por tarea

#### T1-login — Login con secreto

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 15 | 0 | 571 (556–646) | 1812 (1811–1819) | 7 | 9562 | 17505 (17499–17506) | 183435 (183381–184187) | 1309 / 5620 (5596–5625) | 1803 (1576–1869) |  |
| A | mcp | 3/3 | 15 (15–17) | 0 (0–2) | 700 (673–718) | 1488 (1487–1516) | 7 | 9562 | 13390 (13386–13412) | 121499 (121044–127165) | 1720 (1720–1922) / 4655 (4655–4799) | 1841 (1806–2046) | errores: `NO_FRAME` |
| B | cli | 3/3 | 7 | 0 | 334 (327–334) | 1059 (1056–1066) | 0 | 0 | 7186 (7184–7192) | 54347 (54343–54352) | 795 / 3334 (3327–3356) | 1038 (827–1166) |  |
| B | mcp | 3/3 | 7 | 0 | 373 (366–387) | 906 | 0 | 0 | 3244 (3243–3246) | 23589 (23553–23661) | 982 / 2894 | 1311 (1285–1326) |  |
| C | cli | 3/3 | 2 | 0 | 233 (227–235) | 1168 | 0 | 0 | 7295 (7293–7296) | 20341 (20323–20344) | 683 / 3727 | 1431 (1404–1436) |  |
| C | mcp | 3/3 | 2 | 0 | 237 (237–239) | 1121 | 0 | 0 | 3458 (3458–3460) | 8905 (8905–8914) | 701 / 3593 (3592–3593) | 1290 (1279–1370) |  |
| D | cli | 3/3 | 6 | 0 | 365 (347–371) | 4075 (4057–4084) | 0 | 0 | 10203 (10182–10213) | 58414 (58267–58466) | 946 / 13382 (13382–13394) | 2332 (2208–2354) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T2-search — Buscar y leer top-3 (UC15)

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 0/3 (3 n/p) | 11 | 0 | 435 (402–446) | 1181 (1181–1189) | 5 | 6830 | 14135 (14132–14144) | 117267 (117023–117406) | 954 / 3612 (3587–3612) | 1894 (1839–1955) |  |
| A | mcp | 0/3 (3 n/p) | 13 (11–13) | 2 (0–2) | 500 (487–552) | 973 (951–991) | 5 | 6830 | 10132 (10114–10153) | 76341 (70715–76827) | 1459 (1257–1459) / 3036 (2892–3036) | 1890 (1821–2100) | errores: `NO_FRAME` |
| B | cli | 3/3 | 7 | 0 | 349 (335–349) | 887 (885–896) | 0 | 0 | 7014 (7011–7024) | 53287 (53215–53343) | 778 / 2731 (2718–2746) | 1370 (1269–1471) |  |
| B | mcp | 3/3 | 7 | 0 | 325 (325–353) | 736 | 0 | 0 | 3064 (3064–3069) | 22195 (22195–22347) | 969 / 2284 | 1533 (1516–1636) |  |
| C | cli | 3/3 | 1 | 0 | 135 (134–136) | 807 | 0 | 0 | 6928 (6928–6930) | 13184 (13183–13189) | 425 / 2510 | 1693 (1610–1697) |  |
| C | mcp | 3/3 | 1 | 0 | 137 (137–140) | 782 (782–784) | 0 | 0 | 3114 (3113–3118) | 5583 (5581–5592) | 434 / 2444 (2443–2446) | 1269 (1267–1473) |  |
| D | cli | 3/3 | 4 | 0 | 258 (238–262) | 3688 (3668–3694) | 0 | 0 | 9813 (9788–9819) | 39159 (39034–39181) | 679 / 11978 (11977–11980) | 2045 (2021–2256) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T3-wizard — Formulario multipaso (select + checkbox)

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 21 | 0 | 787 (766–787) | 2387 (2379–2388) | 10 | 13660 | 22173 (22165–22174) | 305288 (305273–305402) | 1737 / 7361 (7349–7372) | 2455 (2211–2648) |  |
| A | mcp | 3/3 | 23 (21–23) | 2 (0–2) | 908 (825–1009) | 1976 (1948–1978) | 10 | 13660 | 17966 (17945–17976) | 223634 (218559–226148) | 2512 (2310–2512) / 6149 (6005–6149) | 2690 (2471–2694) | errores: `NO_FRAME` |
| B | cli | 3/3 | 10 | 0 | 462 (432–492) | 1593 (1591–1601) | 0 | 0 | 7725 (7720–7727) | 78378 (78250–78610) | 1035 / 4995 (4989–5014) | 1560 (1440–1599) |  |
| B | mcp | 3/3 | 10 | 0 | 489 (459–509) | 1372 | 0 | 0 | 3707 (3705–3709) | 35600 (35413–35732) | 1301 / 4356 | 1381 (1358–1437) |  |
| C | cli | 3/3 | 3 | 0 | 291 (282–294) | 1736 (1736–1739) | 0 | 0 | 7863 (7859–7866) | 28563 (28523–28575) | 823 / 5507 (5507–5516) | 1664 (1462–1674) |  |
| C | mcp | 3/3 | 3 | 0 | 288 (282–300) | 1667 | 0 | 0 | 4000 (3999–4005) | 13240 (13224–13284) | 850 / 5309 (5309–5310) | 1271 (1271–1403) |  |
| D | cli | 3/3 | 7 | 0 | 418 (418–425) | 4428 (4428–4440) | 0 | 0 | 10556 (10556–10568) | 68174 (68174–68253) | 1066 / 14474 (14473–14488) | 2378 (2274–2484) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T4-table — Extracción de tabla

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 0/3 (3 n/p) | 3 | 0 | 133 (124–136) | 212 (206–213) | 1 | 1366 | 7698 (7694–7701) | 26493 (26478–26517) | 289 / 625 (614–625) | 420 (414–519) |  |
| A | mcp | 0/3 (3 n/p) | 3 (3–5) | 0 (0–2) | 147 (141–227) | 146 (145–181) | 1 | 1366 | 3843 (3841–3879) | 11233 (11216–16536) | 372 (372–574) / 425 (425–569) | 479 (466–497) | errores: `NO_FRAME` |
| B | cli | 3/3 | 3 | 0 | 145 (142–148) | 785 (785–789) | 0 | 0 | 6906 (6904–6911) | 25713 (25699–25731) | 366 / 2258 (2255–2263) | 100 (74–500) |  |
| B | mcp | 3/3 | 3 | 0 | 156 (153–165) | 722 | 0 | 0 | 3051 (3050–3054) | 10440 (10430–10470) | 449 / 2071 | 439 (437–442) |  |
| C | cli | 3/3 | 1 | 0 | 104 (102–104) | 836 (836–839) | 0 | 0 | 6959 (6957–6962) | 13186 (13180–13189) | 307 / 2437 (2436–2443) | 658 (646–659) |  |
| C | mcp | 3/3 | 1 | 0 | 103 (101–103) | 814 | 0 | 0 | 3143 (3142–3144) | 5575 (5571–5577) | 316 / 2372 | 421 (415–425) |  |
| D | cli | 3/3 | 1 | 0 | 80 (79–82) | 3876 (3875–3878) | 0 | 0 | 9997 (9995–10001) | 16198 (16194–16206) | 226 / 11592 (11591–11592) | 556 (556–557) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T5-spa — Cambio de ruta SPA

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 0/3 (3 n/p) | 7 | 0 | 270 (263–298) | 627 (623–641) | 3 | 4098 | 10842 (10836–10860) | 64683 (64627–64878) | 652 / 1877 (1865–1887) | 890 (804–992) |  |
| A | mcp | 0/3 (3 n/p) | 7 | 0 | 318 (311–325) | 479 (477–486) | 3 | 4098 | 6903 (6903–6911) | 33983 (33922–34000) | 847 / 1426 | 968 (968–1081) |  |
| B | cli | 3/3 | 6 | 0 | 288 (252–288) | 793 (790–794) | 0 | 0 | 6911 (6908–6914) | 46300 (46141–46303) | 679 / 2403 (2397–2407) | 497 (497–510) |  |
| B | mcp | 3/3 | 6 | 0 | 311 (293–317) | 662 | 0 | 0 | 2991 (2988–2991) | 19388 (19304–19409) | 845 / 2016 | 796 (765–799) |  |
| C | cli | 3/3 | 2 | 0 | 189 (183–193) | 890 | 0 | 0 | 7007 (7005–7010) | 19945 (19930–19960) | 561 / 2743 (2742–2743) | 918 (912–1010) |  |
| C | mcp | 3/3 | 2 | 0 | 195 (185–197) | 846 | 0 | 0 | 3174 (3169–3175) | 8521 (8491–8527) | 579 / 2616 (2615–2616) | 763 (758–769) |  |
| D | cli | 3/3 | 2 | 0 | 158 (154–160) | 2359 (2355–2364) | 0 | 0 | 8479 (8473–8485) | 21882 (21864–21894) | 438 / 7387 (7387–7396) | 913 (905–1025) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T6-consent — Descartar modal de consentimiento

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 7 | 0 | 296 (289–317) | 669 (662–673) | 3 | 4098 | 10885 (10882–10888) | 64833 (64798–64931) | 601 / 2030 (2021–2035) | 837 (808–899) |  |
| A | mcp | 3/3 | 7 | 0 | 309 (295–309) | 512 (511–514) | 3 | 4098 | 6934 (6933–6935) | 33896 (33839–33913) | 792 / 1579 | 792 (791–876) |  |
| B | cli | 3/3 | 8 | 1 | 368 (344–376) | 840 (837–841) | 0 | 0 | 6954 (6953–6958) | 60427 (60332–60511) | 857 / 2647 (2643–2651) | 649 (243–658) | errores: `STALE_REFERENCE` |
| B | mcp | 3/3 | 8 | 1 | 375 (375–431) | 664 | 0 | 0 | 2986 (2986–2993) | 25546 (25546–25861) | 1073 / 2144 | 493 (484–507) | errores: `STALE_REFERENCE` |
| C | cli | 3/3 | 3 | 0 | 251 (239–254) | 954 (954–957) | 0 | 0 | 7068 (7065–7073) | 27030 (26994–27053) | 710 / 3046 (3046–3054) | 636 (631–643) |  |
| C | mcp | 3/3 | 3 | 0 | 263 (260–281) | 885 | 0 | 0 | 3212 (3211–3217) | 11768 (11758–11824) | 737 / 2849 (2848–2849) | 461 (449–461) |  |
| D | cli | 3/3 | 3 | 0 | 213 (195–222) | 2408 (2384–2411) | 0 | 0 | 8523 (8494–8530) | 30109 (30005–30149) | 575 / 7888 (7887–7906) | 863 (858–948) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T7-long — Página larga con scroll

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 19 | 0 | 653 (653–691) | 1639 (1633–1640) | 9 | 12294 | 20052 (20047–20053) | 254994 (254961–255335) | 1500 / 4945 (4930–4956) | 2024 (1938–2162) |  |
| A | mcp | 3/3 | 19 (19–21) | 0 (0–2) | 861 (766–882) | 1222 (1222–1252) | 9 | 12294 | 15849 (15844–15876) | 177101 (176113–183578) | 2015 (2015–2217) / 3712 (3712–3856) | 1801 (1767–1813) | errores: `NO_FRAME` |
| B | cli | 3/3 | 6 | 0 | 279 (273–279) | 571 (570–575) | 0 | 0 | 6691 (6690–6696) | 45653 (45620–45671) | 677 / 1789 (1786–1795) | 576 (180–608) |  |
| B | mcp | 3/3 | 6 | 0 | 314 (290–320) | 439 | 0 | 0 | 2770 (2766–2771) | 18791 (18679–18819) | 839 / 1406 | 472 (467–476) |  |
| C | cli | 3/3 | 2 | 0 | 194 (190–198) | 668 | 0 | 0 | 6788 (6787–6791) | 19610 (19601–19625) | 559 / 2130 | 588 (584–700) |  |
| C | mcp | 3/3 | 2 | 0 | 196 (194–200) | 624 | 0 | 0 | 2954 (2953–2956) | 8177 (8171–8189) | 577 / 2004 (2003–2004) | 448 (439–448) |  |
| D | cli | 3/3 | 3 | 0 | 197 (185–197) | 1738 (1730–1741) | 0 | 0 | 7860 (7847–7863) | 28758 (28698–28767) | 515 / 5665 (5663–5669) | 615 (614–720) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### T8-resources — Diagnóstico de recursos JS/CSS (UC08)

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 7 | 0 | 297 (276–304) | 2316 (2306–2318) | 2 | 2732 | 11175 (11167–11181) | 66091 (66001–66176) | 661 / 7359 (7359–7386) | 1969 (1937–2150) |  |
| A | mcp | 0/3 | 7 | 0 | 317 (310–331) | 489 (488–489) | 2 | 2732 | 5557 (5557–5559) | 31225 (31194–31297) | 860 / 1477 | 1939 (1930–2035) |  |
| B | cli | 3/3 | 5 | 0 | 226 (216–231) | 534 | 0 | 0 | 6661 (6659–6663) | 38687 (38645–38714) | 550 / 1633 (1631–1634) | 1799 (1796–1803) |  |
| B | mcp | 0/3 | 5 | 0 | 247 (242–247) | 311 | 0 | 0 | 2648 (2648–2649) | 15590 (15575–15596) | 669 / 942 | 1814 (1809–1925) |  |
| C | cli | n/a | | | | | | | | | | | resources no es un paso de plan ni una acción de act |
| C | mcp | n/a | | | | | | | | | | | resources no es un paso de plan ni una acción de act |
| D | cli | n/a | | | | | | | | | | | resources no es un paso de plan ni una acción de act |
| D | mcp | n/a | | | | | | | | | | | resources no es un paso de plan ni una acción de act |

#### T9-iframe — Formulario dentro de iframe

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 11 | 0 | 431 (420–442) | 1225 (1220–1229) | 5 | 6830 | 14177 (14174–14183) | 117290 (117163–117302) | 963 / 3788 (3778–3792) | 1533 (1419–1552) |  |
| A | mcp | 3/3 | 11 | 0 | 484 (462–484) | 991 (977–991) | 5 | 6830 | 10151 (10139–10154) | 70582 (70492–70694) | 1266 / 3084 | 1722 (1633–1751) |  |
| B | cli | 3/3 | 6 | 0 | 274 (274–292) | 850 | 0 | 0 | 6973 (6973–6975) | 46566 (46566–46643) | 667 / 2681 (2679–2681) | 724 (720–816) |  |
| B | mcp | 3/3 | 6 | 0 | 308 (296–314) | 722 | 0 | 0 | 3055 (3053–3055) | 19707 (19651–19728) | 829 / 2305 | 1018 (1013–1120) |  |
| C | cli | 3/3 | 2 | 0 | 194 (188–196) | 950 | 0 | 0 | 7074 (7070–7075) | 20040 (20019–20046) | 549 / 3028 (3028–3029) | 1135 (1125–1336) |  |
| C | mcp | 3/3 | 2 | 0 | 192 (190–196) | 906 | 0 | 0 | 3236 (3235–3239) | 8589 (8583–8604) | 567 / 2901 (2900–2901) | 979 (883–985) |  |
| D | cli | 3/3 | 4 | 0 | 243 (243–255) | 2673 (2670–2685) | 0 | 0 | 8793 (8791–8809) | 38021 (38014–38095) | 669 / 8892 (8885–8896) | 1543 (1404–1625) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-click-button — MiniWoB++ click-button

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 3 | 0 | 112 (103–118) | 380 (374–382) | 2 | 2732 | 9226 (9220–9229) | 30893 (30885–30925) | 226 (225–226) / 1146 (1131–1157) | 444 (443–447) |  |
| A | mcp | 3/3 | 3 | 0 | 124 (112–124) | 322 (307–323) | 2 | 2732 | 5373 (5362–5377) | 15628 (15608–15647) | 309 (308–309) / 956 (933–967) | 392 (385–405) |  |
| B | cli | 3/3 | 2 | 0 | 83 (77–89) | 406 (313–562) | 0 | 0 | 6516 (6430–6675) | 19070 (18935–19400) | 188 / 1224 (966–1719) | 66 (66–67) |  |
| B | mcp | 3/3 | 2 | 0 | 93 (87–97) | 363 (267–519) | 0 | 0 | 2686 (2587–2843) | 7669 (7471–7990) | 242 / 1100 (833–1595) | 39 (27–39) |  |
| C | cli | 3/3 | 2 | 0 | 101 (99–105) | 461 (365–617) | 0 | 0 | 6572 (6477–6732) | 19151 (18977–19484) | 250 / 1398 (1131–1893) | 66 (58–67) |  |
| C | mcp | 3/3 | 2 | 0 | 109 (105–111) | 418 (322–574) | 0 | 0 | 2739 (2646–2897) | 7728 (7566–8052) | 288 / 1275 (1008–1770) | 39 (28–41) |  |
| D | cli | 3/3 | 2 | 0 | 97 (93–101) | 905 (807–1057) | 0 | 0 | 7021 (6922–7170) | 19617 (19426–19904) | 229 / 2857 (2591–3353) | 289 (279–296) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-click-link — MiniWoB++ click-link

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 3 | 0 | 97 (91–112) | 321 (317–328) | 2 | 2732 | 9164 (9160–9171) | 30762 (30719–30787) | 225 (225–226) / 958 (947–960) | 423 (413–432) |  |
| A | mcp | 3/3 | 3 | 0 | 115 (115–121) | 254 (254–259) | 2 | 2732 | 5307 (5306–5313) | 15481 (15480–15511) | 308 (308–309) / 760 (757–761) | 379 (378–380) |  |
| B | cli | 3/3 | 2 | 0 | 89 (85–100) | 353 (348–361) | 0 | 0 | 6472 (6462–6472) | 19060 (19052–19093) | 203 (202–206) / 1100 (1089–1104) | 67 (66–67) |  |
| B | mcp | 3/3 | 2 | 0 | 93 (89–98) | 310 (305–315) | 0 | 0 | 2633 (2623–2635) | 7632 (7600–7638) | 257 (256–260) / 971 (965–976) | 28 (25–31) |  |
| C | cli | 3/3 | 2 | 0 | 102 (99–109) | 411 (403–413) | 0 | 0 | 6522 (6516–6522) | 19123 (19117–19124) | 265 (264–268) / 1271 (1269–1274) | 67 (66–70) |  |
| C | mcp | 3/3 | 2 | 0 | 115 (111–122) | 365 (360–370) | 0 | 0 | 2690 (2682–2692) | 7706 (7698–7733) | 303 (302–306) / 1145 (1140–1151) | 28 (25–29) |  |
| D | cli | 3/3 | 2 | 0 | 101 (100–101) | 848 (847–854) | 0 | 0 | 6962 (6961–6968) | 19567 (19563–19580) | 244 (243–247) / 2711 (2704–2723) | 286 (285–295) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-enter-text — MiniWoB++ enter-text

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 7 | 0 | 244 (243–264) | 895 (892–907) | 4 | 5464 | 12475 (12473–12490) | 75241 (75236–75427) | 531 (531–533) / 2725 (2717–2753) | 869 (861–893) |  |
| A | mcp | 3/3 | 7 | 0 | 285 (270–305) | 745 (744–747) | 4 | 5464 | 8536 (8535–8538) | 44490 (44427–44595) | 722 (722–724) / 2277 (2276–2285) | 752 (743–757) |  |
| B | cli | 3/3 | 3 | 0 | 135 (126–136) | 536 (536–540) | 0 | 0 | 6656 (6652–6661) | 25810 (25776–25828) | 293 (292–294) / 1668 (1667–1686) | 94 (85–95) |  |
| B | mcp | 3/3 | 3 | 0 | 143 (138–149) | 471 (468–471) | 0 | 0 | 2797 (2795–2799) | 10522 (10511–10541) | 372 (371–373) / 1482 (1470–1490) | 49 (48–49) |  |
| C | cli | 3/3 | 2 | 0 | 119 (118–124) | 588 (588–591) | 0 | 0 | 6706 (6705–6711) | 19280 (19276–19300) | 303 (302–304) / 1848 (1840–1848) | 69 (62–72) |  |
| C | mcp | 3/3 | 2 | 0 | 126 (124–131) | 545 | 0 | 0 | 2872 (2871–2874) | 7856 (7850–7869) | 341 (340–342) / 1716 (1716–1723) | 35 (31–40) |  |
| D | cli | 3/3 | 6 | 1 | 285 (285–292) | 2377 (2377–2384) | 0 | 0 | 8494 (8494–8502) | 51856 (51856–51906) | 712 (711–713) / 7631 (7629–7653) | 857 (846–876) | errores: `STALE_REFERENCE` |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-login-user — MiniWoB++ login-user

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 11 | 0 | 405 (384–450) | 1479 (1477–1492) | 6 | 8196 | 15805 (15802–15816) | 133835 (133651–134076) | 839 (836–840) / 4602 (4594–4617) | 1419 (1389–1427) |  |
| A | mcp | 3/3 | 11 | 0 | 459 (458–470) | 1237 (1236–1238) | 6 | 8196 | 11771 | 87190 (87119–87195) | 1138 (1135–1139) / 3890 | 1206 (1179–1207) |  |
| B | cli | 3/3 | 4 | 0 | 161 (153–180) | 934 (934–941) | 0 | 0 | 7058 (7056–7069) | 33643 (33612–33734) | 398 (395–399) / 2950 (2950–2969) | 136 (126–156) |  |
| B | mcp | 3/3 | 4 | 0 | 195 (182–199) | 847 | 0 | 0 | 3184 (3180–3185) | 14576 (14524–14592) | 502 (499–503) / 2702 | 53 (47–76) |  |
| C | cli | 3/3 | 2 | 0 | 134 (133–139) | 987 (983–990) | 0 | 0 | 7112 (7108–7118) | 19928 (19922–19949) | 356 (353–357) / 3129 (3119–3138) | 77 (75–77) |  |
| C | mcp | 3/3 | 2 | 0 | 141 (140–143) | 940 | 0 | 0 | 3275 (3274–3276) | 8500 (8496–8506) | 394 (391–395) / 2995 (2994–2995) | 52 (46–55) |  |
| D | cli | 3/3 | 10 | 2 | 489 (478–559) | 4577 (4573–4617) | 0 | 0 | 10705 (10699–10752) | 95226 (95115–95886) | 1198 (1195–1199) / 14779 (14772–14791) | 1454 (1433–1458) | errores: `STALE_REFERENCE` |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-choose-list — MiniWoB++ choose-list

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 0/3 (3 n/p) | 1 | 0 | 31 (29–34) | 99 (98–101) | 1 | 1366 | 7578 (7576–7580) | 13720 (13716–13730) | 72 / 291 (289–291) | 200 (195–207) |  |
| A | mcp | 0/3 (3 n/p) | 1 | 0 | 39 (39–40) | 79 (74–79) | 1 | 1366 | 3770 (3764–3771) | 6134 (6127–6137) | 101 / 227 | 174 (170–175) |  |
| B | cli | 3/3 | 3 | 0 | 120 (119–123) | 613 (603–615) | 0 | 0 | 6724 (6714–6727) | 25883 (25865–25899) | 297 (294–303) / 1948 (1937–2075) | 100 (87–106) |  |
| B | mcp | 3/3 | 3 | 0 | 142 (137–143) | 548 (534–550) | 0 | 0 | 2871 (2855–2873) | 10648 (10602–10654) | 376 (373–382) / 1761 (1751–1879) | 40 (39–40) |  |
| C | cli | 3/3 | 2 | 0 | 120 (116–121) | 665 (651–667) | 0 | 0 | 6780 (6765–6780) | 19371 (19360–19383) | 307 (304–313) / 2121 (2111–2239) | 69 (68–74) |  |
| C | mcp | 3/3 | 2 | 0 | 122 (121–134) | 622 (608–624) | 0 | 0 | 2943 (2930–2952) | 7939 (7925–7981) | 345 (342–351) / 1997 (1986–2115) | 32 (32–44) |  |
| D | cli | 3/3 | 3 | 0 | 144 (126–146) | 1110 (1089–1111) | 0 | 0 | 7225 (7199–7227) | 26438 (26343–26441) | 338 (335–344) / 3570 (3560–3689) | 326 (326–341) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-click-checkboxes — MiniWoB++ click-checkboxes

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 7 (3–13) | 0 | 245 (103–445) | 951 (350–1789) | 4 (2–7) | 5464 (2732–9562) | 12534 (9193–17475) | 75494 (30815–167854) | 532 (226–994) / 2825 (1059–5344) | 934 (435–1721) |  |
| A | mcp | 3/3 | 7 (3–13) | 0 | 273 (121–549) | 799 (283–1556) | 4 (2–7) | 5464 (2732–9562) | 8590 (5335–13455) | 44682 (15550–114199) | 723 (309–1347) / 2383 (861–4647) | 775 (384–1468) |  |
| B | cli | 3/3 | 8 (2–17) | 2 (0–5) | 328 (78–680) | 1559 (453–4249) | 0 | 0 | 7680 (6562–10375) | 63633 (19201–155136) | 749 (188–1592) / 4691 (1388–12863) | 271 (67–563) | errores: `STALE_REFERENCE` |
| B | mcp | 3/3 | 8 (2–17) | 2 (0–5) | 368 (94–731) | 1390 (410–3885) | 0 | 0 | 3719 (2732–6218) | 28926 (7800–84068) | 961 (242–2041) / 4217 (1266–11837) | 106 (28–219) | errores: `STALE_REFERENCE` |
| C | cli | 3/3 | 2 | 0 | 121 (102–163) | 917 (512–1666) | 0 | 0 | 7035 (6624–7794) | 19744 (19299–20741) | 299 (250–389) / 2769 (1574–5065) | 75 (66–92) |  |
| C | mcp | 3/3 | 2 | 0 | 133 (104–167) | 871 (465–1623) | 0 | 0 | 3202 (2784–3959) | 8333 (7853–9309) | 337 (288–427) / 2637 (1441–4940) | 44 (41–65) |  |
| D | cli | 3/3 | 8 (2–17) | 2 (0–5) | 380 (94–829) | 3068 (957–7275) | 0 | 0 | 9187 (7068–13402) | 69867 (19729–182250) | 954 (229–2043) / 9701 (3060–22891) | 907 (286–1911) | errores: `STALE_REFERENCE` |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-use-autocomplete — MiniWoB++ use-autocomplete

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 10 | 0 | 375 (355–375) | 1291 (1276–1293) | 5 | 6830 | 14240 (14227–14244) | 114489 (114452–114575) | 833 (833–835) / 3907 (3899–3929) | 1287 (1238–1299) |  |
| A | mcp | 3/3 | 10 | 0 | 384 (374–424) | 1067 (1063–1070) | 5 | 6830 | 10222 (10219–10229) | 71589 (71551–71903) | 1107 (1107–1109) / 3271 (3267–3275) | 1180 (1158–1200) |  |
| B | cli | 3/3 | 9 | 1 | 365 (338–383) | 1579 (1579–1738) | 0 | 0 | 7700 (7696–7858) | 70596 (70331–71284) | 884 (884–886) / 4896 (4880–5381) | 614 (602–614) | errores: `STALE_REFERENCE` |
| B | mcp | 3/3 | 9 | 1 | 418 (409–418) | 1387 (1387–1543) | 0 | 0 | 3716 (3716–3873) | 31887 (31842–32667) | 1125 (1125–1127) / 4348 (4332–4825) | 424 (418–440) | errores: `STALE_REFERENCE` |
| C | cli | 3/3 | 3 | 0 | 209 (203–212) | 1395 (1392–1541) | 0 | 0 | 7515 (7510–7661) | 27340 (27311–27628) | 575 (575–577) / 4364 (4342–4813) | 447 (443–473) |  |
| C | mcp | 3/3 | 3 | 0 | 219 (213–219) | 1327 (1327–1476) | 0 | 0 | 3656 (3654–3806) | 12062 (12042–12363) | 622 (622–624) / 4168 (4156–4625) | 406 (403–409) |  |
| D | cli | 3/3 | 8 | 1 | 388 (372–396) | 3530 (3527–3675) | 0 | 0 | 9649 (9647–9792) | 72575 (72536–73188) | 1001 (1001–1003) / 11437 (11405–11908) | 1246 (1244–1321) | errores: `STALE_REFERENCE` |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-scroll-text — MiniWoB++ scroll-text

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 2/3 (1 n/p) | 10 (3–10) | 0 | 342 (125–372) | 1147 (255–1152) | 6 (2–6) | 8196 (2732–8196) | 15468 (9114–15470) | 121462 (30735–121629) | 771 (241–773) / 3521 (734–3522) | 1458 (464–1477) |  |
| A | mcp | 2/3 (1 n/p) | 10 (3–10) | 0 | 381 (128–421) | 935 (188–937) | 6 (2–6) | 8196 (2732–8196) | 11463 (5253–11465) | 78801 (15431–79062) | 1045 (324–1047) / 2890 (544–2890) | 1269 (422–1289) |  |
| B | cli | 2/3 | 3 | 0 | 130 | 751 (750–778) | 0 | 0 | 6874 (6872–6900) | 26457 (26450–26534) | 313 (311–313) / 2571 (2484–2635) | 106 (96–121) |  |
| B | mcp | 2/3 | 3 | 0 | 147 (141–150) | 682 (681–713) | 0 | 0 | 3016 (3013–3044) | 11200 (11183–11263) | 392 (390–392) / 2376 (2288–2450) | 58 (51–59) |  |
| C | cli | 2/3 | 2 | 0 | 122 (120–126) | 799 (798–830) | 0 | 0 | 6924 (6921–6952) | 19733 (19719–19777) | 323 (321–323) / 2733 (2646–2808) | 82 (63–84) |  |
| C | mcp | 2/3 | 2 | 0 | 128 (126–132) | 756 (755–787) | 0 | 0 | 3089 (3088–3118) | 8305 (8295–8351) | 361 (359–361) / 2611 (2521–2684) | 43 (28–45) |  |
| D | cli | 2/3 | 6 | 1 | 312 (300–324) | 2816 (2806–2874) | 0 | 0 | 8944 (8930–8999) | 53807 (53663–53996) | 753 (751–753) / 9437 (9263–9586) | 856 (836–859) | errores: `STALE_REFERENCE` |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-click-tab — MiniWoB++ click-tab

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 3 | 0 | 106 (100–112) | 354 (349–356) | 2 | 2732 | 9197 (9191–9198) | 30812 (30809–30839) | 225 / 1043 (1042–1052) | 458 (431–462) |  |
| A | mcp | 3/3 | 3 | 0 | 115 (109–118) | 290 (287–295) | 2 | 2732 | 5341 (5337–5342) | 15548 (15532–15561) | 308 / 853 (851–853) | 407 (390–420) |  |
| B | cli | 3/3 | 2 | 0 | 89 (81–89) | 732 (732–736) | 0 | 0 | 6845 (6842–6850) | 19780 (19759–19791) | 191 / 2109 (2109–2117) | 68 (67–69) |  |
| B | mcp | 3/3 | 2 | 0 | 93 (91–97) | 689 | 0 | 0 | 3009 (3008–3011) | 8343 (8337–8355) | 245 / 1985 (1983–1985) | 44 (24–45) |  |
| C | cli | 3/3 | 2 | 0 | 101 (93–107) | 787 | 0 | 0 | 6897 (6893–6900) | 19834 (19810–19852) | 253 / 2283 (2281–2283) | 78 (69–88) |  |
| C | mcp | 3/3 | 2 | 0 | 105 (105–115) | 744 | 0 | 0 | 3062 (3062–3067) | 8402 (8402–8432) | 291 / 2160 (2158–2160) | 42 (34–48) |  |
| D | cli | 3/3 | 2 | 0 | 95 (93–97) | 1228 (1226–1231) | 0 | 0 | 7340 (7335–7342) | 20279 (20262–20280) | 232 / 3715 (3714–3723) | 290 (279–299) |  |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

#### MW-search-engine — MiniWoB++ search-engine

| Estr. | Transp. | Éxito | Llamadas | Errores | Tokens salida | Tokens respuesta | Imágenes | Tokens imagen (est.) | Entrada única | Entrada acumulada | Bytes pet./resp. | Tiempo ms | Notas |
|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---|
| A | cli | 3/3 | 11 (11–14) | 0 | 463 (409–514) | 1406 (1404–1731) | 6 (6–8) | 8196 (8196–10928) | 15735 (15733–18788) | 133775 (133439–187952) | 903 (902–1129) / 4282 (4262–5234) | 1459 (1379–1935) |  |
| A | mcp | 3/3 | 11 (11–14) | 0 | 463 (451–555) | 1179 (1155–1419) | 6 (6–8) | 8196 (8196–10928) | 11715 (11689–14683) | 86927 (86697–129079) | 1206 (1205–1515) / 3572 (3569–4308) | 1229 (1227–1675) |  |
| B | cli | 3/3 | 6 (6–8) | 0 | 263 (256–370) | 1440 (1438–2133) | 0 | 0 | 7568 (7567–8265) | 48172 (48116–65186) | 646 (646–849) / 4340 (4324–6338) | 222 (198–276) |  |
| B | mcp | 3/3 | 6 (6–8) | 0 | 316 (273–401) | 1305 (1301–2005) | 0 | 0 | 3648 (3635–4345) | 21372 (21151–30554) | 808 (808–1065) / 3942 (3940–5983) | 98 (87–98) |  |
| C | cli | 3/3 | 5 (5–7) | 0 | 275 (274–385) | 1549 (1540–2302) | 0 | 0 | 7678 (7669–8432) | 41846 (41822–59123) | 718 (718–983) / 4680 (4668–6877) | 175 (165–225) |  |
| C | mcp | 3/3 | 5 (5–7) | 0 | 291 (282–408) | 1434 (1430–2145) | 0 | 0 | 3770 (3767–4484) | 18799 (18773–28260) | 823 (823–1126) / 4351 (4349–6426) | 76 (72–119) |  |
| D | cli | 3/3 | 9 (9–11) | 1 | 461 (426–552) | 3891 (3883–5092) | 0 | 0 | 10023 (10012–11223) | 81042 (80777–103487) | 1111 (1111–1355) / 12446 (12435–16129) | 1184 (1181–1471) | errores: `STALE_REFERENCE` |
| D | mcp | n/a | | | | | | | | | | | MCP no expone F54 act (la tool `act` reenvía comandos directos) |

