# 057 — Nautaz sin motor: agentes, proyectos e informes

> **Estado:** in-progress — 2026-12-27 — hechas en Linux las cuatro fases (N01–N13): servicio, CLI y ventana sin motor, informes, proyectos e inicio. D1–D3 decididas según la propuesta. Falta validarla en Windows y macOS (C2 de la [058](058-cierre-motores-opcionales.md)); un `serve` en marcha se reinicia a mano para usar un motor recién instalado (N02).

> **Principio (decisión del usuario, 2026-12-27):** los cuatro motores (Chromium, Firefox, WebKit y Servo) son opcionales. Nautaz se inicia sin ninguno y sigue siendo útil: configurar agentes, gestionar proyectos, consultar informes anteriores y administrar motores. Chromium es solo el recomendado.

## Problema y resultado esperado

Sin motor, Nautaz hoy es un modo de diagnóstico: no hay ventana, `serve` termina con error y casi todos los comandos responden `ENGINE_UNAVAILABLE`. Quien instale la variante ligera debe encontrar una aplicación completa a la que solo le falta abrir páginas.

Resultado: la ventana, el servicio y la CLI arrancan siempre. Lo que necesita un motor lo dice y ofrece instalarlo; lo demás funciona igual con o sin motor.

## Punto de partida (0.10.0)

| Función | Hoy | Falta |
| --- | --- | --- |
| Configurar agentes | `nautaz connect` y `doctor` no usan CEF; el asistente llega a la ventana por el puerto `AgentConnect` | Que la ventana exista sin CEF; que `doctor` distinga «sin motor» de un fallo |
| Gestionar proyectos | Perfil `nautaz.project/v1`, solo con `nautaz gherkin --project` | Lista de proyectos y toda la interfaz: la ventana no conoce los proyectos |
| Consultar informes | Ejecuciones con `summary.json` y `report.html`; evidencias exportadas en `<artifacts>/evidence/<sesión>/` | Ningún índice ni pantalla de historial |
| Administrar motores | No existe | Lo define la [056](056-gestor-de-motores.md) |
| Servicio | `HostEngine` ya responde `artifacts`, `connections`, `profiles` y `activity` antes de delegar en el motor | `serve` exige el build con CEF |

## Alcance / no alcance

**Alcance:** arranque sin motor en ventana, servicio y CLI; estado de cada función según los motores disponibles; pantalla de inicio; lista de proyectos; historial de informes; `doctor` sin motor.

**No alcance:** instalar motores (056) y separar la ventana de CEF (055, E15), que son requisitos previos; editar archivos `.feature` o lanzar grabaciones visuales ([046](backlog/046-flujos-visuales-ejecucion-compartida.md)); generar informes nuevos a partir de evidencia no exportada; sincronizar proyectos o informes en la nube.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| N01 | Arranque sin motor | Con ninguno de los cuatro instalado, la ventana, `serve` y la CLI arrancan sin error, sin red y sin cambiar la configuración. El socket responde y `shutdown` cierra con orden |
| N02 | Motor instalado en caliente | Al instalar el primero, la ventana y el servicio pueden crear espacios sin perder proyectos, conexiones ni preferencias. Si hace falta reiniciar un proceso, se pide y se explica |
| N03 | Quedarse sin motores | Borrar el último devuelve a este modo, sin tocar proyectos, informes ni perfiles |
| N04 | Funciones que requieren motor | `space.create` y lo que depende de un espacio dan `ENGINE_NOT_INSTALLED` con el comando sugerido. `capabilities` informa `engines: []` y qué comandos están disponibles. En la ventana, la acción se ve deshabilitada, con el motivo e «Instalar motor» |
| N05 | Servidor y CI estrictos | `serve --require-engine [motor]` falla al arrancar si no está. Sin la opción, el servicio arranca y falla cada petición que lo necesite. `nautaz gherkin` termina antes de ejecutar con la salida de infraestructura (3) |
| N06 | Agentes | Asistente «Conectar mi agente», conexiones y permisos funcionan sin motor. `doctor` verifica ejecutable, endpoint y MCP, marca la prueba de navegación como omitida con motivo y no la da por superada ni por fallo de conexión |
| N07 | Lista de proyectos | Añadir una carpeta con un perfil `nautaz.project/v1`, crear un perfil inicial, validar, abrir la carpeta y quitar de la lista. Quitar nunca borra archivos. Se muestran suites, viewports, errores de validación y motores necesarios |
| N08 | Ejecutar un proyecto | «Ejecutar» usa el mismo camino que `nautaz gherkin --project`. Sin el motor necesario, muestra cuál falta y no inicia nada |
| N09 | Historial de informes | Lista las ejecuciones de los proyectos registrados y las evidencias exportadas, con fecha, proyecto, resultado, motor y tamaño. Filtra por proyecto, resultado y fecha. Una carpeta movida, podada, incompleta o de un esquema desconocido se indica y no rompe la lista |
| N10 | Abrir un informe | El detalle sale de los JSON, dentro de la ventana. El HTML completo se abre en el navegador del sistema por una orden del usuario, sin *shell*. Nunca se ejecuta contenido del informe en la ventana |
| N11 | Seguridad de rutas | Solo se leen informes dentro de carpetas registradas o de artefactos. Se rechazan enlaces que salgan de ellas. Los límites de tamaño y número evitan bloquear la interfaz; la lectura va fuera de su hilo |
| N12 | CLI equivalente | `nautaz projects list|add|init|validate|run|remove` y `nautaz reports list|show|open` con salida JSON, sin daemon, motor ni `DISPLAY` (`open` sí necesita escritorio) |
| N13 | Presentación | Inicio con cuatro accesos: Agentes, Proyectos, Informes y Motores. ES/EN, teclado, nombres accesibles, ambos temas y estados vacíos con una acción siguiente |

## Diseño

**Motor ausente como estado normal.** El `EngineRouter` de la 056 admite cero motores. El host sigue atendiendo lo suyo (conexiones, perfiles, actividad y artefactos) y devuelve N04 para el resto. El modo de diagnóstico actual desaparece como caso aparte cuando este lo cubra.

**Proyectos.** `<config>/projects.json` (`nautaz.projects/v1`, escritura atómica, 0600) guarda solo la ruta del perfil, un nombre visible y el último uso. El archivo del proyecto sigue siendo la única fuente de su contenido. La validación reutiliza `gherkin_project.rs`.

**Informes.** No hay base de datos: el historial se obtiene de las carpetas, para que borrar o mover archivos no deje datos falsos. Un índice en caché es opcional y reconstruible. Las ejecuciones se leen de `summary.json` (`nautaz.project-run/v1`) y las evidencias de `timeline.json` (`nautaz.evidence/v1`).

**Límite conocido.** Exportar un informe depende hoy del motor (`crates/nautaz-cef/src/engine/report.rs`). Sin motor se consultan los ya exportados; la evidencia de una sesión no exportada se pierde al cerrarla, igual que ahora.

**Puertos.** `nautaz-desktop` no puede depender de `nautaz-interfaces`. Proyectos e informes llegan a la ventana por un puerto implementado en el crate raíz, como `AgentConnect`.

## Decisiones

Tomadas con el plan que aprobó el usuario (2026-12-27).

| ID | Decisión | Resultado |
| --- | --- | --- |
| D1 | Edición de proyectos en la ventana | Primera entrega: añadir, crear perfil inicial, validar y ejecutar. Editar suites y viewports, después |
| D2 | Pantalla de inicio con motores instalados | Mostrarla si no hay espacios abiertos; con espacios, accesible desde la cabecera |
| D3 | Proyectos e informes por MCP | No en la primera entrega: el catálogo apenas deja sitio (15 360 B) |

## Fases

1. **Servicio y CLI sin motor:** N01–N06, sobre las fases 1 de la 055 y la 056.
2. **Informes:** lectura y CLI, después la pantalla (N09–N11).
3. **Proyectos:** registro y CLI, después la pantalla (N07, N08, N12).
4. **Inicio** en la ventana (N13), con el puerto de superficie de la 055 (E15).

## TDD

Casos que deben fallar primero:

1. Host con cero motores: comandos propios correctos, el resto con `ENGINE_NOT_INSTALLED`; todos los comandos clasificados (N01, N04).
2. Paso de cero a un motor y de uno a cero, con estado conservado (N02, N03).
3. `--require-engine` con ninguno, con otro y con el pedido (N05).
4. `doctor` sin motor: etapa omitida, nunca superada (N06).
5. `projects.json`: ruta duplicada, perfil ausente o inválido, archivo corrupto y conservación de campos desconocidos (N07).
6. Lectura de informes: JSON truncado, esquema desconocido, carpeta podada, enlace hacia fuera y archivo demasiado grande (N09, N11).
7. `tests/architecture.rs`: este recorrido no llega a `nautaz-cef` (056, M17).

## Evidencia esperada

- E2E sin pantalla en un sistema sin ningún motor ni CEF: arrancar, conectar un agente con `HOME` aislado, añadir y validar un proyecto, listar informes de una fixture, recibir N04 al crear un espacio y cerrar.
- El mismo recorrido tras instalar un motor y tras borrar el último.
- E2E de ventana con capturas de los cuatro accesos, vacíos y con datos, ES/EN y ambos temas.
- `cargo test --locked`, `e2e_s3_connect042.py`, `e2e_s3_diag044c.py` y `e2e_s2_mcp.py --headless` sin regresiones.

## Riesgos

- **Alcance (medio):** proyectos e informes son funciones nuevas, no solo «quitar CEF». Las fases 2 y 3 pueden entregarse antes o después sin bloquear el instalador ligero.
- **Expectativas (medio):** «Nautaz sin motor» no navega. El inicio debe decirlo sin presentarlo como un error.
- **Privacidad (medio):** los informes pueden contener datos de las páginas probadas. No se envían, no se previsualizan en segundo plano y se respetan los permisos de sus carpetas.
- **Cambio de comportamiento:** los scripts que esperan que `serve` falle sin motor necesitarán `--require-engine`; hay que documentarlo.

## Evidencia de la fase 1 (2026-12-27, Linux)

**Hecho**

- **N01 (servicio y CLI):** `nautaz serve` del build por defecto arranca sin motor, `DISPLAY` ni red, y retira el socket con `shutdown`, SIGTERM y SIGINT (`crates/nautaz-runtime/src/no_engine.rs`).
- **N04 (protocolo):** `ENGINE_NOT_INSTALLED` antes de cualquier efecto (ni perfil de QA abierto, ni nombre resuelto, ni archivo creado). `capabilities` informa `engines: []` y los comandos disponibles. `needs_engine` clasifica todos los comandos con un `match` exhaustivo.
- **N05:** `serve --require-engine [motor]`; `gherkin` y `gherkin --project` terminan con salida 3 sin ejecutar escenarios y escriben sus informes.
- **N06 (CLI):** `doctor` verifica ejecutable, endpoint y MCP, y omite la navegación con `code` y `reason`. Devuelve `ok:true` y salida 0: ninguna etapa comprobada falla, igual que con `--no-isolated`.

**Verificación**

- `cargo test --locked`: 1296 pruebas. `e2e_s3_no_engine057.py`: 54/0/0 con el binario sin CEF.
- Con un build `cef-engine` real, sin pantalla: `e2e_s2.py` 171/171, `e2e_s3_connect042.py` 53/0/0, `e2e_s3_diag044c.py` 28/0, `e2e_s3_replay044b.py` 27/0, `e2e_s3_supervision042b.py` 64/0, `e2e_s3_handoff053.py` 58/0 y Gherkin (`e2e_s2_gherkin.py`, `e2e_s3_gherkin025.py`) en verde. `e2e_s2_mcp.py` 127/128: el fallo es la comprobación que necesita la feature `recording`, ausente en ese build.

**Pendiente de la fase 1**

- El comando sugerido de N04: hecho después, el mismo día (055 y 056). En Linux x86_64 el mensaje indica `nautaz engines install --from <file>` o el paquete completo.
- Un `serve` en marcha no adopta el motor recién instalado: hay que reiniciarlo a mano. La ventana sí ofrece reiniciarse.
- Sin ejecutar: Windows y macOS.

**Precisiones sobre el punto de partida**

- `activity` necesita un espacio, así que sin motor responde `ENGINE_NOT_INSTALLED`.
- `cookies sources`, `credentials list`, `state keyStatus` y `memory` no necesitan una página, pero los responde el adaptador de CEF: sin motor tampoco están disponibles. Moverlos al host sería un cambio aparte. `nautaz credentials` (CLI) no pasa por el servicio y no cambia.

## Evidencia de la ventana (2026-12-27, Linux)

`e2e_s3_engines_ui.py` con los paquetes reales y claves desechables: 54/0, con capturas ES/EN en claro y oscuro y una ventana de 720 × 480, revisadas.

- **N01:** la ventana de la base abre sin motor, sin conexiones de red y sin escribir nada en la carpeta del usuario. Atiende el socket.
- **N04:** «Grupo responsive», abrir un perfil de QA, las sesiones y el inspector dicen qué falta; el estado vacío y «Sesiones» llevan a «Instalar motor». El socket, la CLI y MCP reciben `ENGINE_NOT_INSTALLED`.
- **N06:** el asistente «Conectar mi agente» y `doctor` funcionan contra esa ventana.
- **N02:** tras instalar el primer motor se ofrece «Reiniciar Nautaz». Solo reinicia por orden de la persona: mismo proceso y argumentos, el socket se suelta y se vuelve a tomar, y las preferencias se conservan. Avisa de los espacios que se cerrarán.
- **N03:** al borrar el último motor, el siguiente arranque es de nuevo sin motor. Un motor dañado tampoco impide abrir la ventana: explica el fallo y permite reinstalarlo.
- **N13, en parte:** accesos a Agentes y Motores. Proyectos e Informes llegan con las fases 2 y 3.

**Límite:** pausar o revocar un agente vive en memoria, como antes de esta spec, así que reiniciar lo anula. El aviso de reinicio lo dice.

## Evidencia de las fases 2 a 4 (2026-12-27, Linux)

**Hecho**

- **N07, N12:** `projects.json` y `nautaz projects`. La validación usa el lector de `gherkin_project.rs`. `init` nunca escribe sobre un archivo y `remove` no toca ninguno. Un `projects.json` ilegible se explica y se guarda aparte al añadir otro proyecto.
- **N08:** `nautaz projects run` y «Ejecutar pruebas» siguen el camino de `nautaz gherkin --project`, tras comprobar perfil, socket, motor y secretos. Si falta algo, no crean carpetas ni espacios. En la ventana, la ejecución es un proceso hijo que habla con el socket de esa ventana: cancelar o cerrar Nautaz lo termina con orden (SIGTERM) y, si no responde, lo mata. `summary.json` se escribe al final y de una vez, así que una ejecución cortada nunca sale como superada.
- **N09–N11:** `nautaz reports` y la página «Informes», sin índice. El motor sale como «No consta» si el informe no lo dice. Los identificadores se resuelven otra vez dentro de las carpetas permitidas y no se siguen enlaces.
- **N13:** «Inicio» con Agentes, Proyectos, Informes y Motores, con y sin motor; con espacios abiertos se llega desde la cabecera.

**Diseño de la ventana.** «Proyectos» e «Informes» son páginas del área de trabajo. No son secciones de Ajustes, donde «Informes» ya son las marcas, ni ventanas modales: hay que ver la lista y el detalle a la vez y seguir los espacios durante una ejecución.

**Verificación**

- `cargo test --locked`: 1400 pruebas; `-p nautaz-desktop`: 298. Clippy sin avisos, `cef-check,desktop`, `scripts/audit.sh` y `cargo xwin check` (por defecto, `window` y `cef-check,desktop`) en verde.
- `e2e_s3_library057.py`, sin motor ni pantalla: 47/0.
- `e2e_s3_library_ui.py`, con paquetes reales y claves desechables: 55/0 con capturas y 55/0 sin ellas. Capturas ES/EN, clara y oscura, vacías, con datos y a 720 × 480, revisadas.
- Sin regresiones: `e2e_s3_no_engine057.py` 54/0, `e2e_s3_engines055.py` 72/0/1 (sin `--next`), `e2e_s3_engines_ui.py` 53/0 (sin `--full`), `e2e_s3_diag044c.py` 28/0, `e2e_s3_replay044b.py` 27/0, `e2e_s3_report044.py` 44/0, `e2e_s2_gherkin.py` 14/14, `e2e_s2_mcp.py --headless` 128/128, `e2e_s2.py --headless` 171/171, `e2e_s3_desktop_socket.py` 51/0, `e2e_s3_layout.py` 34/34, `e2e_s3_connect_wizard.py` 47/0 y `e2e_s3_redesign.py --real` 85/0.

**Sin verificar:** Windows y macOS (macOS tampoco se ha compilado), teclado físico y lector de pantalla (C5 de la 058). Los pendientes nuevos son C8–C11 de la 058.
