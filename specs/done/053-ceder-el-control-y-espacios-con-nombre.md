# 053 — Ceder el control a la persona y espacios con nombre

> **Estado:** done — 2026-12-11 — D1–D3 según la propuesta (solo ventana o CLI devuelven el control; `NO_DESKTOP` salvo `allowHeadless`; sin caducidad propia, atada al lease). Fase C: franja por panel con motivo, quién lo pide, tiempo, «Tomar el control»/«Devolver al agente», aviso que se desvanece, nombres en cabecera y lista, filas «Cesión» en Actividad, brillo apagado mientras la persona tiene el control, notificación del sistema opcional (interruptor en Ajustes › Agentes, `handoffNotifications` en `desktop.json`). Durante una cesión la entrada de la ventana actúa con el lease del agente y la ventana aparca las esperas `wait handoff` del socket. Evidencia: `e2e_s3_handoff_ui.py` 35/0 en DP-0 (bus de sesión privado con `examples/fake_notifications.py`; capturas claro/oscuro ES/EN revisadas), `e2e_s3_handoff053.py` 58/0 headless, `e2e_s2_mcp.py --headless` 128/128, `e2e_s3_supervision042b.py` 64/0, `e2e_s3_supervision_ui.py` 35/0, `e2e_s3_agent_glow.py` 33/0, `e2e_s3_layout.py` 34/34; 1278 tests + 279 `nautaz-desktop`, clippy `-D warnings` limpio. Límite: la regla de devolución es por canal; un proceso con acceso al socket local o a `nautaz cli` cuenta como la persona. La notificación no se probó contra el demonio de notificaciones real del escritorio.

## Problema

Un agente que se topa con algo que solo una persona puede resolver no tiene una forma tipada de
pedir ayuda y esperar. Algunos ejemplos: un CAPTCHA, un segundo factor por SMS, un consentimiento
legal o un pago que no debe confirmar solo. Estado verificado:

| Pieza | Dónde | Qué da hoy | Qué falta |
| --- | --- | --- | --- |
| «Control manual» | spec 042-B, `crates/nautaz-desktop/src/supervision_ui.rs` | La persona puede tomar el panel desde el menú «…» (clic, texto, teclas, rueda con `source:"ui"`) | Solo lo inicia la persona; el agente no puede pedirlo ni saber cuándo ha terminado |
| Leases | F20, `crates/nautaz-runtime/src/spaces.rs` | Exclusión entre clientes con TTL | No hay un estado «esperando a la persona» que bloquee las órdenes del agente con un código claro |
| `cancel` | F37 | Abortar esperas y planes | No sirve para devolver el control |
| Conexiones | spec 042-B (`connections`) | Pausar o revocar un cliente | Es global por cliente, no por espacio ni por tarea |
| Ids de espacio | `space.create` | Ids opacos | Sin nombre legible ni reutilización: un agente que reanuda una tarea no encuentra «su» espacio |

ego(lite) cubre este caso con `task.handOff()` y `takeOverTaskSpace(id)`, y con Spaces con nombre.
Su modelo comparte cuentas entre Spaces. Nautaz mantiene el aislamiento por espacio (un
`RequestContext` cada uno) y añade la cesión encima de los leases.

## Objetivo

Que el agente pueda decir «necesito que una persona haga esto aquí» y esperar con un comando,
mientras la ventana lo muestra claramente y la persona devuelve el control con un clic:

```json
{"method":"handoff","params":{"space":"SP","reason":"Resuelve el CAPTCHA y pulsa «Devolver al agente»"}}
{"method":"wait","params":{"space":"SP","condition":{"kind":"handoff"},"timeoutMs":600000}}
```

Y que un agente pueda abrir o recuperar un espacio por nombre: `space.create {name:"checkout-qa"}`.

## Alcance / no alcance

Dentro:

- Comando `handoff` (pedir, consultar, devolver) con estado por espacio.
- Condición `wait {kind:"handoff"}` para esperar la devolución.
- Ventana: aviso en el panel con el motivo, «Tomar el control» y «Devolver al agente», y
  notificación del sistema opcional.
- Nombres de espacio en `space.create`, `space.list`, `status` y en la ventana, con búsqueda por
  nombre.
- MCP, pasos de plan, Gherkin, evidencia, actividad, informe y documentación (skill y web).

Fuera:

- Resolver CAPTCHAs o segundos factores automáticamente: la persona los resuelve.
- Compartir cuentas entre espacios. Para conservar una sesión se combina con los perfiles de QA
  (042-B) o con `state` (027).
- Pausa automática antes de un pago detectado por heurística. Se valora aparte, si hace falta.
- Cesión sin ventana: en `serve` headless no hay persona que tome el control (D2).

## Requisitos

### Cesión del control

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| H01 | `handoff {space, reason, action:"request"}` (con lease) pone el espacio en `awaiting-user` con el motivo, el cliente que lo pidió (procedencia de la 042-B) y la hora. El motivo se sanea y acota (≤ 280 caracteres, sin control). | TDD del estado y del motivo; `status.handoff` lo refleja. |
| H02 | Mientras dure `awaiting-user`, las órdenes que actúan sobre la página dan `HANDOFF_PENDING`, con el motivo y el tiempo transcurrido, sin efecto. Las de lectura (`status`, `snapshot`, `screenshot`, `text`…) siguen respondiendo. | TDD de la clasificación de comandos (la misma lista que usa la pausa de la 042-B); E2E: un `click` durante la cesión no llega a la página. |
| H03 | La persona devuelve el control desde la ventana («Devolver al agente») o con `handoff {action:"return"}` por la CLI. El agente que lo pidió no puede devolvérselo a sí mismo por MCP. | TDD: `return` por MCP da `HANDOFF_RETURN_FORBIDDEN`; la etiqueta del cliente nunca es autoridad (042-B), así que la regla se basa en el canal, no en el nombre. |
| H04 | `wait {kind:"handoff"}` termina cuando el control vuelve y da `{returnedBy, durationMs, navigated, url}`. Respeta `timeoutMs` (hasta 30 min) y `cancel`. | E2E: la espera termina al devolver; `cancel` la corta en ~0,1 s. |
| H05 | Las acciones de la persona durante la cesión quedan en la actividad como «user» y en la evidencia como eventos, sin el texto escrito (redacción de la 044). | El E2E escribe en un campo durante la cesión: ni su valor ni sus teclas aparecen en la evidencia exportada. |
| H06 | `handoff {action:"cancel"}` (el agente retira la petición) solo mientras la persona no haya tomado el control. | TDD de las transiciones: `requested → taken → returned`, `requested → cancelled`; transiciones inválidas con `HANDOFF_STATE`. |

### Ventana

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| H07 | El panel en cesión muestra una franja con el motivo, quién lo pidió y los botones «Tomar el control» y «Devolver al agente». Tomar el control activa el «Control manual» existente. | Capturas en claro y oscuro, ES/EN, revisadas. |
| H08 | Notificación del sistema opcional (Linux: `org.freedesktop.Notifications` por `zbus`, ya en el árbol) cuando llega una cesión y la ventana no tiene el foco. Se apaga en Ajustes. | E2E con el bus de sesión de prueba, o verificación manual registrada. |

### Espacios con nombre

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| N01 | `space.create {name}` con nombre `[a-z0-9-]` ≤ 48, único entre los espacios abiertos (`SPACE_NAME_TAKEN`). `space.list`, `status` y la ventana lo muestran. | TDD de la validación y la unicidad. |
| N02 | `space.create {name, reuse:true}` devuelve el espacio abierto con ese nombre si existe, en vez de crear otro, y lo indica con `reused:true`. | E2E: dos llamadas con `reuse` dan el mismo id. |
| N03 | Todos los comandos que aceptan `space` aceptan también `{spaceName}`, resuelto en el host antes de los leases. | TDD de la resolución; ambigüedad imposible por N01. |
| N04 | El nombre no da autoridad: el lease y la procedencia siguen igual que con el id. | TDD: conocer el nombre no permite saltar un lease ajeno. |

### Integración

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| H09 | MCP: `act` `handoff` (`request`/`cancel`), `observe` `wait handoff`, `workspace create {name, reuse}`. Paso de plan `handoff` que termina el plan con `PLAN_HANDOFF` y los pasos restantes, para retomarlo después. | Catálogo MCP dentro del tope vigente (spec 021). |
| H10 | Gherkin: «When a person {string}» / «Cuando una persona {string}» pide la cesión y espera; con `--ci` falla de inmediato con la clase `infrastructure` (no hay nadie). | `--dry-run`, `--list-steps` y el E2E de Gherkin con la ventana. |
| H11 | El informe portátil muestra las cesiones en la línea de tiempo con el motivo y la duración. | Golden del informe actualizado a propósito. |

## Decisiones

Tomadas al iniciar (2026-12-11), con la propuesta de cada una:

- **D1**: solo la ventana y la CLI local devuelven el control, nunca MCP.
- **D2**: sin ventana, `handoff` da `NO_DESKTOP` salvo `allowHeadless:true`, que solo permite devolverlo por la CLI.
- **D3**: la cesión no caduca sola; si caduca el lease del agente, se retira y la ventana lo indica.

### Opciones consideradas

- **D1. ¿Quién puede devolver el control?** Propuesta: solo la ventana y la CLI local, nunca MCP.
  La persona es quien decide que terminó.
- **D2. Sin ventana.** En `serve` sin ventana, ¿`handoff` falla (`NO_DESKTOP`, como `layout`) o deja
  el espacio en espera para que otra herramienta lo devuelva por la CLI? Propuesta: `NO_DESKTOP`
  salvo `allowHeadless:true`, que solo permite devolverlo por la CLI.
- **D3. Caducidad.** ¿La cesión caduca sola? Propuesta: no. Sigue mientras el lease del agente esté
  vivo; si el lease caduca, la cesión se retira y la ventana lo indica.

## TDD

Casos que deben fallar primero (`nautaz-protocol` y `nautaz-runtime`):

1. H01/H06: máquina de estados de la cesión, motivo saneado y transiciones inválidas.
2. H02: clasificación de comandos bloqueados y permitidos durante la cesión.
3. H03: `return` prohibido por MCP; la etiqueta del cliente no cambia la regla.
4. H04: la espera de cesión con timeout y cancelación (modelo puro de la condición).
5. N01–N04: validación del nombre, unicidad, `reuse`, resolución de `spaceName` y leases intactos.

## Evidencia esperada

- `cargo test --locked` y `cargo test --locked -p nautaz-desktop` en verde.
- E2E headless `examples/e2e_s3_handoff053.py` para nombres, estados, bloqueo, MCP, plan y
  `NO_DESKTOP`; E2E de ventana `examples/e2e_s3_handoff_ui.py` (`DISPLAY=:1`) con la franja, tomar
  el control, escribir, devolver y el fin de la espera, con capturas en claro y oscuro revisadas.
- Regresiones de la 042-B (`e2e_s3_supervision042b.py`, `e2e_s3_supervision_ui.py`) y
  `e2e_s2_mcp.py --headless`.

## Dependencias y riesgos

- **Dependencias:** F20 (leases), F25/F37 (`wait`, `cancel`), 042-B (procedencia, «Control
  manual», pausa por cliente), 044 (evidencia, informe), 052 (los segundos factores que no cubre
  TOTP son el caso típico de cesión), 025 (Gherkin).
- **Riesgo: el agente usa la cesión como atajo** para que la persona haga el trabajo. El motivo es
  obligatorio y queda en la actividad y en el informe.
- **Riesgo: inyección de prompts.** Una página puede pedir al agente que solicite una cesión con un
  motivo engañoso. El motivo se muestra como texto del agente, nunca como texto de la página, y la
  persona decide qué hacer; la cesión no da al agente ningún permiso nuevo.
- **Riesgo: espacios abandonados en espera.** D3 los ata al lease para que no queden bloqueados.
