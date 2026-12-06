# 032 — Seguimiento de red y entorno: plan, MCP, `fulfill` desde archivo, carpetas y *service workers*

> **Estado:** backlog — 2026-12-06 — creada al cerrar la spec 026
> ([`done/026-red-y-entorno.md`](../done/026-red-y-entorno.md)) con lo que quedó fuera de su
> cierre: D5 (pasos de plan), preguntas abiertas P1, P6 y P7, carpetas y retención propias de
> HAR y trazas, el GAP de R13 (*service workers*) y el icono de «Red simulada».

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
