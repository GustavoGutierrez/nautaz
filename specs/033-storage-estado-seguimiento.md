# 033 — Seguimiento de almacenamiento, estado y `evaluate`: ventana, cifrado, MCP y mundo principal

> **Estado:** in-progress — 2026-12-06 — en ejecución (R1–R5). Creada al cerrar la spec 027
> ([`done/027-storage-estado-y-evaluate.md`](../done/027-storage-estado-y-evaluate.md)) con la
> revisión visual que quedó sin hacer y sus preguntas abiertas P2, P4, P6 y P7.

## Problema

La 027 se cerró con R1–R13 verificados en Linux headless (`e2e_s3_storage027.py` 91/0/0,
regresiones en verde, 643 tests) y el texto del chip de sesión con TDD (`session_model.rs`).
Quedan:

1. **Revisión en la ventana.** Nadie ha visto el chip «archivo de estado · nombre.json» en la
   cabecera del panel ni su fila en el menú «Sesión» tras un `state load`.
2. **Archivo de estado sin cifrar (P4).** Es portable, pero contiene cookies y valores de
   `localStorage` en claro (permisos 0600).
3. **`state` fuera de MCP (P6).** Hoy solo por CLI/socket.
4. **`evaluate` solo en mundo aislado (P2).** No puede llamar a funciones de la aplicación.
5. **Red a terceros con `evaluate` permitido (P7).** No se bloquea.

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | Chip y fila de sesión de un archivo de estado en la ventana | E2E de ventana (`DISPLAY=:1`, hook `ui.view` `sessions` y `ui.session`) tras `state load` por el socket, con captura; o revisión manual del usuario anotada |
| R2 | Cifrado opcional del archivo de estado (P4) con una clave del Secret Service, sin romper la portabilidad por defecto | TDD del formato (`nautaz.state/v2` o campo opcional en `v1`), E2E de guardar/cargar cifrado y error preciso sin la clave |
| R3 | `state` por MCP limitado a una carpeta configurada (P6) | Carpeta por `artifacts` (patrón de la 019), rutas fuera rechazadas, `policy.state` sigue sin poder cambiarse por MCP; E2E MCP |
| R4 | Decidir `world:"main"` opt-in (P2) | Con la doble llave de la 027 más una tercera opción explícita; o documentar por qué no |
| R5 | Decidir el bloqueo de red a terceros mientras `evaluate` esté permitido (P7) | Con `route` de la 026; E2E si se implementa |

## No objetivos

- Perfiles persistentes completos (spec 020) y la API JavaScript (spec 022).
- Relajar la doble llave de `evaluate`.

## Evidencia esperada

`cargo test --locked` en verde, `e2e_s3_storage027.py` ampliado, skill (`commands.md`, `mcp.md`,
`SKILL.md`) actualizada y `check_examples.py` sin fallos.
