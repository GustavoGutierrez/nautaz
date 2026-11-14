# Gates S2: resultados

> Las secciones "Resumen" a "Gaps" son el registro histórico de la primera ejecución (bugs abiertos). El estado tras las correcciones está en [Resultados tras las correcciones](#resultados-tras-las-correcciones-2026-11-14).

Este documento recoge los gates de `specs/done/003-control-e2e-observabilidad.md` (sección "Gates", UC12–UC15) ejecutados con Chromium real vía CEF. Incluye todos los resultados, también los fallos y los gaps. No hay selección de corridas.

## Versiones y entorno

| Elemento | Valor |
|---|---|
| Commit base | `87da93e` (main), rama `gates-s2` |
| CEF crate | `cef = "=154.5.0"` (`154.5.0+154.0.34`) |
| Binario CEF | `cef_binary_154.0.34+g14c5a08+chromium-154.0.8037.98_linux64_minimal` |
| Build | `cargo build --locked --features cef-engine` (debug) |
| SO | Linux 6.8.0-149-generic x86_64, display existente `:0`, sin Xephyr ni Xvfb |
| Python | 3.10.12, solo stdlib |
| Fecha | 2026-11-14 |

Fuera de alcance: los iframes cross-origin (F24 se desarrollaba en paralelo y no está en el commit base) y los benchmarks de tokens con corpus público.

## Metodología

- Cada gate es un script independiente (`examples/gate_s2_*.py`). Arranca su propio `nautaz serve` con un socket privado bajo `/tmp/nautaz-gate-*`, así como `HOME`, `TMPDIR` y `XDG_*` aislados. El navegador corre con `--service` implícito en `serve` y no abre ventanas.
- Las páginas son fixtures locales servidas en `127.0.0.1` con `http.server`. El servidor WebSocket es RFC 6455 mínimo, escrito con stdlib. No se contacta ningún sitio externo ni se usan credenciales reales; los "secretos" son cadenas sintéticas (`Gx7-NAUTAZ-FAKE-SECRET-91`).
- Los comandos van directos al socket del daemon, con una línea JSON por conexión, igual que `nautaz cli`. El gate de paridad usa además `nautaz cli` y `nautaz mcp` reales.
- Los efectos se verifican desde fuera de Nautaz: cada página reporta sus eventos (`/report?tag=…`) al fixture y se comprueban las peticiones que recibe el servidor (cookies, hits de caché, script del SW). Los efectos no se infieren de la respuesta del motor.
- Clasificación de cada comprobación:
  - **PASS**: se cumple lo esperado.
  - **FAIL**: incumple el contrato o la expectativa del gate.
  - **GAP**: limitación conocida o de diseño, documentada, que no se cuenta como éxito.
- Se hicieron 3 corridas completas consecutivas con `gate_s2_all.py --runs 3`. Los resultados son idénticos en las tres, salvo la variación indicada en el gate SPA/WebSocket.

## Comandos exactos

```bash
cargo build --locked --features cef-engine
export LD_LIBRARY_PATH=$PWD/target/debug
export DISPLAY=${DISPLAY:-:1}          # nunca --xephyr
python3 examples/gate_s2_all.py $PWD/target/debug/nautaz --runs 3 --json gates.json
# o un gate concreto (--keep conserva el directorio de sesión)
python3 examples/gate_s2_keyboard.py   $PWD/target/debug/nautaz
python3 examples/gate_s2_parallel.py   $PWD/target/debug/nautaz
python3 examples/gate_s2_search.py     $PWD/target/debug/nautaz
python3 examples/gate_s2_dom.py        $PWD/target/debug/nautaz
python3 examples/gate_s2_spa_ws.py     $PWD/target/debug/nautaz
python3 examples/gate_s2_secrets.py    $PWD/target/debug/nautaz
python3 examples/gate_s2_cancel_lease.py $PWD/target/debug/nautaz
python3 examples/gate_s2_crash.py      $PWD/target/debug/nautaz
python3 examples/gate_s2_parity.py     $PWD/target/debug/nautaz
```

## Resumen (por corrida; 3 corridas idénticas)

| # | Gate | Script | PASS | FAIL | GAP | Veredicto |
|---|---|---|---|---|---|---|
| 1–2 | UC12 teclado + UC13 `NO_TARGET`/`NO_FOCUS` | `gate_s2_keyboard.py` | 22 | 0 | 0 | PASS |
| 3 | UC14 instancias paralelas y aislamiento | `gate_s2_parallel.py` | 24 | 0 | 0 | PASS |
| 4 | UC15 buscar y leer sin capturas | `gate_s2_search.py` | 12 | 0 | 0 | PASS |
| 5 | Refs obsoletas, DOM cambiante, overlays, shadow DOM | `gate_s2_dom.py` | 21 | 4 | 2 | FAIL |
| 6–7 | SPA pushState + WebSocket activo | `gate_s2_spa_ws.py` | 22 (23 en la corrida 3) | 2 | 0 | FAIL |
| 8 | Secretos redactados | `gate_s2_secrets.py` | 18 | 6 | 0 | FAIL |
| 9 | Cancelación y lease | `gate_s2_cancel_lease.py` | 25 | 0 | 0 | PASS |
| 10 | Recuperación tras crash de renderer | `gate_s2_crash.py` | 11 | 1 | 0 | FAIL |
| 11 | Paridad CLI vs MCP | `gate_s2_parity.py` | 18 | 0 | 0 | PASS |
| | **Total por corrida** | | **173–174** | **13** | **2** | |

## Detalle por gate

### 1–2. UC12 / UC13: teclado y acciones sin efecto (22/0/0)

| Comprobación | Resultado |
|---|---|
| `type` en un campo con `autofocus` + `press Enter`, sin ningún clic: aumenta `navigationId`, la URL es `/done?q=…`, el título es el de la página nueva y el servidor recibe el envío | PASS (6) |
| `type` por `ref`+`revision` (foco sin coordenadas) + `act press Enter` con `wait url` | PASS (7) |
| Ningún clic de puntero llega a la página (`detail>0`). El clic sintético de envío implícito (`detail=0`) sobre el botón submit es comportamiento HTML estándar | PASS |
| `click`/`act click` en una zona vacía dan `NO_TARGET`; `type`/`fill`/`clear` sin foco dan `NO_FOCUS` | PASS (5) |
| Tras UC13 no hay clic, `keydown` ni `input`; `navigationId`, URL, valor DOM y `revision` del snapshot quedan iguales | PASS (4) |

### 3. UC14: instancias paralelas (24/0/0)

Dos `serve` arrancan a la vez con perfiles persistentes distintos (A y B) y visitan el **mismo origen**.

| Comprobación | Resultado |
|---|---|
| Ambos quedan listos (aprox. 0,05 s) con `profileName` distintos | PASS (2) |
| Controles positivos en A: la cookie HTTP y JS, localStorage, IndexedDB, Cache API y la registración del SW persisten; la cookie viaja al servidor; la caché HTTP se reutiliza | PASS (11) |
| En B no aparece nada de eso: sin cookie (página y servidor), sin localStorage, IndexedDB ni entrada de Cache API, sin SW registrado ni página controlada, `/cacheable.js` se vuelve a pedir al servidor y `/sw.js` no se pide | PASS (9) |
| Un tercer `serve` sobre el perfil de A falla con `PROFILE_BUSY` y nombra la ruta; A sigue vivo | PASS (3) |

### 4. UC15: buscar y leer (12/0/0)

| Comprobación | Resultado |
|---|---|
| `type` + `Enter` navegan a `/search?q=rust` con el título correcto | PASS |
| Tras `load`, los resultados aún no existen (se renderizan por JS a los 700 ms); `wait text` los espera | PASS (2) |
| Top-3 títulos leídos con `snapshot` (`scope:#results`, `role:link`, `limit:3`) en el orden esperado; `total=4`, `truncated=true`; los snippets se leen en los `listitem` | PASS (5) |
| Consulta sin resultados; el mismo flujo como un `plan` de un paso con `as` | PASS (3) |
| No se envió ningún `screenshot` | PASS |

Observación (no es un fallo): un `wait load` enviado justo después de `press Enter` puede casar con el documento **anterior**, que ya estaba cargado. Hay que esperar antes `wait url` y después `load` o `text`. Conviene documentarlo en `agent-instructions.md`.

### 5. Refs obsoletas, DOM cambiante, overlays y shadow DOM (21/4/2)

| Comprobación | Resultado |
|---|---|
| Una ref de un elemento reemplazado (con o sin `revision`) y una `revision` vieja sobre un elemento vivo dan `STALE_REFERENCE` y no envían el clic; una ref fresca funciona | PASS (6) |
| Ticker cada 100 ms: con `ref`+`revision` da `STALE_REFERENCE` y no envía el clic. La secuencia snapshot→clic inmediato acierta 3–5 de 5 (variable). `wait text` funciona sobre un DOM que cambia | PASS (4) |
| Cualquier mutación del DOM, aunque no tenga relación con el elemento, invalida **todas** las refs, también sin `revision`: el `MutationObserver` vacía el registro. En páginas con tickers, las refs solo valen si la acción llega antes de la siguiente mutación | **GAP** |
| Overlay: el snapshot muestra el botón tapado; los botones `display:none`/`visibility:hidden` no se ofrecen como ref; el clic por coordenadas pasa por hit-test y nunca llega al botón tapado; tras cerrar el modal, el clic por ref llega | PASS (6) |
| **Clic por ref sobre un botón tapado por un overlay**: responde `accepted` con `target: button#under`, pero el evento lo recibe el overlay (`veil`) | **FAIL** (bug B1) |
| Shadow abierto: el snapshot enumera los nodos (`shadow`), y clic y `type` por ref dentro del shadow root funcionan; el snapshot ve el texto actualizado | PASS (5) |
| `wait text` no ve texto dentro del shadow root, ni el inicial ni el añadido después; `wait role+name` no ve el botón del shadow | **FAIL** ×3 (bug B2) |
| `wait selector` no atraviesa shadow roots (`document.querySelector`) | **GAP** |

### 6–7. SPA y WebSocket activo (22/2/0; 23/2/0 en la corrida 3)

| Comprobación | Resultado |
|---|---|
| SPA con pushState: `wait url` y `wait text` ven la ruta nueva y la vista renderizada a los 600 ms; `status.url`/`title` siguen el pushState sin pedir otro documento; `navigationId` pasa de 1 a 2; snapshot, `act click`+`wait text`, `canGoBack`, `back` → `popstate` y la URL anterior funcionan | PASS (13) |
| WebSocket con 1 frame cada 100 ms: `wait load`/`text`/`selector`, eco ida y vuelta, `snapshot` (aprox. 0,02 s), `WAIT_TIMEOUT` limpio, y `act click`+`wait text` por ref (corrida 3) o por punto cuando la ref se invalidó por el DOM que actualiza el WS (corridas 1–2, ver GAP del gate 5) | PASS (8–9) |
| **`act` sin `wait` (frameFresh) en una página que repinta continuamente** da `ACT_TIMEOUT`, tanto con WS como sin él (`setInterval` de 100 ms) | **FAIL** ×2 (bug B3) |
| Controles: `act` sin `wait` en una página estática funciona; `act` con `wait` explícito en una página que repinta funciona | PASS (2) |

El WebSocket **no rompe las esperas**. La causa de B3 es el repintado continuo, no el socket.

### 8. Secretos (18/6/0)

| Superficie | Resultado |
|---|---|
| Respuesta de `fill`, `snapshot` por defecto y `snapshot includeValues` (`password`, `pin` de tipo password y `apitoken` → `[redacted]`; el usuario no sensible se conserva) | PASS (6) |
| `console`: `password=<v>` y `Bearer <v>` se redactan | PASS (3) |
| `console`: `console.log('typed value', v)` y `JSON.stringify({password: v})` muestran el secreto en claro | **FAIL** ×2 (bug B4) |
| `resources`: `password` y `apitoken` se redactan en la query | PASS (3) |
| `resources`: el parámetro `pin=<secreto>` se muestra en claro (el nombre del parámetro no está en la lista sensible) | **FAIL** (B4) |
| `status` (`url`, `requestedUrl`, `navigationEvents`) y `space.list` muestran la URL con `password`, `pin` y `apitoken` **sin redactar** | **FAIL** ×2 (bug B5) |
| `metrics` (`scope:resources`) sin el secreto. Es una prueba débil: PerformanceResourceTiming no incluye el documento de navegación | PASS |
| `plan`: el snapshot guardado con `as` y `steps[]` no filtran; las **`variables` del resultado devuelven el secreto de entrada** | PASS (2) / **FAIL** (bug B6) |
| stderr del daemon (log por defecto) sin el secreto | PASS |

### 9. Cancelación y lease (25/0/0)

| Comprobación | Resultado |
|---|---|
| `wait`, `act` (con lease) y `plan` (con lease) se cancelan desde otro cliente. `cancel` responde en 0,001–0,010 s; los abortos tardan 0,018–0,029 s (`CANCELLED` / `PLAN_CANCELLED`) y los pasos posteriores del plan no se ejecutan | PASS (7) |
| Tras cada cancelación, `status` responde enseguida y el dueño actúa inmediatamente con su token | PASS (9) |
| `cancel` **no** libera el lease: la propiedad sigue en A (`leaseOwner`). B recibe `LEASE_REQUIRED`/`LEASE_BUSY` hasta que A hace `release`; después B reclama y actúa | PASS (6) |
| Un lease con TTL que expira durante una espera cancelada no bloquea; el `cancel` global aborta y la espera siguiente funciona | PASS (4) |

Interpretación: la cancelación **libera el espacio**, que deja de estar ocupado por la operación, pero no el lease. Es el comportamiento esperado de F20/F37, porque el lease se libera de forma explícita o por TTL.

### 10. Crash del renderer (11/1/0)

`navigate chrome://crash` se rechaza con `COMMAND_ERROR` ("Only HTTP(S) without credentials"). Por eso el crash se provoca con `SIGKILL` a los renderers del zygote del propio `serve` del gate. Se identifican por su posición en el árbol (`serve → zygote → zygote sandbox → renderer`, con argv `--type=zygote`), y nunca se toca otro proceso.

| Comprobación | Resultado |
|---|---|
| `chrome://crash` se rechaza con un error tipado; se encuentran los renderers del daemon | PASS (2) |
| **`status` tras matar el renderer sigue en `phase:"loaded"`**, sin marca de crash ni `error` | **FAIL** (bug B7) |
| Con el renderer muerto, `snapshot` da `PROBE_FAILED` tras el timeout del probe de 5 s (no cuelga) y `wait` da `WAIT_TIMEOUT` ("last probe: … timeout"), sin falso positivo | PASS (2) |
| Recuperación: `navigate` se acepta, la página nueva carga, `snapshot`/`wait` funcionan, hay un renderer nuevo, se pueden crear espacios y el daemon sigue vivo | PASS (7) |

### 11. Paridad CLI vs MCP (18/0/0)

El mismo flujo (create, navigate, wait load/selector, snapshot `textbox`, fill por ref, Enter, wait url/text, status, `NO_TARGET`, `NO_FOCUS`, plan, `UNSUPPORTED_CONDITION`, close) da resultados normalizados idénticos paso a paso. La CLI sale con código 0 exactamente cuando `ok:true`, y MCP marca `isError` en los mismos pasos.

## Bugs del motor encontrados (histórico; corregidos, ver abajo)

Todos se reproducen con el script indicado y fallaron en las 3 corridas.

**B1. El clic por ref no hace hit-test.** `RESOLVE_REF_BODY` (`crates/nautaz-cef/src/engine.rs`) calcula el centro del elemento y envía el clic sin comprobar `elementFromPoint`. Con un overlay delante, la respuesta dice `accepted` y `target` = el botón, pero el evento lo recibe el overlay. Se esperaba un error de accionabilidad (p. ej. `NO_TARGET`/obscured, con el elemento que intercepta) o, si no, que el `target` sea honesto.
Reproducción (`gate_s2_dom.py`, página `/overlay`):
1. `snapshot`.
2. `click {ref: <button#under>, revision}`.
3. La respuesta es `ok`, pero el fixture registra `any=veil` y nunca `click=under`.

**B2. `wait text` y `wait role` no ven el shadow DOM abierto.** El snapshot sí lo recorre. `WAIT_TEXT_BODY` usa `document.body.innerText` y `WAIT_ROLE_BODY` usa `document.querySelectorAll`; ninguno de los dos atraviesa shadow roots.
Reproducción (`/shadow`):
1. Haz clic en el botón del shadow root.
2. `snapshot {text:"Shadow clicked"}` encuentra el nodo.
3. `wait {kind:"text", text:"Shadow clicked"}` da `WAIT_TIMEOUT`. Pasa lo mismo con `role:button, name:"Shadow button"`.

**B3. `act` sin `wait` no termina en páginas que repintan continuamente.** El modo `frameFresh` exige 200 ms de estabilidad, que nunca llegan con una animación, un ticker o actualizaciones por WS. Se devuelve `ACT_TIMEOUT` aunque la acción ya se envió, y el error no lleva `actionCompleted`/`effectsMayHaveApplied`.
Reproducción (`gate_s2_spa_ws.py`, `/repaint`, con `setInterval` de 100 ms):
1. `act {action:{kind:"press", key:"Tab"}, timeoutMs:4000}` da `ACT_TIMEOUT`.
2. Con `wait:{kind:"selector"}` funciona.

**B4. La redacción de consola y recursos es heurística por clave.** Un valor secreto se filtra cuando no va como `clave=valor` con una clave de la lista: `console.log('typed value', v)`, `JSON.stringify({password:v})` o el parámetro de query `pin`.
Reproducción (`gate_s2_secrets.py`):
1. `fill` del password por ref.
2. `blur`.
3. Consulta `console` y verás el valor en claro en 2 de los 4 mensajes.
4. Envía el formulario por GET y consulta `resources`: verás `pin=<secreto>`.

Nota: el campo era `type=password`. Una redacción por valor (el host conoce lo que escribió con `fill`/`type` en campos sensibles) lo cubriría.

**B5. `status`/`space.list` muestran URLs sin redactar.** `resources` redacta `password`/`apitoken` en la query, pero `status.url`, `requestedUrl`, `navigationEvents[].url` y `space.list` los devuelven en claro. Hay una incoherencia entre superficies.
Reproducción:
1. Envía `/login` por GET.
2. `status {space}`: `url` contiene `password=Gx7-…`.

**B6. `plan` devuelve las variables de entrada en el resultado.** Las `variables` incluyen los valores pasados, y el protocolo no tiene una variable marcada como secreta (a diferencia del runner Gherkin, que sí redacta).
Reproducción: `plan {variables:{password:"<s>"}, steps:[{op:"fill", ref, text:"${password}"}]}` → `result.variables.password == "<s>"`.

**B7. Un crash del renderer no se refleja en el estado.** No hay manejo de `OnRenderProcessTerminated`: tras el `SIGKILL`, `status.phase` sigue en `loaded` con el título y la URL viejos. Los probes fallan solo por timeout (5 s). La recuperación con `navigate` funciona.
Reproducción (`gate_s2_crash.py`):
1. Carga `/a`.
2. Mata con `SIGKILL` los renderers del daemon.
3. `status` sigue en `phase:"loaded"`.
4. `snapshot` da `PROBE_FAILED` a los 5,01 s.

## Gaps (diseño o limitación documentada)

- **G1.** Cualquier mutación del DOM invalida todas las refs (registro global). Esto es coherente con F22, pero hace frágiles las refs en páginas con tickers, WS o animaciones DOM. Una alternativa es invalidar solo las refs cuyo nodo se desconectó o cambió. **Resuelto en la spec 007 (2026-11-14):** ver «Spec 007» más abajo.
- **G2.** `wait selector` no atraviesa shadow roots.
- **G3.** `chrome://crash` no se puede usar (política de URL solo HTTP(S)). Para provocar un crash se necesita una señal externa.
- **Pendiente fuera de este documento:** iframes cross-origin (F24) y benchmarks de tokens/control con corpus público.

## Resultados tras las correcciones (2026-11-14)

Mismo entorno, build `cargo build --locked --features cef-engine` tras `cargo test --locked` (87 raíz + 2 arquitectura + 3 contrato + 12 interfaces + 22 runtime + 3 theme, todas en verde). `gate_s2_all.py --runs 3`: las tres corridas dieron los mismos números.

### Correcciones

| Bug | Corrección |
|---|---|
| B1 | El probe de ref hace hit-test tras resolver el punto: `elementFromPoint` en el documento del elemento (descendiendo shadow roots abiertos) y en cada `<iframe>` same-origin anfitrión. Si el elemento golpeado no es el target ni un descendiente (árbol compuesto), `click`/`hover`/`drag` por ref fallan con **`TARGET_OBSCURED`** (`obscuredBy` con ref/tag/role/name/path y `target`) y no se envía input. Decisión pura `check_ref_hit` con TDD. Las refs de frames cross-origin solo se comprueban dentro de su frame. |
| B2 | `wait text`/`role`/`selector` hacen primero la comprobación barata del documento y, si falla, recorren shadow roots abiertos e iframes same-origin (máx. 64 raíces, 8 niveles), como el snapshot. G2 queda resuelto. |
| B3 | `act` sin `wait` acepta un frame fresco estable 200 ms **o** el primer frame fresco tras un asentamiento máximo de 1 s (`wait.stable:false`, `maxSettleMs`). `ACT_TIMEOUT` solo si no llega ningún frame fresco. Todo error posterior a enviar la acción lleva `actionApplied:true` y `effectsMayHaveApplied:true`. Máquina de estados pura `FrameSettle` con TDD. |
| B4 | Redacción por valor: lo escrito con `type`/`fill` en un campo sensible (el target marca `sensitive:true`) y las variables de `plan` con nombre sensible se guardan en memoria por espacio (máx. 32 valores, ≥4 bytes, borrados al cerrar el espacio). Se eliminan en forma cruda, URL-encoded (`+` y `%20`) y JSON-escapada al ingresar en consola/recursos, en `status`, y en una pasada final sobre **toda** respuesta y error del motor (unión de los espacios vivos) y sobre `timeline.json` al exportar evidencia. Lista de parámetros sensibles ampliada (`pin`, `otp`, `pwd`, `pass*`, `sid`, `jwt`, `cvv`, `credential`, `signature`…; los cortos solo como inicio de segmento: `shipping` se conserva) y fragmentos `#k=v` redactados. |
| B5 | `status.url`, `requestedUrl`, `redirects`, `navigationEvents[].url`, URLs de diálogos/popups, `space.list`, la URL de `wait` y la de `consentEvents` pasan por la misma redacción que `resources`. Las URLs sin query/fragmento/userinfo quedan byte a byte iguales: los fixtures de contrato de `status` no cambian. El estado interno conserva la URL real para `wait url`. |
| B6 | `plan.variables` devuelve `[redacted]` para variables de entrada con nombre sensible; las no sensibles y las producidas con `as` se devuelven igual, así que `e2e_s2_plan.py`/`e2e_s2_mcp.py` no cambian. |
| B7 | `on_render_process_terminated` pone `phase:"crashed"`, `error:"RENDERER_CRASHED: <estado> (<código>)"` y un evento `fail`. Probes, `wait` (de cualquier tipo), el asentamiento de `act` y `press` fallan al instante con **`RENDERER_CRASHED`**; `navigate`/`reload` recuperan. La UI desktop muestra "Renderer caído". |
| Lease | **Decisión: `cancel` no libera el lease.** UC11 pide "liberar lease", pero `cancel` es un canal prioritario sin autenticar: si liberase el lease, cualquier cliente podría quitarle el espacio a su dueño, lo que rompe F20. La cancelación libera el espacio (la operación termina en ~0,02 s) y el dueño libera con `space.release` justo después, sin esperar. |

### Cambios en los scripts de gate

- `gate_s2_dom.py`: nueva comprobación de que el clic por ref tapado devuelve `TARGET_OBSCURED` con `obscuredBy.path == "div#veil"` y que no llega ningún evento a la página. En la corrida `--runs 3` la comprobación buscaba `obscuredBy` dentro de `details`, pero el daemon aplana `details` en el objeto de error: falló 3/3 aunque la respuesta era correcta. Se corrigió la lectura y el gate se volvió a ejecutar 3 veces aparte (27/0/1 en las tres).
- `gate_s2_crash.py`: nueva comprobación de que el probe falla en menos de 1 s con `RENDERER_CRASHED` (antes solo se exigía que no colgara más de 6,5 s).
- Ninguna expectativa existente se relajó.

### Resumen (por corrida; 3 corridas idénticas)

| # | Gate | PASS | FAIL | GAP | Veredicto |
|---|---|---|---|---|---|
| 1–2 | UC12/UC13 teclado | 22 | 0 | 0 | PASS |
| 3 | UC14 paralelas | 24 | 0 | 0 | PASS |
| 4 | UC15 buscar y leer | 12 | 0 | 0 | PASS |
| 5 | Refs, DOM cambiante, overlays, shadow | 27 | 0 | 1 | PASS (G1 sigue como GAP) |
| 6–7 | SPA + WebSocket | 24 | 0 | 0 | PASS |
| 8 | Secretos | 24 | 0 | 0 | PASS |
| 9 | Cancelación y lease | 25 | 0 | 0 | PASS |
| 10 | Crash del renderer | 13 | 0 | 0 | PASS |
| 11 | Paridad CLI vs MCP | 18 | 0 | 0 | PASS |
| | **Total por corrida** | **189** | **0** | **1** | |

Gate 5 en la corrida `--runs 3`: 26/1/1, con el fallo de lectura del script explicado arriba. Tras corregirlo: 27/0/1 en 3 corridas sueltas.

Regresiones con el mismo binario: `e2e_s2.py` 171/171, `e2e_s2_evidence.py` 21/21, `e2e_s2_plan.py` 12/12, `e2e_s2_mcp.py` 33/33, `e2e_s2_observability.py` 15/15 (en esta corrida el error JS no capturado no llegó: GAP conocido, ver Slice J), `e2e_s2_cancel.py` 13/13 y `smoke.py` PASS.

### B8: snapshot incompleto en sitios reales (2026-11-14)

En DuckDuckGo (1280x800) `snapshot {role:"combobox"}` devolvía 0 nodos y los títulos y enlaces de resultados no aparecían, aunque `wait text` los encontraba y un clic por coordenadas daba foco al buscador. **Causa:** el `maxDepth` por defecto era 8 y el recorrido podaba los subárboles más profundos sin avisarlo (`truncated:false`). El buscador está a profundidad 13 y los `h2`/enlaces de resultados a 12–14. Había un segundo corte: el probe solo recogía los primeros 500 nodos (y 120 KB), así que `total` era la cifra ya recortada (307 con `limit:300`) y `cursor` no llegaba más allá. **Corrección:** `maxDepth` vale 32 por defecto. Un corte por profundidad devuelve `depthTruncated:true` y `truncated:true`. El probe devuelve la ventana `[cursor, cursor+limit)` y cuenta todas las coincidencias, así que `total` es real. El filtro del probe es el mismo que el del host (rol y texto recortados, texto contra `name`). Con `crossOriginFrames` se sigue paginando en el host. Lógica pura (`SnapshotScan`, `build_snapshot_window`, `probe_window`) con TDD. Fixture offline `examples/e2e_s2_snapshot_realsite.py` (11/11; falla con el código anterior). En vivo tras el fix: combobox `textarea` "Buscar con DuckDuckGo" a profundidad 13, 13 headings con los títulos de resultados, 71 enlaces y `total` 488 en la portada. Regresiones: `e2e_s2.py` 171/171, `e2e_s2_frames.py` 25/25 y gates 189/0/1.

### Spec 007: refs estables (G1 cerrado, 2026-11-14)

Las refs quedan ligadas a la identidad del elemento (`WeakRef` en el registro del probe): sin `revision` siguen valiendo mientras el elemento siga conectado al mismo documento vivo, aunque la página o el propio elemento muten; eliminado, reemplazado (sin rebind), navegación o frame desaparecido → `STALE_REFERENCE` sin input. `revision` es el modo estricto (cualquier mutación → stale). Los números de ref no se repiten entre documentos del espacio. `gate_s2_dom.py`: el GAP del ticker pasa a check («ref without revision stays actionable while unrelated DOM mutates (G1)»).

Build `cargo build --locked --features cef-engine` tras `cargo test --locked` (193 = 99 raíz + 2 arquitectura + 3 contrato + 13 interfaces + 24 protocolo + 49 runtime + 3 theme). `gate_s2_all.py --runs 1`: **190 PASS / 0 FAIL / 0 GAP** (gate 5: 28/0/0). Mismo binario: `e2e_s2_refs007.py` 78/78, `e2e_s2.py` 171/171, `e2e_s2_frames.py` 25/25 (un check actualizado a la regla nueva), `e2e_s2_plan.py` 12/12, `e2e_s2_evidence.py` 21/21; `bench/repro_findings.py`: E1–E4 NOT-REPRODUCED.

### Lo que queda

- Valores secretos de menos de 4 bytes no se rastrean por valor (solo se redactan por nombre de clave). Un secreto escrito en un campo no reconocido como sensible tampoco se rastrea. Las variables de `plan` sensibles se reconocen solo por su nombre.
- El hit-test de B1 no se aplica a un `<iframe>` cross-origin tapado en el documento padre. Scroll-into-view: resuelto el 2026-11-14 (spec 005): un ref del frame principal fuera del viewport se desplaza al centro antes del clic/hover/drag/touch (`target.scrolledIntoView:true`, `examples/e2e_s2_gaps005.py`); los refs de frames cross-origin no se desplazan.
- G3 (`chrome://crash` vetado por la política de URL) sigue igual. El crash se provoca con `SIGKILL`.
- Benchmarks de tokens/control con corpus público: pendientes.
