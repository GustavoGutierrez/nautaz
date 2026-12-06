# 033 — Seguimiento de almacenamiento, estado y `evaluate`: ventana, cifrado, MCP y mundo principal

> **Estado:** done — 2026-12-06 — R1–R5 verificados en Linux (headless y ventana). Creada al
> cerrar la spec 027 ([`027-storage-estado-y-evaluate.md`](027-storage-estado-y-evaluate.md))
> con la revisión visual que quedó sin hacer y sus preguntas abiertas P2, P4, P6 y P7. Lo que
> queda va a la [039](../backlog/039-estado-seguimiento.md).

## Problema

La 027 se cerró con R1–R13 verificados en Linux headless (`e2e_s3_storage027.py` 91/0/0,
regresiones en verde, 643 tests) y el texto del chip de sesión con TDD (`session_model.rs`).
Quedaban:

1. **Revisión en la ventana.** Nadie había visto el chip «archivo de estado · nombre.json» en la
   cabecera del panel ni su fila en el menú «Sesión» tras un `state load`.
2. **Archivo de estado sin cifrar (P4).** Es portable, pero contiene cookies y valores de
   `localStorage` en claro (permisos 0600).
3. **`state` fuera de MCP (P6).** Solo por CLI/socket.
4. **`evaluate` solo en mundo aislado (P2).** No puede llamar a funciones de la aplicación.
5. **Red a terceros con `evaluate` permitido (P7).** No se bloquea.

## Requisitos

| ID | Requisito | Aceptación | Estado |
| --- | --- | --- | --- |
| R1 | Chip y fila de sesión de un archivo de estado en la ventana | E2E de ventana (`DISPLAY=:1`, hook `ui.view` `sessions` y `ui.session`) tras `state load` por el socket, con captura | Hecho: `e2e_s3_state_ui.py` 19/0 y capturas revisadas |
| R2 | Cifrado opcional del archivo de estado (P4) con una clave del Secret Service, sin romper la portabilidad por defecto | TDD del formato, E2E de guardar/cargar cifrado y error preciso sin la clave | Hecho |
| R3 | `state` por MCP limitado a una carpeta configurada (P6) | Carpeta por `artifacts` (patrón de la 019), rutas fuera rechazadas, `policy.state` sigue sin poder cambiarse por MCP; E2E MCP | Hecho |
| R4 | Decidir `world:"main"` opt-in (P2) | Con la doble llave de la 027 más una tercera opción explícita | Hecho (implementado) |
| R5 | Decidir el bloqueo de red a terceros mientras `evaluate` esté permitido (P7) | Con `route` de la 026; E2E | Hecho (receta, sin bloqueo automático) |

## Decisiones

- **R1 — E2E de ventana en vez de revisión manual.** `examples/e2e_s3_state_ui.py` abre la
  ventana un momento en el display existente (`DISPLAY=:1`, nunca Xephyr), guarda y carga por el
  socket y lee los hooks `ui.view` (`sessions`) y `ui.session`. La revisión de las capturas
  encontró un defecto de la 027: tras `state load` el panel mostraba como URL la página interna
  de siembra (`<origen>/__nautaz_state__`) y `status.url`/`navigationEvents` la conservaban,
  porque el estado de navegación ignora `about:blank`. Corregido: `SpaceState::navigation_facts`
  y `restore_navigation_facts` (TDD, `s033_r1_state_seed_leaves_no_navigation_behind`) guardan lo
  que el espacio mostraba antes de sembrar y lo devuelven al terminar (el `navigationId` sigue
  siendo monótono). Ahora el panel dice «Sin página · Sin URL» con el chip de la sesión.
- **R2 — Formato nuevo `nautaz.state/v2` en vez de un campo opcional en `v1`.** Un Nautaz anterior
  que lea un archivo cifrado responde `STATE_FORMAT` («formato no soportado») en lugar de
  intentar leer cookies que no están; el archivo plano sigue siendo `v1` byte a byte. `v2` es un
  sobre JSON: `format`, `createdAt`, `nautazVersion`, `encryption {algorithm:"AES-256-GCM",
  keySource:"secret-service", keyId, nonce}` y `ciphertext` (base64 del `v1` cifrado). La
  cabecera es el AAD: cambiar cualquier campo o byte da `STATE_FILE_INVALID`.
  - **Clave:** una por usuario, aleatoria de 256 bits, en el Secret Service (elemento «Nautaz
    state file key», atributos `xdg:schema=com.nautaz.StateKey`, `application=nautaz`,
    `key-id`), creada en el primer guardado cifrado dentro de la colección por defecto; se
    reutiliza después. El archivo solo lleva el `keyId`. Sin Secret Service, colección bloqueada
    o clave de otra máquina → `STATE_KEY_UNAVAILABLE` con la causa, `keyId` y `keySource`.
  - **Criptografía:** `ring` 0.17 y `base64` 0.23, ya en el árbol (por `rustls`/`ureq` y
    `nautaz-update`): ningún crate nuevo, `Cargo.lock` solo gana dos líneas de dependencias.
    Código en `crates/nautaz-import/src/state_key.rs` (mismo patrón que el `Keyring` de la 017,
    `zbus` 6, llamada acotada a 10 s en un hilo); las claves viven en `Zeroizing` y nunca salen
    en `Debug`, respuestas, errores ni registros.
  - **Pruebas:** TDD del sobre (`s033_r2_*` en `nautaz-protocol` y `nautaz-import`, con un
    almacén en memoria). Para el E2E existe un llavero de prueba **solo en builds debug**
    (`NAUTAZ_TEST_STATE_KEYRING=<carpeta>`, `keySource:"test-keyring"`); los binarios release lo
    ignoran. Medido aquí: gnome-keyring en marcha con la colección por defecto desbloqueada; la
    prueba ignorada `s033_real_secret_service_roundtrip` y el E2E con
    `NAUTAZ_E2E_REAL_KEYRING=1` pasan contra el Secret Service real (141/0). Sin Secret Service
    se mide con un daemon cuyo `DBUS_SESSION_BUS_ADDRESS` apunta a un bus inexistente.
- **R3 — Carpeta de estado como tipo de `artifacts`.** Nuevo tipo `state` (`--state-dir` >
  `NAUTAZ_STATE_DIR` > guardada con `setDirs` > `<artifacts>/state`), sin cuota y nunca podado
  (protegido como `baselines`). `state` acepta `name` (nombre de archivo, ≤ 128 bytes, sin `/`,
  `\`, `..` ni punto inicial) además de `path`; la carpeta se crea 0700 en el primer guardado. Un
  `path` absoluto directamente en esa carpeta también vale; subcarpetas no. Por MCP, `act`
  `action:"state"` solo con `name`: `path`, `..`, subcarpetas y enlaces simbólicos se rechazan;
  `state` sigue fuera de `inspect` y de los planes `run`, y `policy.state`/`policy.evaluate`
  siguen sin poder cambiarse por MCP.
- **R4 — `world:"main"` como tercera llave.** Interruptor de proceso
  `--allow-evaluate-main-world` (o `NAUTAZ_ALLOW_EVALUATE_MAIN_WORLD=1`), válido solo junto a
  `--allow-evaluate` (`INVALID_ARGUMENT` si va solo; ningún cliente lo transporta), **y**
  `policy {evaluate:"main"}` (nuevo valor; `allow` no basta: `POLICY_DENY` nombrando `main`).
  Sin `world`, el mundo aislado sigue por defecto incluso con `policy main`. Solo `f0`
  (`Runtime.evaluate` sin `contextId` en la sesión de la página). La redacción del resultado y
  los límites son los mismos; la evidencia guarda el `world`. Por MCP se puede pedir
  `world:"main"` en `act` `evaluate`, pero las tres llaves solo las pone el usuario.
- **R5 — Sin bloqueo automático de terceros; receta con `route`.** `route` (026) ya cubre el caso
  y evita una segunda política de red. Para que la receta sea limpia, `route` acepta ahora
  `continue:{}` (sin cabeceras) como paso sin cambios: regla «permitir» del propio origen antes de
  un `abort` comodín (la primera regla gana; el `regex` de Rust no tiene *lookahead*). Cambio en
  `nautaz-protocol/src/route.rs` (TDD; antes `continue` exigía al menos una cabecera). Receta 23
  de la skill.

## Archivos compartidos con la 032

Solo se añadieron entradas, sin reestructurar:

- `crates/nautaz-protocol/src/artifacts.rs`: `ArtifactKind::State` tras `Har`/`Traces` (8
  tipos), flag/env/subcarpeta, `ArtifactsQuery.state` y mensajes.
- `crates/nautaz-runtime/src/artifact_dirs.rs`: `category(State) => None` y `state` en las
  carpetas protegidas del `layout`.
- `crates/nautaz-desktop/src/i18n.rs`: clave `ArtifactsState` (484 claves);
  `crates/nautaz-desktop/src/artifacts_model.rs`: etiqueta y campo `state`.
- `crates/nautaz-interfaces/src/mcp/catalog.rs`: `state` en el enum y en los objetos de `act`,
  y una frase en su descripción. Catálogo `tools/list` 14 366 → 14 437 B (+71), por debajo del
  tope de 14 500 de la 032: no se sube.
- `crates/nautaz-protocol/src/route.rs`: `continue:{}` (R5).

## Evidencia

- `cargo test --locked`: 700 pruebas (106 raíz + 2 arquitectura + 3 contrato + 26 import (+1
  ignorada, Secret Service real) + 94 interfaces + 307 protocolo + 116 runtime + 11 theme + 35
  update); `cargo test --locked -p nautaz-desktop`, `cargo fmt --check`, `cargo check --features
  cef-check,desktop`, `clippy` 1.100 (raíz y `nautaz-cef`/`nautaz-desktop`) con `-D warnings`
  y `scripts/audit.sh` en verde.
- `e2e_s3_storage027.py` (headless, ampliado con 52 comprobaciones de la 033): 143/0/0 con el
  llavero de prueba, tres corridas; 141/0/0 con el Secret Service real.
- `e2e_s3_state_ui.py` (ventana, `DISPLAY=:1`): 19/0; capturas del panel, del menú «Sesión» y de
  dos paneles con su chip revisadas.
- Regresiones: `e2e_s2_mcp.py --headless` 73/73, `e2e_s3_cookies.py` 65/0/0,
  `e2e_s2_evidence.py` 21/21, `e2e_s2.py --headless` 171/171, `e2e_s3_network.py` 76/0/0.
- Skill: `commands.md`, `mcp.md`, `errors.md`, `recipes.md` (21–23), `cli-and-daemon.md` y
  `SKILL.md`; `check_examples.py` sin fallos.

## No objetivos

- Perfiles persistentes completos (spec 020) y la API JavaScript (spec 022).
- Relajar la doble llave de `evaluate`.
- Cifrado en Windows/macOS (fuera de Linux, `STATE_KEY_UNAVAILABLE`; spec 034).
