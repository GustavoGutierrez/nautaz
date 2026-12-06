# 039 — Archivos de estado: historial tras `load`, claves, ventana y otras plataformas

> **Estado:** done — 2026-12-06 — R1–R3 verificados en Linux (headless y ventana); R4 pasa a la
> [034](../backlog/034-windows-y-macos-ejecucion-y-firma.md) como requisito D-STATEKEY. Creada al
> cerrar la spec 033 ([`033-storage-estado-seguimiento.md`](033-storage-estado-seguimiento.md))
> con lo que quedó fuera de su alcance.

## Problema

La 033 cerró el cifrado opcional, `state` por nombre (también por MCP), `world:"main"` y la
receta de `route` para terceros. Quedaban:

1. **Historial tras `state load`.** La siembra de `localStorage` navega a
   `<origen>/__nautaz_state__` y luego a `about:blank`; la 033 limpia `status.url`, el título y
   los eventos de navegación, pero el historial de Chromium conservaba las dos entradas. Medido
   (headless, 2026-12-06): `canGoBack:true` y un `back` dejaba el espacio en
   `<origen>/__nautaz_state__`; en esa corrida el servidor no recibió ninguna petición
   (probablemente la caché de ida y vuelta), sin garantía de que no ocurriera.
2. **Gestión de la clave.** No había orden para ver, rotar ni borrar el elemento «Nautaz state
   file key» del Secret Service; un archivo cifrado con una clave borrada queda inservible
   (`STATE_KEY_UNAVAILABLE`).
3. **Carpeta de estado en la ventana.** Preferencias no mostraba la carpeta `state` (tampoco
   `har` ni `traces`); solo por `artifacts`.
4. **Otras plataformas.** El cifrado solo existe en Linux (Secret Service); en Windows (DPAPI /
   Credential Manager) y macOS (Keychain) responde `STATE_KEY_UNAVAILABLE` (depende de la 034).

## Requisitos

| ID | Requisito | Aceptación | Estado |
| --- | --- | --- | --- |
| R1 | Que `back` tras `state load` no vuelva a la página de siembra ni pueda salir a la red | E2E: `canGoBack` y peticiones al servidor tras `back` | Hecho: `canGoBack:false` tras `load`, `back`/`forward` sin peticiones ni página de siembra |
| R2 | Decidir la gestión de la clave del Secret Service | Orden o documentación con su riesgo (borrar = archivos ilegibles) | Hecho: `state keyStatus` y `state keyDelete` (con `keyId` y `confirm:true`), sin MCP; rotación descartada con motivo |
| R3 | Decidir si la carpeta `state` aparece en Preferencias | Con la sección de la 019 o razón documentada | Hecho: `state`, `har` y `traces` en «Grabaciones y capturas», bajo «Otros datos» |
| R4 | Cifrado con el almacén de claves de Windows y macOS | Tras la 034, con E2E en cada plataforma | Movido a la 034 (D-STATEKEY) |

## Decisiones

- **R1 — Borrar el historial de la siembra con DevTools.** Tras dejar el espacio en
  `about:blank`, `seed_local_storage` llama a `Page.resetNavigationHistory` (deja solo la entrada
  confirmada, `about:blank`) y lo comprueba con `Page.getNavigationHistory`: si queda más de una
  entrada o alguna con `/__nautaz_state__`, `load` falla con `STATE_FAILED` en vez de dejar un
  historial que pueda volver a la siembra. `canGoBack`/`canGoForward` del espacio pasan a `false`.
  Se descartaron un navegador o frame desechable para la siembra (el `localStorage` debe quedar en
  el `RequestContext` del espacio y crear otro navegador duplica procesos y espera) y abortar
  siempre `/__nautaz_state__` fuera de la siembra (un `back` quedaría en una página de error y
  rompería una ruta real con ese nombre). El cambio está en
  `crates/nautaz-cef/src/engine/state.rs` (`forget_seed_history`). Solo hay historial que borrar
  cuando el archivo trae `localStorage`; sin él no se navega.
- **R2 — `keyStatus`/`keyDelete` dentro de `state`, sin espacio.** Dos acciones nuevas de
  `state` que no llevan `space`, `lease`, archivo ni dominios (`INVALID_ARGUMENT` si llegan):
  - `keyStatus`: `{keySource, label, available, present, current, keys:[{keyId, current}],
    warning}`. Solo ids, nunca la clave. Un llavero que no responde es un informe
    (`available:false` con `reason`), no un error.
  - `keyDelete`: exige `keyId` (el de `keyStatus`) y `confirm:true`; sin `confirm` →
    `STATE_KEY_CONFIRM_REQUIRED` con el aviso de que todo archivo cifrado con esa clave deja de
    abrirse para siempre (en cualquier máquina). Un id que no está → `STATE_KEY_NOT_FOUND`.
    Borrada la clave, el siguiente guardado cifrado crea otra. En el Secret Service real se usa
    `Item.Delete`; si el llavero pide una confirmación interactiva, Nautaz no la muestra y responde
    `STATE_KEY_UNAVAILABLE` pidiendo borrarla con Seahorse.
  - **No por MCP**: `act` `state` con `keyStatus`/`keyDelete` se rechaza (`-32602`), con o sin
    `confirm`. El catálogo MCP no cambia (solo el mapeo).
  - **Sin rotación:** el archivo solo guarda el `keyId` y Nautaz no sabe dónde están todos los
    archivos sellados con la clave (rutas absolutas elegidas por el usuario), así que no puede
    volver a cifrarlos; una clave nueva sin recifrar equivale a `keyDelete` + nuevo guardado. La
    receta documentada es cargar y volver a guardar sin `encrypt` antes de borrar.
  - Validación pura y textos en `nautaz-protocol/src/state.rs` (TDD: `s039_r2_*`); el trait
    `StateKeyStore` (`crates/nautaz-import/src/state_key.rs`) gana `keys()` y `delete()`
    (Secret Service, llavero de prueba de carpeta y almacén en memoria; TDD: `s039_r2_*`). Las
    pruebas usan el almacén en memoria y el llavero de prueba (`NAUTAZ_TEST_STATE_KEYRING`);
    nunca se borró la clave real del usuario (la prueba ignorada contra el Secret Service real
    solo lista).
- **R3 — Las tres carpetas en la sección de la 019.** `artifacts_model.rs` separa
  `MEDIA_KINDS` (capturas, grabaciones) de `DATA_KINDS` (`state`, `har`, `traces`); la ventana
  dibuja las de medios, el formato de grabación por defecto y, bajo el subtítulo «Otros datos»
  («Other data»), las otras tres con los mismos controles («Aplicar», «Abrir carpeta»,
  «Restablecer»). La fila de estado dice «Guarda sesiones (cookies): nunca se borra sola.». Un
  daemon cuya vista no trae esos tipos sigue mostrando las filas de medios. «HAR» pasa a
  «Archivos HAR»/«HAR files». El hook `ui.artifacts` acepta `state`/`har`/`traces` e informa
  `group` y `note` por fila. Claves i18n 484 → 486.
- **R4 — A la 034.** El cifrado depende de un almacén de claves por plataforma y de poder
  ejecutar Nautaz en Windows/macOS; queda como D-STATEKEY en la 034.

## Evidencia

- TDD (rojo antes de implementar): `s039_r2_key_actions_take_no_space_and_delete_needs_an_id_and_confirm`
  y `s039_r2_key_reports_name_ids_never_key_material` (protocolo),
  `s039_r2_status_lists_ids_and_delete_makes_files_unreadable` y
  `s039_r2_test_keyring_lists_and_deletes_its_key_files` (import),
  `s039_r3_state_har_and_traces_rows_after_the_media_rows` (escritorio); MCP: la prueba de
  `state` rechaza `keyStatus`/`keyDelete`.
- `cargo test --locked`: 704 pruebas (106 raíz + 2 arquitectura + 3 contrato + 28 import (+1
  ignorada, Secret Service real) + 94 interfaces + 309 protocolo + 116 runtime + 11 theme + 35
  update); `cargo test --locked -p nautaz-desktop` 149; `cargo fmt --check`; `clippy` 1.100
  (raíz y `nautaz-cef`/`nautaz-desktop`) con `-D warnings` en verde.
- `e2e_s3_storage027.py` (headless, llavero de prueba): 162/0/0 (19 comprobaciones nuevas de la
  039: R1 `canGoBack:false`, `back`/`forward` sin peticiones ni página de siembra, `back` desde la
  primera página real a `about:blank`; R2 capacidades, `keyStatus` por socket y por `nautaz cli`,
  sin espacio, sin `confirm`, id desconocido, sin Secret Service, MCP rechazado, borrado con
  archivo ilegible después y clave nueva en el siguiente guardado cifrado).
- `e2e_s3_artifacts_ui.py` (ventana, `DISPLAY=:1`): 45/0 (46/0 con `--shot`; 12 comprobaciones
  nuevas: filas y grupo, nota de la fila de estado, carpetas por defecto, «Aplicar» en `state` y
  `har`, `capabilities.state.stateDir` sigue a la carpeta guardada, carpeta rechazada bajo su
  fila, «Abrir carpeta» en seco, «Restablecer», `pdf` rechazado por el hook). Captura de la
  sección revisada.
- Regresiones: `e2e_s3_cookies.py` 65/0/0, `e2e_s2_mcp.py --headless` 73/73,
  `e2e_s2.py --headless` 171/171, `e2e_s3_state_ui.py` 19/0.
- Skill: `commands.md`, `errors.md`, `mcp.md`, `recipes.md` (21) y `SKILL.md`;
  `check_examples.py` 458 ejemplos sin fallos.

## No objetivos

- Rotación de la clave (motivo en R2).
- Cifrado en Windows/macOS (034, D-STATEKEY).
- Gestión de la clave desde la ventana o por MCP.
