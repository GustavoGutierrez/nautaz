# 018 — Gestión de sesiones importadas en la ventana

> **Estado:** done — 2026-12-06 — revisión con ratón y teclado reales verificada manualmente por el usuario (2026-12-06). Historial (2026-11-28): implementado en la ventana (sección «Sesión», chip, perfil por defecto, hook `ui.session`); 13 pruebas TDD en `nautaz-desktop`, `e2e_s3_session_ui.py` 28/0 con la ventana real y fuentes sintéticas, regresiones de ventana en verde. Categorías sensibles en la sección (R09–R10, 2026-11-28): 3 pruebas TDD nuevas (132 en `nautaz-desktop`), `e2e_s3_session_ui.py` 30/0. Falta la revisión manual con ratón y teclado reales y el cierre de la 017 (R16).

## Objetivo

Que el usuario conecte y desconecte, desde la ventana de escritorio, la sesión de su navegador
(cookies importadas) en cada espacio, sin escribir comandos, y vea de un vistazo qué espacio
tiene qué sesión.

## Alcance / no alcance

Alcance:

- Sección **«Sesión»** en el menú «…» de cada panel:
  - selector de navegador y perfil alimentado por `cookies sources` (nombre visible del perfil,
    marca del último usado y del valor por defecto);
  - campo de dominios (obligatorio, lista separada por comas, validada con las mismas reglas que
    el protocolo) o casilla explícita «Todos los dominios» con aviso de lo que implica;
  - casilla «Incluir cookies de sesión» (por defecto activa);
  - **aviso de Google** cuando se marca la categoría Google (desde R09; sin marcarla, sus
    cookies se omiten y no hay nada que confirmar) y los dominios incluyen un servicio de Google (`google.com`,
    `youtube.com`, `gmail.com`, `googleusercontent.com`… y dominios de país; lista en
    `nautaz-protocol`, `signout_risk_domain`): Google cerrará probablemente la sesión en el
    navegador de origen y la copia de Nautaz puede dejar de funcionar (verificado el
    2026-11-28, ver riesgos de la 017); recomienda un perfil menos crítico. «Conectar» queda
    deshabilitado hasta marcar «Entiendo el riesgo y quiero conectar». «Todos los dominios»
    exige la misma confirmación siempre (el perfil puede tener sesión de Google). La
    confirmación se reinicia al cambiar el aviso y tras conectar. Alternativa recomendada:
    [spec 020](backlog/020-perfiles-de-sesion-persistentes.md);
  - **sitios sensibles** (017 R18–R19): por cada categoría sensible que tocan los dominios
    escritos (Google, Microsoft, Apple, redes sociales, correo, identidad y contraseñas,
    compras y pagos, bancos) una casilla **desmarcada** con su riesgo en una línea; con
    «Todos los dominios», las ocho. Sin marcar, la importación las omite (no hace falta
    confirmar); marcar una añade `allowSensitive:[…]` y exige la confirmación (Google suma su
    aviso de cierre de sesión). Las cookies ligadas al dispositivo (`cf_clearance`,
    `__cf_bm`) no se ofrecen: nunca se importan;
  - botón **Conectar** → `cookies import` con `source:"ui"` en la actividad;
  - lista de las entradas de `status.cookieSessions` del espacio (navegador/perfil, dominios,
    `imported`, hora) con **Desconectar** por entrada → `cookies clear` `session:<id>`.
- **Chip** en la cabecera del panel con la sesión conectada (p. ej. «Chrome · Gus»; varias →
  «2 sesiones»), con tooltip de dominios; clic abre la sección «Sesión».
- **Perfil por defecto** en Preferencias: selector navegador/perfil (o «Automático») respaldado
  por `cookies setDefault` / `reset:true`, mostrando de dónde sale el efectivo (`via`) y avisando
  cuando `--cookie-source` o `NAUTAZ_COOKIE_SOURCE*` lo sustituyen.
- Errores visibles y traducidos (`COOKIE_KEYRING_UNAVAILABLE`, `COOKIE_SOURCE_NOT_FOUND`,
  `COOKIE_PROFILE_NOT_FOUND`, `COOKIE_SESSION_LIMIT`…), sin valores de cookies nunca.
- Gancho stdin de pruebas `ui.session` (`{space, open}`, `{space, connect:{from?, domains |
  allDomains, includeSession}}`, `{space, disconnect:<id>}`) que informa el estado de la sección
  y del chip; solo presentación, mismo camino que los controles.
- Textos ES/EN en `i18n.rs` (falta de traducción = no compila).
- Marca: skill `nautaz-brand` y `docs/manual-marca/` (tokens de `nautaz-theme`, sin HEX
  sueltos, el logo nunca como botón ni indicador; el chip usa los tokens de estado).

No alcance: importar otros almacenes (ver «Extensiones futuras» de la 017), ver valores de
cookies, editar cookies una a una, Windows/macOS.

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| R01 | La sección «Sesión» lista navegadores/perfiles de `cookies sources` | E2E de ventana con fuentes sintéticas (`NAUTAZ_COOKIE_SOURCE_DIR`, HOME temporal) |
| R02 | Conectar exige dominios o «Todos los dominios» confirmado | el botón queda deshabilitado sin dominios; `allDomains` pide confirmación |
| R03 | Conectar/Desconectar llaman al protocolo y reflejan `cookieSessions` | `ui.session` informa entradas tras cada acción; la página recibe/deja de recibir las cookies |
| R04 | Chip por panel con la sesión conectada | captura y `ui.view` informan el chip |
| R05 | Perfil por defecto en Preferencias con `setDefault`/`reset` | `cookies default` cambia; aviso si flag/env lo sustituyen |
| R06 | i18n ES/EN y marca | `cargo test -p nautaz-desktop`; revisión visual claro/oscuro |
| R07 | La UI no bloquea la ventana (spec 016) | `import` corre como tarea cooperativa; sin frames > 50 ms atribuibles |
| R08 | Aviso y confirmación para Google (marcado) y «Todos los dominios» | `ui.session` informa `warning` y rechaza `connect` sin `confirm` (`CONNECT_DISABLED`); con la casilla de Google y `confirm`, `cookies.warnings[0].code == "SOURCE_SIGNOUT_RISK"` |
| R09 | Categorías sensibles como casillas desmarcadas: las de los dominios escritos, todas con «Todos los dominios»; marcar una envía `allowSensitive` y pide confirmación; una marca que ya no aplica se ignora | TDD en `session_model.rs`; `ui.session` informa `sensitive:[{category,label,warning,allowed}]` y `warning.allowed` |
| R10 | Tras conectar, el resumen dice cuántas se importaron y cuántas se omitieron por sitio sensible (por categoría) y por estar ligadas al dispositivo | TDD de `import_summary`; E2E: `google.com` sin marcar → 0 importadas, `SENSITIVE_SKIPPED` y «Omitidas por ser sitios sensibles: Google 2» |

## TDD

Casos que deben fallar primero (lógica pura en `nautaz-desktop`):

1. Validación del campo de dominios (mismas reglas que `normalize_domain_filter`).
2. Texto del chip a partir de `cookieSessions` (0, 1, varias; nombre del perfil o carpeta).
3. Estado del botón Conectar (fuente elegida + dominios o «todos» confirmado).
4. Detección del aviso de Google en los dominios escritos y confirmación obligatoria.
5. (R09–R10) Casillas por categoría (`sensitive_choices`, `allowed_categories`), riesgo solo
   con categorías marcadas, `allowSensitive` en `connect_query`, textos de categoría y
   `import_summary`.
6. Modelo del selector desde `cookies sources` (predeterminado primero, nombre visible,
   marcas «predeterminado»/«último usado») y errores traducidos.

## Evidencia esperada

E2E de ventana (`e2e_s3_session_ui.py`, X11 sin robar foco) con fuentes sintéticas; capturas
claro/oscuro; regresiones de ventana (`e2e_s3_desktop_socket.py`, `e2e_s3_layout.py`).

## Implementación (2026-11-28)

- `crates/nautaz-desktop/src/session_model.rs` (puro, TDD, 13 pruebas escritas antes; rojo
  verificado con `unimplemented!()`): `picker` (opción «Predeterminado · …» sin `from`
  primero, luego cada perfil instalado con `from:{browser,profile}`), `parse_domains` (comas,
  espacios o `;`, `normalize_domain_filter`, sin duplicados, máx. 64), `risk`,
  `connect_query` (bloqueos `NoSource`/`NoDomains`/`InvalidDomain`/`TooManyDomains`/
  `NotConfirmed`), `disconnect_query`, `set_default_query`, `chip`, `session_row`,
  `error_text` (`COOKIE_*`, `LEASE_*`, `ENGINE_UNAVAILABLE`) y `via_text`.
- `crates/nautaz-desktop/src/session_ui.rs`: sección «Sesión» (va tras «Copiar ID/URL»,
  antes del viewport, la memoria y Canopy; el menú se desplaza si no cabe), chip con glifo de
  enlace (tokens `surface_muted`/`action`/`text`, sin HEX) que abre el menú, avisos en
  `warning`, errores en `danger`, «Perfil por defecto (sesiones)» en Preferencias (Automático
  = `reset:true`; nota «En uso: … (origen)»; aviso si `--cookie-source`/`NAUTAZ_COOKIE_SOURCE`
  lo sustituyen). Las fuentes se leen al abrir la sección o Preferencias si tienen > 30 s.
- Todas las acciones son `cookies` por `UiJob::Session` en `commands.rs`: tarea cooperativa
  con `execute_from(..., ActivitySource::Ui)` (el mismo camino que un agente; respeta el
  lease; la lectura del perfil va al worker). Textos ES/EN en `i18n.rs` (51 claves).
- Protocolo (017): `import` devuelve `warnings` (`SOURCE_SIGNOUT_RISK`), lógica pura en
  `nautaz-protocol`.
- Hook `ui.session` (solo stdin, no protocolo): `{space}` informa la sección (`open`,
  `sources.options`, `form`, `warning`, `connectEnabled`, `blocker`, `busy`, `notice`,
  `lastWarnings`, `sessions[].row`, `chip`); `{space, open}`; `{space, connect:{from?, domains
  (lista o texto), allDomains?, includeSession?, confirm?}}` rellena el formulario y pulsa
  «Conectar» (`CONNECT_DISABLED` con el bloqueo y la sección si el botón está deshabilitado;
  `UI_NOT_READY` antes de cargar las fuentes); `{space, disconnect:ID}`; `{default:{browser,
  profile}|"auto"}`. Las pulsaciones se ejecutan como tarea y la respuesta (`cookies` +
  `section`) se imprime al terminar. `ui.view` informa `sessions` (chip por panel).

## Evidencia (2026-11-28)

- `cargo test --locked`: 429; `cargo test --locked -p nautaz-desktop`: 129 (13 nuevas);
  `cargo clippy` (raíz y `-p nautaz-cef -p nautaz-desktop`, `-D warnings`) y `cargo fmt
  --check` limpios; `cargo build --locked --features desktop,recording` OK.
- `DISPLAY=:1 python3 examples/e2e_s3_session_ui.py target/debug/nautaz --shots …`:
  **28 PASS / 0 FAIL** (selector con nombres y marcas, bloqueos, aviso de Google y de «Todos
  los dominios», import/clear con `cookieSessions`, la página recibe y deja de recibir las
  cookies, actividad `source:"ui"`, chip de una y de dos sesiones en `ui.view`,
  `SOURCE_SIGNOUT_RISK` en una importación de Google confirmada, perfil por defecto con
  `setDefault`/reset). Capturas oscuro (menú, aviso de Google, chip, Preferencias) y claro
  (menú con sesión y aviso de «Todos los dominios»).
- Regresiones: `e2e_s3_cookies.py` headless 58/0/0; `e2e_s3_layout.py` 34/34;
  `e2e_s3_canopy.py --window` 14/0; `e2e_s3_desktop_socket.py` 47/0 (una primera corrida dio
  45/2 en W7, cierre por botón; la repetición pasó completa).
- Cerrado (antes pendiente para `done`, verificado manualmente por el usuario el 2026-12-06): revisión manual con ratón y teclado reales (combo, campo de
  dominios, casillas, chip) y R07 medido con `NAUTAZ_PERF` durante una importación real.

## Categorías sensibles (2026-11-28)

- `session_model.rs` (TDD; 3 pruebas nuevas y 2 adaptadas, rojo verificado con `todo!()` en
  `sensitive_choices` e `import_summary`: 5 fallos): `ConnectForm.allowed`,
  `sensitive_choices` (categorías de los dominios escritos con `sensitive_categories` del
  protocolo; las ocho con «Todos los dominios»), `allowed_categories`, `risk` (Google escrito
  sin marcar ya no pide confirmación: se omite; cualquier categoría marcada sí, Google con su
  aviso), `connect_query` con `allowSensitive`, `category_label`/`category_warning` e
  `import_summary` (importadas + «Omitidas por ser sitios sensibles: Google 2, Redes sociales 1.»
  + «Omitidas por estar ligadas al dispositivo (Cloudflare): N.»).
- `session_ui.rs`: bloque «Sitios sensibles: no se importan salvo que marques su categoría»
  bajo las casillas, una casilla por categoría y su riesgo en `text_muted` (en `warning` si
  está marcada); aviso de «Todos los dominios» actualizado; `ui.session` acepta
  `connect.allowSensitive` (`true` o lista) e informa `sensitive` y `warning.allowed`.
- `i18n.rs`: 19 claves nuevas ES/EN (427 en total).
- Evidencia: `cargo test --locked -p nautaz-desktop` 132; `DISPLAY=:1 python3
  examples/e2e_s3_session_ui.py target/debug/nautaz --shots …`: **30 PASS / 0 FAIL** (las
  ocho casillas desmarcadas con «Todos los dominios», Google marcado sin confirmar →
  `CONNECT_DISABLED` con Redes sociales sin marcar, `google.com` sin marcar → 0 importadas y
  resumen con lo omitido, Google marcado y confirmado → `SOURCE_SIGNOUT_RISK`). Capturas
  oscuro `s018-session-sensitive-categories.png` y `s018-session-google-warning.png`.

## Dependencias y riesgos

- Depende de 017 (contrato `cookies`, `cookieSessions`, fuente por defecto).
- Riesgo de que el usuario importe «todos los dominios» sin entenderlo: confirmación explícita,
  y los sitios sensibles quedan fuera salvo que marque su categoría (017 R19).
- El keyring puede pedir desbloqueo fuera de Nautaz; la UI debe explicar
  `COOKIE_KEYRING_UNAVAILABLE` sin reintentar en bucle.
