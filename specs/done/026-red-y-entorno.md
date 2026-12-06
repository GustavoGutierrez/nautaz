# 026 — Red y entorno: interceptación, emulación ampliada, MCP, HAR y traza

> **Estado:** done — 2026-12-06 — cerrada con evidencia automática tras fusionar en `develop` (merge `e0f267b`, con la 025): `route`, emulación de red/CPU/geolocalización/permisos, `har`, `trace`, MCP (D6) y distintivo «Red simulada» en Linux (CEF 154). `cargo test --locked` 629, `e2e_s3_network.py` 56/0/1 (GAP = `fetch` de *service worker*, R13 medido), `e2e_s3_network_window.py` 6/6, `e2e_s2_mcp.py --headless` 58/58 (catálogo 13 589 B, tope 14 000), `e2e_s2.py --headless` 171/171, `e2e_s2_emulation.py` 17/17, `e2e_s3_expect.py` 77/0, `e2e_s3_gherkin025.py` 23/23, `e2e_s2_gherkin.py` 14/14, `check_examples.py` 0 fallos, `scripts/audit.sh` limpio. Seguimiento (D5, P1, P6, P7, carpetas/retención de HAR y trazas, *service workers*, icono) en [`backlog/032`](../backlog/032-red-y-entorno-seguimiento.md).

## Problema

1. **Sin interceptación.** Cada petición pasa por `NavigationPolicy::resource_request_handler`
   y `ResourcePolicy` (`crates/nautaz-cef/src/engine.rs`), pero solo para **registrar**
   (`ResourceRecord`, `network.start/responded/finish`): `on_before_resource_load` devuelve
   siempre `ReturnValue::CONTINUE` y no se implementa `resource_handler` (el
   `GetResourceHandler` de CEF). Un agente no puede simular un backend caído, bloquear un
   tercero lento ni probar un error 500 sin tocar el servidor.
2. **Emulación incompleta.** `emulation` (`Command::Emulation` en
   `crates/nautaz-protocol/src/command.rs`, `apply_emulation` en `engine.rs`) cubre DPR, UA,
   idioma, zona horaria, esquema de color, movimiento reducido y táctil por DevTools
   (`devtools_execute`). Falta red lenta/sin conexión, CPU lenta, geolocalización y permisos.
   El `PermissionHandler` del motor (`PermissionPolicy`) **deniega todo** prompt de permisos.
3. **Huecos en MCP.** La skill lo dice: «`policy`, `consent`, `emulation`, `crux`, `record`,
   `cancel`, leases … not in MCP: `nautaz cli` on the same daemon»
   (`skills/nautaz-browser/SKILL.md`). Un agente que solo tiene MCP no puede grabar, emular un
   móvil ni permitir descargas.
4. **Sin exportación estándar.** `resources` (F26) guarda hasta 2 000 registros por espacio
   (`MAX_RESOURCES`, `nautaz-protocol/src/observe.rs`) pero no hay HAR; `metrics` (F33) da Web
   Vitals de laboratorio pero no una traza de rendimiento para ver tareas largas.

Comparables: Playwright MCP (`browser_route`, `browser_network_state_set`), Chrome DevTools MCP
(`emulate`, `performance_start_trace`/`performance_stop_trace`, `mock_network`), agent-browser
(`network route`, `har start/stop`, `set geo`, `set offline`).

## Objetivo

- Reglas de red por espacio (`route`): abortar, responder con datos propios o continuar
  cambiando cabeceras; opt-in por `policy`, con lease, registradas en la evidencia y visibles en
  `status`.
- `emulation` ampliada: condiciones de red y modo sin conexión, CPU, geolocalización y
  permisos.
- MCP para `emulation`, `record`, `policy` y `route`; criterio explícito para lo que queda fuera.
- `har` (export HAR 1.2 sin cuerpos por defecto) y `trace` (traza de Chromium con resumen).

## Alcance / no alcance

Dentro: comando `route`, campos nuevos de `policy` y `emulation`, comandos `har` y `trace`,
pasos de plan (`route`, `emulation`), MCP, evidencia, `status`, capacidades, documentación de la
skill, E2E.

Fuera:

- Modificar cuerpos de respuestas reales en tránsito (solo `fulfill` con un cuerpo propio).
- Interceptar WebSocket, WebRTC o tráfico de *service workers* que CEF no entregue al
  `RequestHandler` del navegador (riesgo, R13).
- Cuerpos de respuesta en HAR por defecto (opt-in acotado: P3).
- Perfiles de red predefinidos de terceros con nombre comercial; se definen los nuestros.
- `consent` y `cancel` por MCP (ver D6).

## Estado actual verificado

| Pieza | Dónde | Hecho |
| --- | --- | --- |
| Registro de peticiones | `engine.rs` `NavigationPolicy` (`wrap_request_handler!`) y `ResourcePolicy` (`wrap_resource_request_handler!`) | `on_before_resource_load` → `CONTINUE`; `on_resource_redirect`/`on_resource_response`/`on_resource_load_complete` actualizan `ResourceBuffer` |
| Registro | `observe.rs` `ResourceRecord` | `id`, `url` (redactada), `method`, `resourceType`, `mime`, `status`, `error`, `initiator`, `startedAtMs`, `durationMs`, `receivedBytes`, `cacheControl`/`expires`/`age`, `redirects`, `mainFrame`, `xRobotsTag`, `isNavigation`, `completed`; **sin** cabeceras completas ni tiempos por fase ni cuerpos |
| Emulación | `engine.rs` `apply_emulation`, `devtools_execute` (`execute_dev_tools_method`, sin esperar respuesta), `settle_devtools` | DevTools `Emulation.*` y `Network.setExtraHTTPHeaders` |
| DevTools con respuesta | `engine/canopy.rs` `DevTools::call` | espera el resultado; no escucha eventos (`on_dev_tools_event`) |
| Permisos | `engine.rs` `PermissionPolicy::on_show_permission_prompt` | `DENY` siempre |
| Políticas | `Command::Policy` | `dialogs`, `dialogTimeoutMs`, `popups`, `downloads` (deny por defecto, `POLICY_DENY`), límites de descarga; con lease |
| MCP | `nautaz-interfaces/src/mcp.rs` (`map_workspace`/`observe`/`act`/`run`/`inspect`), `mcp/catalog.rs` | ni `emulation`, ni `policy`, ni `record`, ni `consent`, ni `cancel`, ni `claim`/`release`; presupuesto del catálogo ≤ 13 000 B (test), hoy ~12 631 B |
| Cancelación por MCP | comentario en `mcp.rs` | el servidor es secuencial y no lee stdin durante una llamada: no puede reenviar `notifications/cancelled` |

## Spikes con CEF 154 (2026-12-06)

Hechos medidos antes de implementar; cambian el diseño donde se indica.

- **P4, permisos.** `Browser.grantPermissions` por la sesión DevTools de la página no llega al
  `RequestContext` en memoria de cada espacio (sin efecto en la página). Lo que sí funciona por
  espacio es `RequestContext::set_content_setting(origen solicitante, origen principal, tipo,
  valor)`: `grant` = `ALLOW`, `deny` explícito = `BLOCK`, ausente = `DEFAULT` (y el *prompt* sigue
  denegando). Se aplica al origen actual al llamar a `emulation` y a cada origen en
  `on_before_browse` (antes de que corra ningún script; iframes con su origen y el del documento
  principal); se recuerdan los pares para devolverlos a `DEFAULT` en `reset`. Cámara y micrófono
  pasan además por `on_request_media_access_permission`, que ahora concede solo lo permitido.
- **Geolocalización.** `Emulation.setGeolocationOverride` por la sesión con respuesta. Regla de
  seguridad: coordenadas sin `permissions.geolocation:"grant"` o *grant* sin coordenadas →
  `INVALID_EMULATION` (validado con el estado fusionado). Así la página nunca recibe la posición
  real: Nautaz no la lee ni la expone.
- **P5, traza.** Por la sesión DevTools de la página (`Tracing.start` `ReturnAsStream`,
  observador de eventos registrado al empezar para `Tracing.tracingComplete {stream}`, `IO.read`
  en base64 e `IO.close`). `Tracing` es global en Chromium: recoge todos los procesos, así que
  hay **una traza por proceso** (`TRACE_BUSY` desde cualquier espacio, no por espacio) y el
  resumen filtra por los pid del renderer de la página (`TracingStartedInBrowser`/
  `FrameCommittedInBrowser`). Límite de 60 s desde `tick` (`Tracing.end` sin espera; `stop` lee
  después); cerrar el espacio la descarta. Chromium anida tareas (`ThreadControllerImpl::RunTask`
  dentro de otra): solo cuentan las externas.
- **Route.** La decisión se toma en `NavigationPolicy::resource_request_handler`, con la URL sin
  redactar y antes de registrar el recurso: marca `resources[].route`, añade el evento y pasa la
  acción al `ResourcePolicy`. `continue` cambia cabeceras en `on_before_resource_load`;
  `fulfill`/`abort` devuelven un `ResourceHandler` propio (`abort` con `Response::set_error` y el
  `Errorcode` correspondiente). Medido en E2E: **WebSocket** y los `fetch` de un **service
  worker** no pasan por ahí (no se interceptan); `fetch`/XHR de la página, subrecursos y
  navegaciones sí.
- **`acceptLanguage` sin `userAgent`.** La F29 solo fijaba la cabecera y el locale de `Intl`;
  `navigator.language` seguía siendo el real y delataba la ubicación simulada. Ahora, sin
  `userAgent`, se aplica `Emulation.setUserAgentOverride` con el agente propio del navegador
  (`Browser.getVersion`) y el idioma.
- **Descarga lenta.** Navegar a un `application/octet-stream` es una descarga (denegada por
  defecto) y no mide la red: el E2E mide un `fetch` de 200 KB (real ≈ 0,2 s, `slow3g` ≈ 4,4 s).

Respuestas: P2 perfiles propios (`offline`, `slow3g`, `fast3g`, `none`) y valores numéricos.
P3 sin cabeceras ni cuerpos en v1 (solo cabeceras de caché ya registradas). P4 y P5 arriba.
P1, P6 y P7 siguen abiertas (seguimiento en la [032](../backlog/032-red-y-entorno-seguimiento.md)).

## Diseño

### D1. `route`: interceptación por espacio

```jsonc
// Activar (opt-in, con lease)
{"method":"policy","params":{"space":"S1","routes":"allow","lease":"L"}}

// Añadir reglas
{"method":"route","params":{"space":"S1","lease":"L","action":"add","rule":{
  "url":"https://api.example.test/orders*",       // patrón glob; o "urlRegex"
  "method":"GET",                                  // opcional
  "resourceType":"xhr",                            // opcional, nombres de F26
  "times":1,                                       // opcional; sin límite por defecto
  "abort":"failed"                                 // o "fulfill" o "continue"
}}}
{"method":"route","params":{"space":"S1","lease":"L","action":"add","rule":{
  "url":"*/api/cart","fulfill":{"status":500,"headers":{"content-type":"application/json"},
  "body":"{\"error\":\"boom\"}"}}}}
{"method":"route","params":{"space":"S1","lease":"L","action":"add","rule":{
  "url":"https://cdn.example.test/*","continue":{"headers":{"x-test":"1"}}}}}

{"method":"route","params":{"space":"S1","action":"list"}}             // lectura, sin lease
{"method":"route","params":{"space":"S1","lease":"L","action":"remove","id":"rt3"}}
{"method":"route","params":{"space":"S1","lease":"L","action":"clear"}}
```

- `policy.routes`: `deny` (por defecto) | `allow`. Con `deny`, `route add` → `POLICY_DENY`.
  Volver a `deny` borra las reglas.
- Reglas en orden; gana la primera que coincide (`url` + `method` + `resourceType`). Máx. 32
  reglas por espacio; `body` ≤ 1 MiB (texto UTF-8 o `bodyBase64`); `status` 100..=599;
  cabeceras validadas (sin CR/LF, nombres token HTTP).
- Motor: `on_before_resource_load` consulta las reglas (estado del espacio): `abort` →
  `ReturnValue::CANCEL` con el motivo; `continue` con cabeceras → modifica el `cef::Request` y
  `CONTINUE`; `fulfill` → `resource_handler` devuelve un `ResourceHandler` propio que sirve
  estado, cabeceras y cuerpo. La decisión (coincidencia, `times`, validación) es pura en
  `nautaz-protocol/src/route.rs` (TDD); el motor solo aplica.
- Cada petición interceptada queda en `resources` con `route:{id, action}` y en la evidencia F38
  como evento `route` (id, acción, URL redactada; nunca el cuerpo). Cada `route add/remove/
  clear` es un comando con efectos (`evidence_op_has_effects`) y entra en el plan de
  reejecución sin el cuerpo si supera `MAX_EVIDENCE_ARGS_BYTES`.
- `status.routes`: `{policy:"allow", active:2, hits:5}`; la ventana muestra un distintivo
  «Red simulada» en la cabecera del panel mientras haya reglas (`nautaz-desktop`, misma fila que
  el chip de sesión de la 018).
- Navegaciones del frame principal también se pueden interceptar (`isNavigation`), lo que
  permite páginas sintéticas; `fulfill` de una navegación exige `contentType` explícito.

### D2. `emulation` ampliada

```jsonc
{"method":"emulation","params":{"space":"S1","lease":"L",
  "network":{"offline":false,"latencyMs":150,"downloadKbps":1600,"uploadKbps":750},
  "cpuThrottling":4,
  "geolocation":{"latitude":40.4168,"longitude":-3.7038,"accuracy":50},
  "permissions":{"geolocation":"grant","notifications":"deny","camera":"deny"}}}
// también "network":"offline" | "slow3g" | "fast3g" | "none" (perfiles propios documentados)
```

| Campo | Implementación |
| --- | --- |
| `network` | DevTools `Network.enable` + `Network.emulateNetworkConditions` (`offline`, `latency`, `downloadThroughput`, `uploadThroughput` en bytes/s) |
| `cpuThrottling` (1..=20) | `Emulation.setCPUThrottlingRate` |
| `geolocation` | `Emulation.setGeolocationOverride`; exige `permissions.geolocation:"grant"` |
| `permissions` | política por espacio aplicada en `PermissionPolicy::on_show_permission_prompt` (hoy `DENY` fijo) y, para los permisos que no pasan por ese *prompt*, `Browser.grantPermissions` si CEF lo acepta en la sesión de la página (a verificar, P4). Valores `grant`\|`deny`; por defecto todo `deny` como hoy |

- Mismo modelo que hoy: `reset:true` lo restablece todo; `status.emulation` y
  `capabilities.emulation` informan de los campos nuevos.
- Los métodos `Network.*` se envían por la sesión `DevTools` con respuesta (`engine/canopy.rs`,
  extraída a `engine/devtools.rs`, compartida con la 024) para devolver errores reales en vez de
  `devtools_execute` sin respuesta.
- `metrics` y `trace` indican en su salida la emulación activa (`throttled:true`): las cifras
  emuladas no se confunden con las reales.

### D3. `har`: exportar HAR

```jsonc
{"method":"har","params":{"space":"S1","since":0,"urlContains":"/api/"}}
// → {"path":"<artifacts>/har/<uuid>.har","entries":42,"truncated":false,"bodies":false,"sha256":"…"}
```

- Desde el `ResourceBuffer` existente (sin captura nueva): HAR 1.2 con `log.creator`
  `{name:"Nautaz", version}`, `pages` por `navigationId`, `entries` con método, URL redactada,
  estado, `mimeType`, tamaños, `startedDateTime`, `time` = `durationMs`, redirecciones y
  `_nautaz` (`resourceType`, `route`, `error`). Campos que hoy no se registran (cabeceras
  completas, cookies, `timings` por fase) van vacíos o `-1`, como permite HAR 1.2.
- Serialización pura en `nautaz-protocol/src/har.rs` (TDD); archivo en una carpeta `har`
  (categoría nueva de la retención F47 y de `artifact_dirs`, spec 019) con 0600.
- Lectura sin lease. Ampliación posible (P3): `capture:{headers:true}` en `policy` para
  registrar cabeceras redactadas desde que se activa.

### D4. `trace`: traza de rendimiento

```jsonc
{"method":"trace","params":{"space":"S1","lease":"L","action":"start","categories":"default"}}
{"method":"trace","params":{"space":"S1","lease":"L","action":"stop"}}
// → {"path":"<artifacts>/traces/<uuid>.json","bytes":…,"durationMs":…,
//    "summary":{"longTasks":[{"startMs":…,"durationMs":180,"url":"…"}],
//               "mainThreadMs":{"scripting":…,"rendering":…,"painting":…,"other":…},
//               "layoutShifts":2}}
```

- DevTools `Tracing.start` (`transferMode:"ReturnAsStream"`) / `Tracing.end` + `IO.read`, o
  eventos `Tracing.dataCollected`; ambos requieren ampliar el observador DevTools para eventos
  (`on_dev_tools_event`), hoy solo atiende resultados. Alternativa: la API global de trazas de
  CEF (`begin_tracing`/`end_tracing`), que es de todo el proceso y no por espacio (P5).
- Archivo compatible con el visor de rendimiento de Chrome DevTools/Perfetto; resumen calculado
  en Rust puro (`nautaz-protocol/src/trace_summary.rs`, TDD) sobre los eventos `X`/`B`/`E`.
- Límites: duración máx. 60 s, tamaño máx. 200 MiB, una traza por espacio a la vez
  (`TRACE_BUSY`).

### D5. Plan, evidencia, capacidades

- Pasos de plan: `route` (añadir/quitar/limpiar con la lease del plan) y `emulation`. `har` y
  `trace` quedan fuera de `plan` en v1.
- Evidencia: `route`, `emulation`, `trace start/stop` con efectos; `har` lectura.
- `capabilities.network`: `{routes:true, emulation:{network:true, cpu:true, geolocation:true,
  permissions:[…]}, har:true, trace:true}`.

### D6. Exposición por MCP

| Comando | Herramienta | Motivo |
| --- | --- | --- |
| `emulation` | `act` `action:"emulation"` | cambia el comportamiento de la página; con lease |
| `policy` | `act` `action:"policy"` | habilita descargas/rutas/diálogos; con lease |
| `route` | `act` (`add`/`remove`/`clear`); `inspect` (`list`) | escritura / lectura |
| `record` | `inspect` `action:"record"` | como `evidence`: artefacto sin cambiar la página |
| `har`, `trace` | `inspect` | artefactos de diagnóstico |
| `consent` | **no** | aceptar o rechazar cookies (y `acceptMarketing`) es una decisión del usuario; sigue por CLI. Pregunta P6: permitir solo `reject` |
| `cancel` | **no** | el servidor MCP es secuencial y no lee stdin durante una llamada; una herramienta `cancel` nunca correría a tiempo. Sigue `nautaz cli cancel` |
| `claim`/`release` (leases) | **sí, en `workspace`** (P7) | un host MCP que comparte daemon con otro agente necesita su lease; coste bajo |
| `crux` | **no** (sin cambios) | necesita clave por entorno y red externa |

Riesgo principal: presupuesto del catálogo (ver Riesgos).

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R1 | `policy.routes` `deny` por defecto; `route add` sin `allow` → `POLICY_DENY` | TDD + E2E |
| R2 | Reglas validadas (patrón, método, tipo, estado, cabeceras, cuerpo ≤ 1 MiB, ≤ 32 reglas) | TDD (`route.rs`) |
| R3 | `abort`, `fulfill` y `continue` con cabeceras sobre XHR/fetch, recursos y navegación | E2E: fetch abortado (`error` en `resources`), 500 simulado visible en la página, cabecera añadida recibida por el servidor fixture |
| R4 | Orden y `times` | TDD + E2E (regla `times:1` deja pasar la segunda petición) |
| R5 | Rutas en `resources`, `status.routes`, evidencia y distintivo de la ventana | E2E headless + `ui.view` en ventana |
| R6 | `network` (perfiles y valores), `offline` | E2E: `offline` → `navigator.onLine` falso y fetch fallido; `slow3g` alarga una descarga de 200 KB medida en `resources` |
| R7 | `cpuThrottling` | E2E: bucle JS medido ≥ 3× más lento con `4` |
| R8 | `geolocation` + `permissions` | E2E: `navigator.geolocation.getCurrentPosition` devuelve las coordenadas con `grant` y error con `deny`; por defecto `deny` |
| R9 | `reset` deja todo como antes | E2E |
| R10 | `har` HAR 1.2 válido, sin cuerpos, URLs redactadas | TDD (forma, redacción) + E2E (archivo abierto por un validador HAR local) |
| R11 | `trace` con resumen y límites | TDD (resumen sobre una traza *fixture*) + E2E (tarea larga de 200 ms aparece en `longTasks`) |
| R12 | MCP según D6 | E2E `e2e_s2_mcp.py` ampliado; test del catálogo |
| R13 | Límites documentados de la interceptación | E2E que documenta qué pasa con un *service worker* y un WebSocket (interceptado o no, sin afirmarlo sin prueba) |

## TDD

Casos que deben fallar primero (`nautaz-protocol`, `s026_*`):

1. `s026_r1_routes_policy_default_deny`.
2. `s026_r2_rule_validation` (patrón vacío, regex inválida, estado 99/600, cabecera con CRLF,
   cuerpo > 1 MiB, regla 33).
3. `s026_r4_first_matching_rule_wins_and_times_decrements`.
4. `s026_glob_matching_matrix` (`*`, `**`, query, fragmento).
5. `s026_emulation_network_profiles_and_bounds`.
6. `s026_permissions_validation_and_geolocation_requires_grant`.
7. `s026_r10_har_shape_redaction_and_missing_fields`.
8. `s026_r11_trace_summary_long_tasks_and_categories`.
9. `s026_evidence_route_event_never_contains_body`.

## Pruebas E2E

`examples/e2e_s3_network.py` (nuevo, headless): servidor fixture con API, recurso grande,
página de geolocalización, bucle de CPU y tarea larga. R1–R11 y R13; R12 en
`e2e_s2_mcp.py --headless`. Regresiones: `e2e_s2_emulation.py`, `e2e_s2_observability.py`,
`e2e_s2_files.py`, `e2e_s2_evidence.py`.

## Evidencia esperada

- `cargo test --locked` con los `s026_*`.
- `e2e_s3_network.py` N/0 y regresiones en verde.
- HAR de ejemplo validado y traza abierta en el visor de Chrome DevTools (captura en `docs/`).

## Riesgos

- **Alcance del `RequestHandler` de CEF.** Peticiones de *service workers*, `navigator.sendBeacon`
  o del proceso de red pueden no pasar por el manejador del navegador; R13 lo mide antes de
  documentar garantías.
- **`fulfill` en navegaciones** crea páginas que parecen de un origen real: útil para pruebas y
  peligroso si un agente engaña al usuario que mira la ventana. Mitigación: distintivo visible,
  evidencia y opt-in por `policy` con lease.
- **Throttling y medición.** Con red o CPU emuladas, `metrics`/`trace`/`bench` no reflejan el
  rendimiento real: marcarlo en las salidas (D2).
- **Permisos fuera del *prompt*.** Algunos permisos no llegan a `on_show_permission_prompt`;
  depender de `Browser.grantPermissions` en la sesión de la página está por verificar.
- **Presupuesto del catálogo MCP.** Con 023, 024 y esta spec el catálogo crecerá por encima de
  13 000 B. Hay que fijar un presupuesto nuevo medido (p. ej. por herramienta) en vez de
  recortar funcionalidad; decisión común a 023/024/026.
- **Tamaño de las trazas.** Una traza por defecto puede pesar decenas de MB; límites de D4 y
  cuotas F47.

## Dependencias

- Ninguna obligatoria. Comparte con la 024 la extracción del módulo `DevTools`.
- 019 (carpetas por tipo) para `har`/`traces`; 016 para no bloquear la ventana durante `trace
  stop`.

## Preguntas abiertas

- P1. ¿`route` admite `fulfill` desde un archivo bajo `<uploads>` (rutas F35) además de cuerpo
  en línea?
- P2. ¿Perfiles de red propios (`slow3g`, `fast3g`) o solo valores numéricos?
- P3. ¿HAR con cabeceras/cuerpos opt-in, con qué límites y redacción?
- P4. ¿`Browser.grantPermissions` funciona por la sesión DevTools de la página en CEF 154?
- P5. ¿Traza por DevTools (por espacio) o API global de CEF (todo el proceso)?
- P6. ¿MCP con `consent` limitado a `reject`?
- P7. ¿`claim`/`release` en `workspace` del MCP?
