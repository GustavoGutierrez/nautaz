# 032 — Seguimiento de red y entorno: plan, MCP, `fulfill` desde archivo, carpetas y *service workers*

> **Estado:** done — 2026-12-06 — R1–R7 con evidencia: pasos de plan `route`/`emulation`,
> `claim`/`release` y `consent` `reject` por MCP, `fulfill.bodyFile`, carpetas `har`/`traces`,
> `fetch` de *service workers* enrutado (medido) e icono de «Red simulada». Sin seguimiento
> (la 038 no se usa). Seguimiento de la [026](026-red-y-entorno.md).

## Problema

La 026 dejó en Linux `route` (abort/fulfill/continue), la emulación de red/CPU/geolocalización/
permisos, `har`, `trace`, la exposición por MCP (D6) y el distintivo «Red simulada», verificados
con `e2e_s3_network.py` 56/0/1, `e2e_s3_network_window.py` 6/6 y `e2e_s2_mcp.py --headless`
58/58. Quedan:

1. **Sin pasos de plan (D5).** Un `plan` no puede preparar la red ni la emulación: el agente
   necesita llamadas sueltas antes del plan y la reejecución de la evidencia no las repite en el
   mismo plan.
2. **Leases fuera de MCP (P7).** Un host MCP que comparte el daemon con otro agente no puede
   pedir ni soltar su lease, así que no puede usar los comandos con lease si el espacio está
   reclamado.
3. **`fulfill` solo con cuerpo en línea (P1).** Respuestas grandes (≤ 1 MiB) o binarias obligan
   a meter el cuerpo en el JSON (`bodyBase64`).
4. **`consent` fuera de MCP (P6).** Un agente solo con MCP no puede cerrar un banner de cookies
   ni siquiera rechazándolas, que es la opción conservadora.
5. **HAR y trazas sin carpeta ni retención propias.** Se escriben como artefactos `har`/`traces`
   bajo la raíz de artefactos, pero no son categorías de `artifacts dirs`/`setDirs` (spec 019)
   ni tienen cuota propia en la retención F47.
6. **`fetch` de *service workers* no interceptado (R13, GAP).** Medido en CEF 154: no pasa por el
   `RequestHandler` del navegador. Tampoco WebSocket (fuera de alcance).
7. **El distintivo «Red simulada» no tiene icono propio**: solo texto en la cabecera del panel.

## Alcance / no alcance

Dentro: pasos de plan `route`/`emulation`, `claim`/`release` en `workspace` del MCP, `fulfill`
desde un archivo bajo `<uploads>`, `consent` `reject` por MCP, categorías `har` y `traces` en
`artifacts` y en la retención, investigación y documentación de *service workers*, icono del
distintivo.

Fuera: interceptar WebSocket o WebRTC; `consent` `accept` por MCP; modificar cuerpos reales en
tránsito; `har`/`trace` dentro de `plan`; Windows/macOS (spec 028).

## Dependencias y supuestos

- 026 cerrada (motor `engine/network.rs`, `nautaz-protocol/src/route.rs`, `har.rs`,
  `trace_summary.rs`).
- 019 (`artifact_dirs.rs`, comando `artifacts`, sección «Grabaciones y capturas»).
- F35 (rutas canónicas bajo `<uploads>`, `PATH_NOT_ALLOWED`), F19 (`plan`), F38 (evidencia).
- 021 (presupuesto del catálogo MCP: medir y subir el tope a la cifra medida redondeada a los
  500 B siguientes).
- Marca: `.agents/skills/nautaz-brand` y `docs/manual-marca/`.

## Requisitos

| ID | Requisito | Criterio de aceptación | Evidencia esperada |
| --- | --- | --- | --- |
| R1 | Pasos de plan `route` (`add`/`remove`/`clear`, con la lease del plan) y `emulation` (D5); variables `${name}` en `url` y cabeceras; `har`/`trace` siguen fuera de `plan` | Un plan añade una regla `fulfill`, navega y comprueba el 500 simulado con `expect`; `route` sin `policy routes:"allow"` falla el paso con `POLICY_DENY`; la reejecución exportada por `evidence` incluye los pasos | TDD (`s032_r1_*`: validación de pasos, variables, límites) + E2E en `e2e_s3_network.py` |
| R2 | `claim`/`release` en la herramienta MCP `workspace` (P7); el token de lease se devuelve una vez y nunca aparece en `status` ni en la evidencia | Dos clientes sobre el mismo daemon: el segundo recibe `LEASE_BUSY`; tras `release`, puede reclamar | TDD del mapeo + `e2e_s2_mcp.py --headless` ampliado; test del tamaño del catálogo con el tope nuevo anotado en `done/021-mcp-2026.md` |
| R3 | `fulfill.bodyFile` (P1): ruta relativa bajo `<uploads>` con las reglas de F35 (sin `..`, absolutos externos ni *symlinks*), ≤ 1 MiB por defecto, `contentType` deducido o explícito; excluyente con `body`/`bodyBase64` | Archivo válido servido byte a byte; `..`, absoluto externo y *symlink* → `PATH_NOT_ALLOWED`; ausente → `UPLOAD_NOT_FOUND`; demasiado grande → error tipado; la evidencia guarda la ruta, nunca el contenido | TDD (`route.rs`: validación y exclusión mutua) + E2E (descarga de una imagen servida por `fulfill`) |
| R4 | MCP `act` `action:"consent"` solo con `action:"reject"` (P6); `accept` y `acceptMarketing` siguen solo por CLI | `reject` cierra un banner fixture; `accept` por MCP → error tipado con la alternativa CLI | TDD del mapeo + `e2e_s2_mcp.py --headless` |
| R5 | Categorías `har` y `traces` en `artifacts` (`dirs`/`setDirs`/`reset`), `--har-dir`/`--traces-dir`, `NAUTAZ_HAR_DIR`/`NAUTAZ_TRACES_DIR`, misma precedencia que la 019; cuotas `NAUTAZ_QUOTA_HAR_BYTES`/`NAUTAZ_QUOTA_TRACES_BYTES` y `artifacts prune` sobre ellas | `har` y `trace stop` escriben en la carpeta efectiva; carpetas del sistema/perfil/enlaces rechazadas; la poda respeta la cuota por categoría y solo toca nombres de Nautaz | TDD (`artifact_dirs.rs`, `retention.rs`) + E2E; si la ventana las muestra, `e2e_s3_artifacts_ui.py` ampliado |
| R6 | *Service workers* (R13 de la 026): investigar si CEF 154 ofrece un punto de interceptación para su `fetch` (p. ej. `Fetch.enable` por DevTools en el *target* del *worker*); implementarlo si existe, o documentar el límite | E2E que mide el resultado sin afirmarlo sin prueba: interceptado → PASS; no interceptable → límite documentado en la skill (`commands.md`, SKILL.md) y en `docs/operacion-y-evidencia.md`, y `capabilities.network` lo declara (`serviceWorkers:false`) | E2E `e2e_s3_network.py` (el GAP pasa a PASS o a límite declarado en capacidades) |
| R7 | Icono propio para «Red simulada» según la skill de marca (sin el logo como indicador de estado; colores por tokens de `nautaz-theme`, contraste WCAG AA en claro y oscuro) | El distintivo muestra icono + texto, con *tooltip* que explica que hay reglas activas; legible en ambos temas | TDD del contraste (`nautaz-theme`) + `e2e_s3_network_window.py` con capturas en claro y oscuro |

## TDD

Casos que deben fallar primero (`s032_*`):

1. `s032_r1_plan_route_and_emulation_steps_validation`.
2. `s032_r1_plan_route_variables_substitution`.
3. `s032_r2_mcp_workspace_claim_release_mapping`.
4. `s032_r3_fulfill_body_file_path_rules_and_exclusivity`.
5. `s032_r4_mcp_consent_only_reject`.
6. `s032_r5_har_and_traces_dir_precedence_and_quota`.
7. `s032_r7_simulated_network_badge_contrast`.

## Evidencia esperada

- `cargo test --locked` y `cargo test --locked -p nautaz-desktop` en verde con los `s032_*`.
- `e2e_s3_network.py` sin GAP sin explicar, `e2e_s2_mcp.py --headless`,
  `e2e_s3_network_window.py` y regresiones (`e2e_s2.py --headless`, `e2e_s2_emulation.py`,
  `e2e_s2_plan.py`, `e2e_s2_evidence.py`) en verde.
- Skill actualizada (`references/commands.md`, `mcp.md`, `errors.md`, recetas) y
  `check_examples.py` sin fallos; `scripts/audit.sh` limpio.

## Riesgos y decisiones abiertas

- **Catálogo MCP.** R2 y R4 lo hacen crecer; medir y fijar el tope nuevo (regla de la 021).
- **`fulfill` desde archivo** amplía lo que el agente puede servir como página real: mismas
  mitigaciones de la 026 (opt-in por `policy`, lease, distintivo visible, evidencia).
- **R6 puede no tener solución en CEF 154**: el resultado aceptable es el límite medido y
  declarado, no una promesa.
- Decidir si las carpetas de HAR y trazas aparecen en la sección «Grabaciones y capturas» de
  la ventana o solo por protocolo.

## Decisiones

- **D1 (R1) Pasos `route` y `emulation`.** Usan la `space` y la lease del plan (un paso con
  `space`/`lease` propios es `INVALID_ARGUMENT`); `route list` no es paso (es lectura).
  `${name}` solo en `rule.url`/`urlRegex` y en valores de cabecera: nunca en cuerpos, para que
  una variable no meta contenido arbitrario en una respuesta simulada. `har`/`trace` siguen
  fuera de `plan` porque escriben archivos y `trace` es único por proceso. Motivo: el plan debe
  poder preparar la red y la reejecución de la evidencia repetirla.
- **D2 (R1) Reejecución sin duplicados.** El motor registra cada paso de un plan como comando y
  después el propio `plan`; la derivación expandía también el `plan`, así que cada paso salía
  dos veces (el segundo con `${name}` sin valor). Ahora, si los comandos justo anteriores al `plan` empezaron a la vez o después que él y
  sus operaciones son los primeros pasos del plan en orden, se usan esos (valores ya
  sustituidos) y el `plan` no se expande; si no, se expande como antes
  (`s032_r1_evidence_plan_steps_are_not_duplicated`). Defecto previo descubierto con el E2E.
- **D3 (R2) Lease por MCP.** `workspace` `claim` (`owner` por defecto `"mcp"`, `ttlMs`) y
  `release` (`lease` obligatoria). El token solo aparece en la respuesta de `claim`; `status`,
  evidencia y logs nunca lo muestran (redacción existente de `lease`).
- **D4 (R3) `bodyFile`.** Ruta relativa a `<uploads>` resuelta con `resolve_upload_files` (F35:
  `..`, absolutos fuera, *symlinks* que salen → `PATH_NOT_ALLOWED`; ausente →
  `UPLOAD_NOT_FOUND`), tope 1 MiB (`ROUTE_BODY_TOO_LARGE`), excluyente con `body`/`bodyBase64`,
  `contentType` deducido por extensión. Se lee una vez al `add` (después de comprobar lease y
  `policy.routes`, para no tocar el disco si se va a rechazar). La lista y la evidencia guardan
  la ruta y el tamaño, nunca el contenido.
- **D5 (R4) Consentimiento.** MCP `act` `consent` solo con `reject`; `accept` o
  `acceptMarketing` → `CONSENT_REJECT_ONLY` (`-32602` en 2025-11-25, `isError` en 2026-07-28)
  con la alternativa del comando `consent` de la CLI. Aceptar cookies es decisión del usuario.
- **D6 (R5) Carpetas `har`/`traces`.** Nuevas categorías con la precedencia de la 019 y cuotas
  propias (256 MiB y 1 GiB por defecto); `nautaz artifacts usage|prune --category`. **Sin UI en
  Preferencias** (como las referencias visuales de la 029): son artefactos de depuración que
  decide el agente o el usuario por protocolo/CLI; la sección de la ventana sigue con capturas
  y grabaciones. Antes iban a `<evidence>/har` y `<evidence>/traces`.
- **D7 (R6) *Service workers*: implementado, no solo documentado.** Medición previa con Chrome
  158 (`Target.setAutoAttach {flatten}` desde la sesión de la página + `Fetch.enable` en la
  sesión del *worker* → `Fetch.requestPaused` y `fulfillRequest` sin tocar el servidor). En el
  motor: al añadir la primera regla de un espacio se registra un observador DevTools
  (`ServiceWorkerRoutes`) que habilita `Fetch` en cada *worker* adjunto y decide con las mismas
  reglas; ids de mensaje en un rango propio (1 200 000+) que los demás observadores ignoran.
  Coste aceptado: cada petición del *worker* hace un viaje por DevTools mientras viva el
  espacio. `capabilities.network.routes.serviceWorkers:true`. WebSocket sigue sin interceptar.
- **D8 (R7) Distintivo.** Glifo propio (dos flechas opuestas: peticiones contestadas o
  cambiadas por el camino), contorno 1 px y colores de `nautaz_theme::simulated_network_badge`
  (superficie atenuada + rol `warning`); contraste AA probado en ambos temas (texto ≥ 4,5;
  icono y contorno ≥ 3). En paneles estrechos queda el glifo y el texto pasa al *tooltip* y al
  nombre accesible. `ui.view` informa `icon:"simulated-network"`.
- **D9 Catálogo MCP.** 13 919 → 14 366 B (+447); tope 14 500 (anotado en
  `done/021-mcp-2026.md`).

## Evidencia (2026-12-06, rebasada sobre `develop` `b9bc63a`)

| Req. | TDD | E2E (CEF real, binario `desktop,recording`) |
| --- | --- | --- |
| R1 | `s032_r1_plan_route_and_emulation_steps_validation`, `s032_r1_plan_route_variables_substitution`, `s032_r1_evidence_reexecution_includes_route_and_emulation`, `s032_r1_evidence_plan_steps_are_not_duplicated` | `e2e_s3_network.py`: paso `route` sin `allow` → `POLICY_DENY`; plan `route` (`${base}`, `${run}`) + `emulation` + `navigate` + `expect` del 500 simulado; evento de ruta con la URL sustituida; reejecución con 2 `route` y 2 `emulation` |
| R2 | `s032_r2_mcp_workspace_claim_release_mapping` | `e2e_s2_mcp.py --headless`: `claim` devuelve la lease; otro cliente → `LEASE_BUSY`; `act` sin lease rechazado; `status` sin el token; `release` |
| R3 | `s032_r3_fulfill_body_file_path_rules_and_exclusivity` | `e2e_s3_network.py`: `..`, absoluto externo y *symlink* → `PATH_NOT_ALLOWED`; ausente → `UPLOAD_NOT_FOUND`; 1 MiB + 1 → `ROUTE_BODY_TOO_LARGE`; con `body` → `INVALID_ARGUMENT`; imagen servida byte a byte (sha256) con `image/png` sin tocar el servidor; la evidencia guarda `bodyFile` |
| R4 | `s032_r4_mcp_consent_only_reject` | `e2e_s2_mcp.py --headless`: `reject` cierra el banner; `accept` → `-32602` con la alternativa CLI (2025-11-25) e `isError` `CONSENT_REJECT_ONLY` (2026-07-28) |
| R5 | `s032_r5_har_and_traces_dir_precedence_and_quota` | `e2e_s3_network.py`: `artifacts dirs` con `har`/`traces`; `/etc` rechazada; `har` en la carpeta configurada; `trace stop` en `traces`; `nautaz artifacts usage` por categoría; `prune --category har` solo mira `har` |
| R6 | — (motor) | `e2e_s3_network.py`: la página recibe `from-route` desde el `fetch` del *worker*, `/sw-upstream` 0 visitas, evento de ruta, `serviceWorkers:true`; el GAP de la 026 pasa a PASS. Medición previa con Chrome 158 (D7) |
| R7 | `s032_r7_simulated_network_badge_contrast` | `e2e_s3_network_window.py --theme light` y `--theme dark` 7/7 cada uno (`icon:"simulated-network"`); capturas revisadas: glifo, contorno y texto legibles en ambos temas |

- `cargo test --locked`: 689 (106 raíz + 2 arquitectura + 3 contrato + 24 import + 92 interfaces
  + 302 protocolo + 114 runtime + 11 theme + 35 update); `-p nautaz-desktop` 148.
- `e2e_s3_network.py` 76/0/0 (antes 56/0/1), `e2e_s2_mcp.py --headless` 73/73,
  `e2e_s3_network_window.py` 7/7 ×2; regresiones `e2e_s2.py --headless` 171/171,
  `e2e_s2_emulation.py` 17/17, `e2e_s2_plan.py` 12/12, `e2e_s2_evidence.py` 21/21,
  `e2e_s2_consent.py` 12/12, `e2e_s2_files.py` 28/28.
- `cargo fmt --check`, `cargo check --features cef-check,desktop`, `clippy` 1.100.0 (todo el
  workspace y `-p nautaz-cef -p nautaz-desktop`) con `-D warnings`, `scripts/audit.sh` limpio;
  `check_examples.py` 442 ejemplos, 0 fallos.
