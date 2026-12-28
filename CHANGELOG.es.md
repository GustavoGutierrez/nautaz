# Registro de cambios

Aquí se documentan los cambios relevantes de Nautaz Browser. La versión en inglés es
[CHANGELOG.md](CHANGELOG.md); las dos tienen las mismas entradas en el mismo orden.

El formato sigue [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/) y el proyecto usa
[Versionado Semántico](https://semver.org/lang/es/). Mientras Nautaz sea 0.x, las funciones nuevas o
los cambios visibles suben el número del medio y las correcciones el último
(`.agents/skills/nautaz-versioning/SKILL.md`). Cada entrada es el cuerpo de su release de GitHub
(`scripts/release_notes.py`).

## [Unreleased]

## [0.12.0] - 2026-12-28

**Si usas el `.deb` en Linux, lee esto antes de actualizar.** Desde esta versión el `.deb` no
incluye navegador. Después de actualizar, ejecuta esto una vez, sin `sudo`, o pulsa «Instalar
Chromium» en la ventana:

```bash
nautaz engines install chromium
```

Hasta entonces Nautaz arranca, pero abrir una página responde `ENGINE_NOT_INSTALLED` con esa orden.
Tus ajustes, perfiles, evidencias y rutas (`/usr/bin/nautaz`, `/opt/nautaz`) siguen igual. En un
servidor, añade la orden a tu instalación, una vez por cada usuario que ejecute Nautaz. El `tar.gz`
completo, el AppImage, Windows y macOS siguen incluyendo Chromium.

### Añadido

- El navegador Firefox como segundo motor para pruebas sin ventana, en Linux x86_64 con el `.deb`
  o el `tar.gz` ligero (specs 047 y 056): `nautaz engines install firefox` o «Ajustes › Motores web». Se descarga
  de Mozilla, sin modificar (93 MB), se comprueba archivo por archivo con la firma de Nautaz y se
  prueba con una página real antes de usarlo. Se pide con `--engine firefox`,
  `space.create {engine}` o como predeterminado de `serve`. Admite 12 órdenes (navegar, clic,
  escribir, buscar, comprobar, capturar…), nunca recibe credenciales ni cookies, y su panel en la
  ventana muestra la última captura, no la página en directo. Chromium sigue siendo el recomendado.
- `nautaz engines install chromium firefox` instala varios motores con una sola pregunta.

### Cambiado

- El `.deb` de Linux es ahora el Nautaz ligero, sin navegador (spec 055): 18,6 MB en vez de 207 MB.
  Cada usuario instala Chromium, Firefox o los dos, sin root, en su propia carpeta. Las bibliotecas
  que necesitan los navegadores son paquetes recomendados: un `apt install` normal las trae, y con
  `--no-install-recommends` la instalación del motor nombra las que faltan.
- En Ubuntu 24.04 los navegadores instalados así conservan todo su sandbox, gracias al perfil de
  AppArmor del `.deb`. Con el `tar.gz` ligero, que no tiene perfil, Nautaz no instala Chromium allí
  y dice que uses el `.deb`; Firefox funciona con un sandbox reducido y lo avisa.
- Con el `.deb`, ejecuta `nautaz update install` sin `sudo`. Descarga y prueba todo, también los
  motores, y pide permiso solo para sustituir el paquete.
- `nautaz engines install` no se puede ejecutar como root: los motores son del usuario que los usa.
- `nautaz update install` actualiza todos los motores instalados y descarga solo lo que cambia.
- Cuando falta un motor, el error dice cómo instalar ese (`suggestedCommand`), no siempre Chromium.

### Corregido

- `nautaz engines install <motor>` vuelve a descargar una pieza dañada; antes pedía el archivo a mano.
- En un sistema sin controladores gráficos la ventana termina con un mensaje claro y los paquetes
  que hay que instalar, no con un error interno.
- Con el disco muy ocupado, `nautaz serve` podía terminar sin borrar su socket, y el arranque
  siguiente fallaba con `SOCKET_STALE` (desde la 0.11.0).

Firefox es una marca de la Mozilla Foundation en EE. UU. y otros países; Nautaz no está afiliado a
Mozilla.

## [0.11.0] - 2026-12-27

Nautaz ya no necesita un motor de navegador para arrancar: Chromium pasa a ser un paquete aparte, opcional y recomendado (specs 055, 056 y 057), y Nautaz avisa cuando hay una versión nueva y la instala cuando la apruebas (spec 059).

### Añadido

- Paquete ligero para Linux x86_64 (specs 055 y 057): una descarga de 18,6 MB con la ventana, el
  servicio, la CLI y MCP, sin motor de navegador. Sin motor se pueden configurar agentes,
  gestionar proyectos, consultar informes anteriores y administrar motores; lo que necesita una
  página responde `ENGINE_NOT_INSTALLED`. Los paquetes completos siguen igual.
- Chromium como paquete propio y firmado (specs 055 y 056): `nautaz engines
  list|install|verify|rollback|remove|default` y «Ajustes › Motores web». Se comprueba cada archivo
  y se abre una página real antes de usar el motor. Actualizar Nautaz descarga unos 43 MB, no todo
  Chromium otra vez.
- Actualizaciones con tu aprobación (spec 059): una tarjeta en la ventana, y `nautaz update
  check|install|rollback` en un servidor sin pantalla. Funciona con el `.deb`, el AppImage y las
  instalaciones hechas con `nautaz update setup`. Los agentes pueden ver que hay una versión nueva,
  pero ni MCP ni el socket pueden aprobarla. La búsqueda diaria se desactiva en «Ajustes ›
  Actualizaciones» o con `nautaz update auto-check off`.
- «Inicio», «Proyectos» e «Informes» en la ventana (spec 057), con `nautaz projects` y `nautaz
  reports` en la CLI: registrar proyectos, ejecutarlos, cancelar una ejecución y consultar
  resultados anteriores, también sin motor instalado.
- Un motor por espacio (specs 047 y 056): `serve --engine`, `NAUTAZ_ENGINE`, `gherkin --engine` y
  `engine` en `workspace create` de MCP. Un motor que falta es un error, nunca se sustituye por
  otro. Chromium es el único motor disponible en esta versión.
- `capabilities`, los informes y las referencias visuales indican con qué motor y versión se
  hicieron.

### Cambiado

- Nautaz consulta nautaz.dev al arrancar y una vez al día para buscar una versión nueva. La
  petición no lleva identificadores ni el número de versión (política de privacidad, sección 8).
- `gherkin` comprueba que el motor existe antes de empezar y, si falta, termina con salida 3.
- `click` responde cuando la página ha confirmado que recibió el clic (`received`), y con
  `INPUT_NOT_RECEIVED` si no lo hace en 2 s. Nunca se envía dos veces (spec 058).
- Los agentes pausados y revocados siguen así tras reiniciar Nautaz, hasta que los reanudes
  (spec 058).

### Corregido

- El primer clic tras cargar una página podía perderse, sobre todo con el equipo cargado, y
  `focus.after` podía llegar vacío (spec 058).
- La ventana podía cerrarse sola cuando Chromium tomaba una muestra de la pila de una orden en
  curso.
- `PROFILE_BUSY` y `SOCKET_BUSY` podían aparecer un momento después de cerrar Nautaz
  (`SOCKET_BUSY` todavía puede ocurrir en macOS).
- El servicio podía tardar en terminar con el disco ocupado, y la ventana responde a
  `capabilities` al momento aunque otra orden esté esperando.

### Notas

- La 0.10.0 y las anteriores no se actualizan solas: instala la 0.11.0 a mano una vez.
- En Windows y macOS, Nautaz avisa de la versión nueva y abre la página de descarga.

## [0.10.0] - 2026-12-11

Insights de rendimiento, errores con source maps y heap snapshots (spec 051), bóveda de credenciales con inicio de sesión por nombre (spec 052), ceder el control a una persona con espacios con nombre (spec 053) y un brillo de actividad del agente sobre cada espacio controlado en la ventana (spec 054).

### Añadido

- Atribución en `metrics` (spec 051): el elemento del LCP y sus fases (TTFB, retraso de carga,
  tiempo de carga, retraso de render), los elementos que causan el CLS con su puntuación, e INP
  con su objetivo y sus fases cuando ha habido una interacción.
- Comando `insights` (spec 051): ocho hallazgos medidos (`lcpBreakdown`, `renderBlocking`,
  `documentLatency`, `imageDelivery`, `clsCulprits`, `longTaskAttribution`, `thirdParties`,
  `cacheHeaders`) con una pista y un ahorro estimado solo cuando los datos lo dan; `crux:true`
  añade datos de campo, y `save`/`against` dan `fixed`/`improved`/`regressed`/`unchanged`. No es
  una nota de Lighthouse. También por MCP `inspect`, como paso de plan, en la evidencia, en la
  sección «Diagnóstico» del informe y en la pestaña «Rendimiento» de la ventana.
- Errores de JavaScript con pila (spec 051): excepciones no capturadas y rechazos de promesas en
  `console` y en la evidencia, resueltos con source maps (mismo origen o una carpeta local con
  `console {sourceMaps:{dir}}`) al archivo original, la línea y un fragmento de ±3 líneas; los
  marcos sin resolver dicen por qué (`notFound`, `crossOrigin`, `tooLarge`, `invalid`).
- Comando `heap` (spec 051): `snapshot`, `list` y `compare` de instantáneas del heap de JavaScript
  con un resumen (constructores principales, nodos DOM desconectados) y el crecimiento entre dos.
  Apagado por defecto: necesita `policy heap:"allow"` (nunca por MCP) y lease; nueva carpeta de
  artefactos `heap` con cuota propia.
- Bóveda de credenciales (spec 052): `nautaz credentials add|edit|remove|list` y la sección
  «Credenciales» de Ajustes, solo para cuentas de prueba o staging, cifrada con AES-256-GCM y una
  clave derivada de la clave de estado del Secret Service. `login {credential}` y
  `fill {credential, field}` escriben el valor desde el motor, solo en los orígenes de la
  credencial (`CREDENTIAL_ORIGIN_MISMATCH`), con TOTP opcional (RFC 6238) y verificación
  (`LOGIN_NOT_VERIFIED`). Necesita `policy credentials:"allow"`, que solo activa el usuario.
  También como pasos de plan y Gherkin y por MCP; la ventana muestra el chip «Sesión: <nombre>».
- Ceder el control a una persona (spec 053): `handoff` request/take/return/cancel y
  `wait {kind:"handoff"}`. Mientras se espera a la persona, las órdenes que actúan responden
  `HANDOFF_PENDING`; solo la ventana o la CLI local devuelven el control, nunca MCP. La ventana
  muestra una franja con el motivo y «Tomar el control» / «Devolver al agente», y una
  notificación del sistema opcional. Paso de plan (`PLAN_HANDOFF`) y paso Gherkin «una persona
  {string}».
- Espacios con nombre (spec 053): `space.create {name, reuse}` y `spaceName` en todos los comandos.
- Brillo de actividad del agente (spec 054): un halo perimetral animado y una matriz de
  micropuntos sobre cada espacio que un agente está cambiando, dibujados solo por la GPU de la
  ventana (las capturas y grabaciones quedan idénticas), con contraste que se adapta a páginas
  claras. Configurable en caliente en «Ajustes › Actividad del agente» o en `desktop.json`
  (`agent_activity_glow`); respeta el movimiento reducido.

### Cambiado

- El catálogo MCP crece a 15 351 bytes (tope 15 360) por `insights`, `heap`, `login`,
  `credentials` y `handoff`.
- El perfil `share` del informe también quita los fragmentos de código fuente y los nombres de
  archivo de las instantáneas del heap.
- Brillo de actividad del agente (spec 054): valores por defecto más visibles (halo `intensity` 1,
  `blur_radius` 48, `spread` 160; puntos `size` 1,4, `opacity` 0,4) y, en páginas claras, puntos
  con su propia `dot_matrix.opacity_on_light` (0,4 por defecto, también en Ajustes) que ya no se
  aclaran hacia el brillo bajo el halo, así que la rejilla se ve, discreta, también en páginas
  blancas.

## [0.9.0] - 2026-12-09

Exportar a Playwright y visor paso a paso (spec 050): un caso promovido se convierte en un archivo `@playwright/test` que corre con `npx playwright test` sin editarlo, y el informe portátil recorre una ejecución paso a paso con la página antes y después, su contenido, y la red y la consola de cada paso.

### Añadido

- `nautaz gherkin promote --format gherkin|playwright|all` (spec 050): escribe `<nombre>.spec.ts`
  con un `test()` que solo importa `@playwright/test`. Los localizadores pasan a `getByRole` (con
  la misma regla de nombre exacto que Nautaz), `getByText` y `locator`; las acciones, las
  aserciones `expect`, las esperas, `route` y la emulación pasan a sus llamadas de Playwright. Los
  secretos son `process.env.NAUTAZ_SECRET_<NOMBRE>` (listados en la cabecera, nunca un valor
  literal) y los archivos de `upload` y `fulfill.bodyFile` se unen a `NAUTAZ_UPLOADS`. Los pasos
  sin equivalente quedan como comentarios `// nautaz:` con el motivo, más `test.fixme` si rompen
  el flujo, y se listan en el resumen de `promote`. La salida es determinista. Probado con
  `@playwright/test` 1.65.2.
- `evidence start {captureSnapshots:true}` (spec 050): tras cada paso que cambia la página, la
  evidencia guarda el texto visible y las filas de accesibilidad (rol, nombre, estados, nunca
  valores de formulario), redactados como el resto de la evidencia. Límites `maxSnapshots`
  (≤ 200) y `maxSnapshotBytes`, con descartes contados.
- Visor paso a paso del informe (spec 050): la sección «Reproducción» muestra el fotograma antes y
  después del paso seleccionado y las pestañas «Página», «Red» y «Consola» de ese paso; cada
  pestaña dice por qué está vacía. ←/→ pasan de un paso a otro y cada paso tiene un enlace
  `#paso-N`. El informe sigue con un único script con hash y abre desde `file://`.
- La sección «Caso repetible» del informe muestra el `.spec.ts` generado con un botón Copiar
  cuando cabe en `maxHtmlBytes`.

### Cambiado

- El perfil `share` del informe también quita los nombres de los archivos subidos de todo el
  informe (pasos, eventos, aserciones y el caso), no solo de los campos de archivo.

### Corregido

- Ventana de escritorio: con un grupo responsive sincronizado, `scrollBy`, `touch` y `click`
  sobre un miembro podían fallar con `PROBE_FAILED: probe channel closed without payload`, porque
  la sonda de la sincronización se quedaba con la respuesta de la orden. Cada sonda tiene ahora su
  propio hueco de respuesta (antes fallaban 8 de 60 órdenes; ahora ninguna).

## [0.8.0] - 2026-12-09

Canopy para agentes (spec 049): `diagnose`, `spacing`, `cascade`, `annotate` y `reference` para implementar interfaz y corregir defectos visuales, veredictos antes/después, captura en la misma respuesta, localizadores por rol o texto, superposiciones más claras con un solo formato para las distancias dibujadas, y las mismas acciones por MCP y en la ventana.

### Añadido

- Canopy para agentes (spec 049): cinco acciones de `canopy` para implementar interfaz y corregir
  defectos visuales. `diagnose` explica por qué un elemento se ve mal (`clipped` por qué
  antepasado y cuántos px, `overlapped` por qué elemento y por qué, `truncated`,
  `overflowsParent`, `smallTarget`, `hidden`…) con una pista por defecto; `spacing` mide las
  separaciones y la alineación de elementos hermanos y marca las que se salen; `cascade` da la
  declaración ganadora de una propiedad con su selector, hoja y línea, las declaraciones a las
  que ganó y la cadena de `var()`; `annotate` dibuja llamadas numeradas y devuelve su leyenda;
  `reference` compara el viewport con una maqueta en PNG de la carpeta de subidas (1×/2×/3×),
  devuelve las zonas que difieren con sus elementos y puede superponer la maqueta o las
  diferencias.
- `save`/`against` en `diagnose` y `spacing`: veredicto de antes y después (`fixed`, `improved`,
  `unchanged`, `regressed`) de la misma lectura tras un arreglo.
- `screenshot` (`true`, `"viewport"`, `"fullPage"`) en `inspect`, `measure`, `find`, `highlight`,
  `draw`, `diagnose`, `spacing`, `annotate` y `reference`: la captura se toma con la
  superposición ya pintada y llega en la misma respuesta.
- Localizadores por `role` (+`name`) o `text` en `inspect`, `color`, `font`, `cssGrid`,
  `highlight`, `draw` y en `from`/`to` de `measure`; `measure` `to:{"box":"parent"|"viewport"}`.
- Ventana: el distintivo y el menú de Canopy muestran la capa de referencia y las anotaciones.
- MCP: las cinco acciones por `inspect` (lecturas) y `act` (cambios de la superposición).

### Cambiado

- Superposiciones de Canopy: trazos ajustados al píxel con halo de contraste y etiquetas que no
  salen de la página ni se pisan entre sí ni tapan los elementos anotados.
- Canopy: todas las distancias dibujadas (`measure`, `spacing`, reglas) usan el mismo formato,
  px CSS con un decimal como máximo y la unidad (`24px`, `4.5px`, `+6px`); `segments[].label`
  de `spacing` lleva ahora `px`. Los números de las respuestas no cambian.
- Los errores de Canopy sobre los que un agente puede actuar (`NO_MATCH`, `ELEMENT_NOT_FOUND`,
  `AMBIGUOUS_ELEMENT`, `STALE_REFERENCE`, `INVALID_SELECTOR`, `OUT_OF_VIEWPORT`) llevan `hint`.
- `canopy measure` acepta `role`/`name`/`text` en `from`/`to` (antes los rechazaba).
- El tope de `tools/list` de MCP sube de 14 750 a 14 850 bytes (14 803 medidos).

## [0.7.0] - 2026-12-08

Conexión guiada de agentes desde la línea de órdenes y la ventana (spec 042, corte A), supervisión de quién
actúa y perfiles de QA con nombre (spec 042, corte B), perfiles de navegador de Windows y macOS
solo donde están verificados (spec 042, corte C), grupos de revisión
responsive, auditorías de accesibilidad y maquetación por viewport con sus pestañas del inspector, simulaciones de revisión y hallazgos convertidos en comprobaciones (spec 043), un informe de QA portátil para
compartir con reproducción, sesiones convertidas en pruebas repetibles un ejemplo de CI, perfiles de proyecto de QA ejecutados como matrices de viewports en paralelo y diagnóstico con cascada de red y comparación de ejecuciones (spec 044) y una ventana de Ajustes nueva.

### Añadido

- `nautaz connect` configura un cliente MCP para que lance `nautaz mcp`: `list`, vista previa
  (plan y huella, sin escribir nada), `--apply [--expect HUELLA]`, `--revert`, `--manual` y
  `--json`. Clientes: Claude Code (`.mcp.json` del proyecto, o alcance de usuario con `claude
  mcp add-json`), Codex (alcance de usuario con `codex mcp add`), Cursor (`~/.cursor/mcp.json`
  o el `.cursor/mcp.json` del proyecto) y una opción genérica manual. Solo se toca la entrada
  `nautaz`: el resto del archivo queda byte a byte, una segunda aplicación da `unchanged`, una
  entrada que no escribió Nautaz es un `CONFLICT` y no se toca, se rechazan el JSON inválido y
  un archivo cambiado desde la vista previa, y `--revert` solo quita la entrada que escribió
  Nautaz. Las escrituras son atómicas. Comprobado con Claude Code 2.1.339 y Codex 0.174.0.
- `nautaz doctor [--json]` comprueba el ejecutable, el endpoint (ventana o `serve`), la
  negociación MCP y, en un espacio temporal aislado, una fixture local con un marcador (el
  espacio se cierra siempre). Por cliente informa `configured`, `serverVerified` y
  `agentConnected`; lo último exige una llamada real del host. Cada etapa fallida dice qué
  hacer.
- `nautaz mcp` registra el `clientInfo` del host (solo nombre y versión) para que `doctor`
  sepa que el agente se conectó de verdad.
- «Conectar mi agente» en la ventana: asistente de tres pasos (elegir agente, configurar,
  verificar) desde el espacio vacío y Ajustes › Agentes, que además resume cada cliente. Usa el
  mismo código de `nautaz connect`/`nautaz doctor` fuera del hilo de la interfaz, muestra el
  cambio exacto como diff de la entrada `nautaz` (los demás servidores solo se cuentan, nunca
  se muestran), aplica con la huella de la vista previa, ofrece la alternativa manual para
  copiar y revertir su propio cambio, elige la carpeta del proyecto con el selector del
  sistema, ejecuta las etapas del doctor con progreso y marca «agente conectado» solo tras la
  primera llamada del host. Cerrar no escribe nada.
- `audit` (spec 043, corte B): hallazgos de accesibilidad y maquetación por
  viewport para nombre accesible ausente, `alt` de imágenes, labels de formulario, overflow
  horizontal y contraste de texto calculable, cada uno `pass`/`fail`/`review`/`unsupported` con
  regla, localizador estable, motivo, cobertura y una huella que no cambia entre corridas.
  `canopy compare` lee un componente en dos a cuatro espacios a la vez, y `canopy align` con
  tolerancia convierte un desalineado en un hallazgo y una comprobación `assert` repetible.
  También por MCP (`observe audit`, `canopy compare`). Comprobaciones automáticas parciales, no
  conformidad WCAG.
- Pestañas «Accesibilidad» y «Comparar» del inspector (spec 043): auditan el espacio
  seleccionado, filtran por estado, regla y texto, muestran la cobertura y el aviso WCAG-EM,
  resaltan con Canopy el elemento de una fila, «Proponer comprobación» (copiarla o ejecutarla) y
  «Abrir evidencia»; comparan un componente en el grupo de revisión con el valor de cada espacio
  y los estados no encontrado/ambiguo. Ajustes › «Viewports» muestra una vista previa
  proporcional de cada preajuste.
- Simulaciones de revisión (spec 043): `emulation` `forcedColors`, `contrast`,
  `reducedTransparency` y `visionDeficiency`, `clear` para quitar una y conservar las demás, y
  `capabilities.emulation.simulations` dice si cada una solo cambia una preferencia del sitio o
  también cómo pinta Chromium; la pestaña Accesibilidad las lista con «Quitar».
- Hallazgos como comprobaciones (spec 043): cada hallazgo con ubicación persistente lleva
  `check`, un paso de plan `audit` tipado con `assert:true` que falla con `EXPECT_FAILED`
  mientras el defecto siga; `canopy style` propone una comprobación y acepta `expect`. La
  sincronización del scroll del grupo sigue también el contenedor principal de las SPA.
- Informe de QA portátil (spec 044, corte A): `evidence export` también escribe `report.html`,
  una página autocontenida que se abre sin conexión (resumen, condiciones, pasos, aserciones
  con sus diferencias visuales, hallazgos, consola, red, capturas, gráficos con vista de tabla
  y filtros por espacio, gravedad y tipo), más `ctrf-report.json` (CTRF 0.3.0). Por encima de
  `maxHtmlBytes` (20 MiB por defecto) pasa a `report.zip`. `exportPreview` enumera lo que se
  exportará sin escribir nada, y `export` con `expect` se niega con `EXPORT_CHANGED` si el
  resultado no coincide con la vista previa. El perfil `share` (por defecto) redacta los
  secretos conocidos (valores escritos, variables de plan sensibles, tokens de URL, cabeceras
  de `route`, en crudo, URL-encoded y base64), los nombres de archivo y las rutas locales; las
  capturas se pueden retirar con `exclude`, porque los píxeles nunca se redactan. En inglés o
  español (`locale`), marca Nautaz en claro y oscuro, CSP estricta y sin red.
- Marcas del informe: marcas guardadas con nombre, logos de emisor y destinatario, colores, pie
  e idioma (`artifacts` `reportBrands`, `setReportBrand`, `setDefaultReportBrand`,
  `deleteReportBrand`, `resetReportBrand`, `previewReportBrand`). Se exporta con `brand` (un id
  o una marca en línea), si no con la marca por defecto guardada y si no con la integrada de
  Nautaz. Los colores sin contraste suficiente se ajustan y se avisa. Por MCP se leen las
  marcas y se exporta por id. En la ventana, Ajustes tiene la sección «Informes»: la lista de
  marcas (añadir, duplicar, eliminar con confirmación, usar por defecto, volver a Nautaz), un
  editor con logos por ruta y miniatura («Buscar…» abre el selector de archivos del sistema
  filtrado a imágenes: el portal del escritorio, si no zenity o kdialog), un selector de color opaco con cuentagotas que toma el
  color de una página del mosaico, el contraste en vivo («Se verá como #…» si se ajusta) y una
  tarjeta de vista previa.
- Grupos de revisión (spec 043, corte A): `group` abre de 2 a 4 espacios a la vez con
  viewports guardados (móvil 390×844 DPR 3 táctil, tableta 820×1180 DPR 2 táctil, escritorio
  1440×900 DPR 1; editables, en `viewports.json`), con un conductor y sincronización opcional
  del scroll (misma sección y desplazamiento por `id` de elemento, si no la misma fracción) y
  de la URL, sin rebotes. Por encima del límite de espacios el error dice cuántos caben y no se
  crea nada; los leases se respetan por miembro y los resultados son por miembro. En la
  ventana: «Grupo responsive» abre los tres en un clic, los miembros van juntos en el mosaico
  con una etiqueta y la marca del conductor, una barra activa scroll, URL y el modo
  independiente/sincronizado, y Ajustes tiene la sección «Viewports». Por MCP: `workspace`
  `group` (crear, listar, estado, disolver, preajustes) y `act` `group` (navegar con un lease
  por miembro, sincronizar, actualizar); los preajustes guardados siguen siendo del usuario.
- Supervisión (spec 042, corte B): `nautaz mcp`, `nautaz cli` y `nautaz gherkin` marcan cada
  petición con su cliente (el nombre `clientInfo` del host MCP, una sesión por proceso de
  `nautaz mcp`; la CLI puede nombrarse con `NAUTAZ_CLIENT_NAME`). Las entradas de `activity`
  dicen quién (`client`, `via`, `connection`) y se filtran por ello (`from`); la ventana muestra
  un distintivo con el último cliente que cambió cada espacio («Cliente local» sin identidad,
  «Tú (ventana)» para ti) y la pestaña Actividad del inspector filtra por procedencia.
  `connections` lista los clientes y pausa (`CONNECTION_PAUSED`, sin aplicar nada; las
  lecturas siguen), reanuda o revoca (`CONNECTION_REVOKED` hasta que se reconecte) uno, también
  desde la nueva sección «Agentes» de Ajustes. El nombre lo declara el cliente y se puede
  falsear: no da permisos; los leases siguen siendo la única autoridad. Por MCP,
  `inspect connections` solo lista: un agente nunca pausa ni revoca a otro.
- La ventana muestra cada agente con su marca y su nombre de producto en lugar del id crudo de
  `clientInfo`: «Claude Code» con la marca de Claude, «Codex» con la de OpenAI, «Cursor», la
  marca de MCP para otros hosts, una terminal para la CLI y Gherkin y la marca de Nautaz para ti
  y la sincronización de grupos. Aparece en el distintivo «quién actúa», Ajustes › Agentes, el
  filtro de Actividad y las tarjetas y el resumen de «Conectar mi agente»; el nombre siempre
  acompaña a la marca y la descripción emergente conserva el `clientInfo` crudo y su versión.
  Las marcas son los archivos oficiales de cada empresa, usados solo para identificar al
  cliente (orígenes en `crates/nautaz-desktop/assets/agents/NOTICE.md`).
- Perfiles de QA con nombre (spec 042, corte B): `profiles` crea, lista y borra (con `confirm`)
  perfiles con sus propias cookies y almacenamiento que sobreviven a los reinicios, y
  `space.create {profile}` abre un espacio sobre uno. Se inicia sesión una vez desde la ventana
  (Ajustes «Perfiles de QA» → Abrir espacio, y «Control manual» en el menú del espacio para
  hacer clic y escribir en la página), se cierra el espacio y la sesión queda guardada. Un
  perfil se abre en un solo espacio a la vez, también entre procesos de Nautaz
  (`PROFILE_BUSY`); los espacios sin perfil nunca ven sus datos. Las cookies de sesión se
  conservan 30 días tras cerrar el espacio. Por MCP, `workspace profiles` los lista y
  `workspace create {profile}` abre un espacio sobre uno; crearlos y borrarlos sigue siendo
  del usuario.
- Los popups que abre un espacio con perfil de QA comparten su perfil (cookies y almacenamiento,
  sin un segundo reclamo) y se cierran con él; un espacio cuyo renderer falló conserva su perfil
  y se recupera con la sesión iniciada en el siguiente `navigate` (spec 042, corte B).
- Si se pausa o se revoca un cliente mientras corre una de sus órdenes, la orden termina y
  `connections list` dice qué aplicó (`afterPause`: `full`/`partial`/`none`, y los pasos hechos
  de un plan); Ajustes › Agentes lo muestra, por ejemplo «plan en curso al pausar · aplicado en
  parte · pasos: 3 de 5».
- Perfiles de navegador en Windows y macOS (spec 042, corte C): el importador conoce sus carpetas
  (`%LOCALAPPDATA%`, `~/Library/Application Support`) y sus claves (DPAPI sobre `Local State` con
  AES-256-GCM; el ítem «Safe Storage» del Llavero). Las cookies ligadas a la app de Windows
  (`v20`) nunca se abren y se cuentan en `skipped.appBound`. Hasta que pase la prueba manual en
  equipos reales, `cookies import` responde allí `COOKIE_UNSUPPORTED_PLATFORM` con el motivo y la
  alternativa (un perfil de QA); `NAUTAZ_COOKIE_IMPORT_PREVIEW=1` lo activa como vista previa.
  `capabilities.cookies` dice si se importa y si está verificado. La sección de sesión de la
  ventana lo explica y ofrece «Abrir Perfiles de QA», y «Desconectar» aclara que nunca toca el
  navegador ni el perfil de origen. En Windows los perfiles de QA viven en
  `%LOCALAPPDATA%\nautaz\qa-profiles`.
- Reproducción y caso repetible en el informe portátil (spec 044, corte B): el informe recorre
  los pasos, eventos de página y errores de consola grabados en sus tiempos con el fotograma
  de cada momento (anterior/siguiente, reproducir a 1–8×, barra de tiempo); solo muestra la
  evidencia, nunca toca el sitio probado ni ejecuta nada. La sección «Caso repetible» convierte
  la sesión en Gherkin (en el idioma del informe) y en un plan tipado hasta el primer fallo, con
  lo que hay que revisar, lo que no tiene paso y lo que se omitió; el texto escrito es siempre
  un marcador `${secret_…}`. `nautaz gherkin promote <timeline|carpeta de evidencia>` escribe
  `case.feature` y `case.plan.json` (`--until`, `--finding`, `--locale`, `--base-url`) y valida
  los dos sin conexión; nunca los ejecuta.
- Herramientas de revisión por MCP (specs 043 y 044, corte B), sin herramienta nueva: las
  simulaciones y `clear` por `act` `emulation` y como pasos de `run`, `observe` `audit` con
  `assert:true`, pasos `audit` en `run` (el `check` de un hallazgo se ejecuta tal como llega),
  `canopy style` con `expect` por `inspect` y como paso de `run`, y las `sections` `replay` y
  `case` del informe, que ahora se validan antes del daemon. `nautaz gherkin promote` sigue en la
  CLI: no es un comando del daemon, lee y escribe archivos por ruta y el caso ya llega al agente
  dentro del informe exportado.
- Runner Gherkin para CI (spec 044, corte B): cada escenario fallido se clasifica como aserción,
  timeout, cancelación o fallo de infraestructura, en el código de salida (1, 4, 5, 3), en JUnit
  (`<failure type>`, `<error type>`, `<skipped>`) y en la nueva salida CTRF (`--ctrf FILE`).
  `--retries N` (hasta 3) repite un escenario que falló por aserción o timeout y marca como
  intermitente el que pasa después, con `flakyFailure`/`rerunFailure` de Maven Surefire;
  `--evidence [--report-locale]` exporta un informe portátil por escenario. SIGINT/SIGTERM
  cancela el espacio en curso y escribe igualmente todos los informes. `examples/ci/` trae una
  app de fixture, una suite verde y otra roja a propósito, `run-qa.sh` (URL de staging, espera
  de disponibilidad, daemon headless, informes conservados siempre) y un workflow manual de
  GitHub Actions (`qa-example.yml`).
- Perfil de proyecto de QA (spec 044, corte C): un archivo `nautaz.project/v1` versionado con
  las features (URL base, suites con etiquetas, viewports, carpeta de artefactos, tiempo por
  paso, concurrencia, reintentos acotados, política de evidencia `always`/`onFailure`/`never` e
  idioma del informe). `nautaz gherkin --project FILE` lo comprueba antes de tocar el daemon
  (salida 2, `PROJECT_INVALID` con el campo; `--dry-run` resuelve todas las suites), ejecuta
  suites × viewports en hasta cuatro celdas en paralelo, cada feature en sus propios espacios
  limpios, y da a cada ejecución su propia carpeta con `summary.json`, un único CTRF y un
  `report.html` de la suite que enlaza el informe de evidencia de cada escenario. Un escenario
  repetido conserva el informe de su intento fallido en el JSON, el CTRF y el informe.
  `--artifacts-dir` lleva la salida a la carpeta de un CI; `run-qa.sh --project FILE` y
  `qa-example.yml` tienen un job de proyecto.
- «Diagnóstico» en el informe portátil (spec 044, corte C): cascada de red sobre un eje de
  tiempo común con las fases de conexión, espera y descarga de Resource Timing (una barra de
  inicio a fin y el motivo cuando el navegador las oculta, p. ej. otro origen sin
  `Timing-Allow-Origin`), cada petición y error de consola ligado al paso que estaba en curso,
  una tabla pasos ↔ peticiones ↔ consola, las métricas de laboratorio de la ejecución (mediana,
  rango y muestras de cada llamada a `metrics` y `trace`) y, con `evidence export {compare}`, la
  diferencia frente a otra ejecución con las métricas parciales marcadas y su motivo. Un filtro
  de texto libre se suma a los de espacio, gravedad y tipo. `metrics` devuelve ahora las fases de
  Resource Timing y `timeOrigin`.
- SARIF 2.1.0 (spec 044, corte C): una exportación con hallazgos de `audit` escribe también
  `report.sarif` (reglas con sus referencias WCAG, `kind`/`level`, ubicación lógica y la huella
  estable), también dentro del ZIP.

### Cambiado

- Códigos de salida de `nautaz gherkin` (spec 044, corte B): un daemon inalcanzable ahora es 3
  (infraestructura) en lugar de 2, un timeout 4 en lugar de 1 y una cancelación 5 en lugar de
  1. 0, 1 (aserción) y 2 (uso, archivos, parseo) no cambian; la línea de resumen añade
  `skipped`.
- Catálogo de herramientas MCP compactado de 14 739 a 13 750 bytes antes de añadir los grupos
  de revisión, los perfiles de QA, las conexiones y las herramientas de revisión (ahora 14 705 bytes, mismo tope de 14 750):
  descripciones más ajustadas, la lista de acciones de Canopy repartida entre `inspect`
  (lecturas) y `act` (cambios de la superposición) y sin las anotaciones con su valor por
  defecto. `workspace` se marca como de mundo abierto (`group create` carga páginas). Mismas
  herramientas y argumentos; el alias antiguo `inspect` `profile` sigue funcionando, pero ya no
  aparece en la lista.
- Preferencias pasa a ser el modal **Ajustes**: navegación con buscador a la izquierda, con
  secciones agrupadas (Apariencia, Ventana, Viewports, Sesiones, Grabaciones y capturas, Datos y archivos,
  Atajos de teclado, Acerca de Nautaz), y los ajustes a la derecha. Esc o un clic fuera lo
  cierra.
- Skill `nautaz-browser` (avisos W007, W011 y W013 de la revisión de seguridad): los ejemplos ya
  no llevan contraseñas ni PIN literales; una regla dice que el agente nunca escribe credenciales
  en una llamada y que prefiere la sesión del usuario o los secretos de Gherkin que define el
  usuario; la regla sobre el contenido no confiable de las páginas es más fuerte; `state
  keyDelete` se describe sin ejemplo ejecutable y el agente nunca lo ejecuta ni lo propone.

### Corregido

- `nautaz mcp` no encontraba Nautaz cuando un host de agentes lo arrancaba con el entorno
  limpio: Codex lanza los servidores MCP sin `XDG_RUNTIME_DIR` ni `USER`, así que el socket por
  defecto pasaba a `/tmp/nautaz-user/nautaz.sock` en lugar del de la ventana,
  `/run/user/<uid>/nautaz/nautaz.sock`. En Linux el endpoint por defecto recurre ahora a
  `/run/user/<uid>` (tuyo y con modo 0700) y nombra la alternativa de `/tmp` con tu cuenta en
  lugar de `$USER`. `nautaz doctor` y el paso «Comprobar» del asistente dicen qué endpoint usaría
  ese host y avisan si no coincide, y `nautaz connect` fija `--socket` en ese caso.
- La sección de red del informe portátil y la nueva cascada vuelven a llenarse: desde 044-A la
  exportación filtraba los registros de recursos por el inicio de la sesión en reloj de pared,
  pero esos registros usan el reloj monotónico del proceso, así que faltaban casi todas las
  peticiones.

## [0.6.1] - 2026-12-07

Dos correcciones de las herramientas de QA de diseño de la 0.6.0, encontradas en una QA real
de una aplicación Angular Material (spec 041).

### Corregido

- `canopy style` con `state` leía el primer fotograma de una transición CSS (el color normal o
  uno intermedio) en lugar del valor del estado forzado. Ahora las transiciones que arranca el
  estado forzado se terminan antes de leer, y las de vuelta después de quitarlo, así que nada
  queda desvaneciéndose (`state.transitions:"finished"`).
- `canopy font` `matching` podía elegir una cara sin cargar de una familia dividida por
  `unicode-range` (Google Fonts declara una cara por subconjunto y peso). Ahora la cara es la
  que cubre el texto del elemento, como la resuelve Chromium; cada cara informa `unicodeRange`
  y `selectedFaces` lista todas las caras que usa el texto.

## [0.6.0] - 2026-12-07

Reutilizar la sesión de una aplicación de una sola página: `cookies import` también trae
`localStorage` y `sessionStorage` (spec 040, Linux). QA de diseño sin JavaScript: estilos calculados con
estados forzados, selección de la cara de una fuente, comprobación de alineación y órdenes de
puntero por localizador (spec 041).

### Añadido

- `cookies import` acepta `include` (`cookies`, `localStorage`, `sessionStorage`; por defecto
  `["cookies"]`). Muchas aplicaciones de una sola página guardan el inicio de sesión en
  `localStorage`, así que con solo las cookies acaban en la página de login. Los almacenes se
  leen de una copia privada de la LevelDB del perfil (el navegador de origen puede seguir abierto
  y nunca se modifica) y se escriben en un espacio nuevo antes de que corra ninguna página del
  origen.
- `origins` limita el almacenamiento web a orígenes exactos (`http://localhost:4200`), siempre
  dentro de los `domains` obligatorios. `maxStorageBytes` acota una importación (50 MiB por
  defecto). Un origen por encima de los 10 MiB por área de Chromium, o fuera del límite, se omite
  entero, nunca se trunca.
- El resultado lleva solo recuentos (`localStorage:{origins, items, bytes, skipped}`). Los
  valores nunca aparecen en resultados, `status`, errores, actividad, evidencia, HAR ni logs, y
  `storage get` sigue redactando las claves sensibles. Los sitios sensibles siguen las reglas de
  las cookies (`SENSITIVE_SKIPPED`, `allowSensitive`).
- `sessionStorage` une las claves de todas las pestañas de un origen en la fuente. Una clave en
  la que las pestañas no coinciden se omite como `conflicting`.
- `cookies clear` `session:ID` también quita las claves de almacenamiento que escribió esa
  importación (`storageRemoved`), y `status.cookieSessions` muestra los recuentos.
- Errores nuevos: `STORAGE_SPACE_NOT_FRESH`, `STORAGE_SOURCE_UNREADABLE` (un almacén corrupto;
  no se importa nada, tampoco las cookies) y `STORAGE_IMPORT_FAILED`.
- `capabilities.cookies` anuncia `include` y las reglas del almacenamiento web. MCP `act` cookies
  acepta `include` y `origins`. La skill tiene una receta para sesiones de aplicaciones de una
  sola página.
- `canopy style` (spec 041): CSS calculado, de solo lectura, de cada elemento que encaja con un
  `ref`, `selector`, `text` o `role`+`name`, de una lista cerrada de propiedades de maquetación y
  aspecto (un conjunto por defecto si se omite; los atajos con lados iguales se pliegan, p. ej.
  `"border-radius":"4px"`), con `pseudo` (`::before`, `::placeholder`…) y `state` (`hover`,
  `focus`, `active`, `focus-visible`, `focus-within`, `visited`). El estado se fuerza con
  DevTools solo durante la lectura y siempre se quita; el ratón y el foco no se mueven. Sin
  lease; `content` y las propiedades con URL nunca se leen.
- `canopy font` informa `matching`: las caras `@font-face` de la familia (`src` redactado), la
  cara que elige el algoritmo de selección de CSS, `variable`, `synthesized:{bold,italic}`
  (reglas de Chromium) y un `mismatch`/`note` como «declared weight 600 has no face; the nearest
  available face is 700». También devuelve el `stretch` declarado, `variationSettings` y
  `font-synthesis`; `rendered` queda documentado como el nombre de la fuente en la plataforma
  (una fuente variable da el de su instancia por defecto).
- `canopy align`: compara una coordenada (`x`/`y`, `start`/`center`/`end`) de dos conjuntos de
  elementos, uno contra muchos o por parejas, con `delta` por pareja y un resumen (`tolerance`).
- `click`, `hover`, `scrollTo`, los extremos de `drag`, el clic de `act` y los pasos de plan
  aceptan `locator` (`role`+`name`, `name`, `text`, `selector`), resuelto al único elemento
  visible (si no, `ELEMENT_NOT_FOUND`/`AMBIGUOUS_ELEMENT`). También MCP `act`.
- `find` con un nombre exacto sin coincidencias devuelve candidatos `near` (nombres que lo
  contienen), p. ej. un botón llamado `add Create new universe` por la ligadura de un icono. La
  coincidencia exacta sigue por defecto.
- La skill tiene una puerta de decisión de QA de diseño y recetas de QA de diseño y de enlaces
  profundos en aplicaciones de una sola página.

### Cambiado

- `expect` `url` con un campo desconocido (`"contains":"/x"`) lista los campos de esa aserción y
  los modos de `match`.

### Corregido

- Los botones «Copiar» del panel Detalles del inspector ya no se superponen.

## [0.5.0] - 2026-12-07

El motor del navegador funciona en Windows, y en macOS como servicio (spec 034).

### Añadido

- Windows x86_64: el motor del navegador (Chromium) está activado: la ventana, `serve` y
  `--service` (spec 034, en validación). Los paquetes siguen sin firmar.
- macOS Apple Silicon: el motor funciona como servicio (`serve`, `--service`); las apps auxiliares
  inician el sandbox de macOS. La ventana todavía no está activada en macOS.
- Los jobs de release de Windows y macOS prueban el motor empaquetado con Chromium real.
- Versiones previas manuales (`v<versión>-rc.<n>`) desde `develop` para quien prueba, sin
  `latest.json`.
- Guía de prueba manual para Windows y macOS (`docs/probar-windows-macos.md`).

### Cambiado

- Windows: preferencias en `%APPDATA%\nautaz` y artefactos en `%LOCALAPPDATA%\nautaz\artifacts`.
- `latest.json`: Windows pasa a `stable` (`engine:"supported"`); macOS sigue en `preview` con
  `engine:"service"`. La web y las notas del release dicen lo mismo.

### Corregido

- Windows: el texto escrito (`type`, `fill`, teclas imprimibles) llega a la página; allí CEF arma
  el `WM_CHAR` con el código de tecla.

## [0.4.1] - 2026-12-07

Una corrección al cambiar el viewport con el DPR emulado, encontrada al probar nautaz.dev con
Nautaz.

### Corregido

- `viewport` (y `layout maximize fitViewport`) en un espacio con `dpr` emulado ahora cambia el
  tamaño de la página: la emulación del DPR fijaba la anchura y la altura anteriores y la página
  seguía maquetada con ellas.
- Las compilaciones release ya no avisan de un import sin usar en el código de la clave de estado.

### Añadido

- nautaz.dev: menú de navegación en móviles y botón «Volver arriba».

## [0.4.0] - 2026-12-07

Nautaz se hace público: una licencia nueva, una web con documentación, una skill para agentes en
skills.sh y un índice de descargas publicado con cada release. El navegador no cambia desde la 0.3.0.

### Cambiado

- **Licencia:** Nautaz Browser pasa a la PolyForm Strict License 1.0.0: se puede descargar y usar
  gratis con fines no comerciales, sin redistribuirlo ni hacer obras derivadas; el uso comercial
  necesita una licencia aparte del autor. La skill para agentes de `skills/nautaz-browser/` tiene
  licencia Apache-2.0 para que se pueda instalar y compartir.

### Añadido

- **Skill para agentes en skills.sh:** `npx skills add GustavoGutierrez/nautaz --skill
  nautaz-browser` instala la skill `nautaz-browser` en Claude Code, Codex, Cursor, Gemini CLI y
  otros agentes. Las skills internas del proyecto no aparecen en el instalador, y
  `skills/nautaz-browser.zip` sirve para los clientes que suben skills como archivo.
- Documentación inicial en nautaz.dev/docs (inglés y español): introducción, instalación, primeros
  pasos, MCP y la skill, Gherkin, y seguridad y límites.
- `latest.json` en cada release: un índice público y sin firmar de los paquetes de la versión
  (sistema, arquitectura, formato, URL, tamaño, SHA-256, paquete recomendado y si es vista previa),
  en `releases/latest/download/latest.json`. Las actualizaciones de una copia instalada siguen
  pasando por el manifiesto firmado `nautaz.update/v1`.
- Notas de versión en inglés y en español para cada versión (`CHANGELOG.md` y este archivo), que son
  el cuerpo del release de GitHub.
- Página nautaz.dev (inglés y español) con una sección de descarga que sugiere el paquete del
  sistema de quien la visita, modos claro y oscuro y el video de demostración.

## [0.3.0] - 2026-12-06

Seguimiento de las herramientas de pruebas para agentes de la 0.2.0: las aserciones y el snapshot
de accesibilidad llegan a los iframes cross-origin, Gherkin admite alias del proyecto y espacios
compartidos, las reglas de red funcionan en planes, MCP y *service workers*, y los archivos de
estado se pueden cifrar, nombrar y gestionar desde la ventana.

### Añadido

- **`expect`** (spec 029): `crossOriginFrames:true` resuelve localizadores y el texto de la página
  dentro de iframes cross-origin, con refs accionables `f<n>:r<m>` y `frameId` en `actual` y
  `candidates`. La diferencia visual detecta los píxeles con antialias por defecto
  (`ignoreAntialiasing:false` la apaga; `actual.antialiasedPixels`). La carpeta de referencias es
  configurable (`--baselines-dir`, `NAUTAZ_BASELINES_DIR`, `artifacts setDirs`) y la retención poda
  `diffs/` pero nunca las referencias.
- **Snapshot de accesibilidad** (specs 030 y 036): `snapshot mode:"ax"` es un 25–35 % más rápido y
  mapea los nodos en una sola evaluación; los iframes cross-origin, también los anidados, tienen su
  árbol AX real por sesiones DevTools por objetivo con las mismas refs que `dom`, y `scopeRef`
  funciona dentro de ellos. Los snapshots `interactiveOnly` son filas de acción compactas por MCP
  (20–45 % del snapshot DOM compacto). Las líneas base de los deltas se guardan por conjunto de
  parámetros (hasta cuatro por espacio). `AX_UNAVAILABLE` se informa ante un fallo real de DevTools.
  `dom` sigue siendo el modo por defecto.
- **Gherkin** (spec 031): alias declarativos del proyecto con `--steps FILE` (`nautaz.steps/v1`),
  `@shared-space` en una `Rule` (un espacio y un `Background` para sus escenarios),
  `--step-timeout` de 1000 a 60000 ms, `${secret_NAME}` dentro de los DocStrings de `plan.run`
  (redactado en todas las salidas), `suggest` rellena los parámetros tipados con el paso
  desconocido y los elementos `contenteditable` son `textbox`.
- **Red y entorno** (spec 032): pasos de plan `route` y `emulation`; MCP `workspace`
  `claim`/`release` y `consent` solo para rechazar; `fulfill.bodyFile` servido desde la carpeta de
  subidas (≤ 1 MiB); carpetas de artefactos `har` y `traces` con cuotas y
  `artifacts prune --category`; también se enrutan las peticiones `fetch` de los *service workers*;
  icono propio para el distintivo «Red simulada».
- **Archivos de estado** (specs 033 y 039): `state save {encrypt:true}` escribe `nautaz.state/v2`
  (AES-256-GCM con una clave por usuario en el Secret Service); `state` por `name` en una carpeta
  `state` (`--state-dir`, `NAUTAZ_STATE_DIR`, nunca se poda), también por MCP `act`;
  `state keyStatus` y `keyDelete` (nunca por MCP); chip y fila en «Sesión del navegador» de la
  ventana para un archivo de estado cargado; carpetas de estado, HAR y trazas en la sección
  «Grabaciones y capturas» de Preferencias.
- **`evaluate`** (spec 033): `world:"main"` ejecuta en el mundo principal de la página tras una
  tercera llave (`--allow-evaluate-main-world` más `policy evaluate:"main"`); `route`
  `continue:{}` deja pasar una petición para la receta «evaluate sin terceros».

### Corregido

- `state load` ya no deja la URL de siembra en el espacio, en sus eventos de navegación ni en el
  historial (`canGoBack:false`).
- Los pasos de plan que registra la evidencia ya no se duplican en el plan de reejecución.
- La detección de `ffmpeg` reintenta mientras el ejecutable sigue ocupado (`ETXTBSY`).

### Notas

- El cifrado de archivos de estado en Windows y macOS pasa a la spec 034, con el resto de esas
  plataformas.

## [0.2.0] - 2026-12-06

Herramientas para escribir y ejecutar pruebas deterministas con agentes: aserciones con diferencia
visual, un snapshot de accesibilidad con `find` y deltas, Gherkin con Cucumber Expressions,
interceptación y emulación de red, almacenamiento y estado de sesión portátil, además de importar
cookies de un navegador y grabaciones que muestran lo que hizo el agente. Primeros paquetes de
Windows y macOS, como vista previa sin firmar.

### Añadido

- **Cookies de un navegador instalado** (specs 017 y 018): `cookies` (`sources`, `default`,
  `setDefault`, `import`, `list`, `clear`) copia las cookies de dominios explícitos de un perfil de
  Chrome, Brave, Chromium, Edge o Vivaldi en Linux a un espacio. Los valores nunca aparecen en
  ninguna salida; los sitios sensibles se omiten salvo `allowSensitive` y las cookies ligadas al
  dispositivo (`cf_clearance`, `__cf_bm`) nunca se importan. La ventana tiene un menú «Sesión del
  navegador» por panel, un chip de sesión y un perfil por defecto en Preferencias.
- **Grabaciones** (spec 019): el cursor del agente y las marcas de sus acciones (clics, arrastres,
  rueda, táctil, rótulos de teclas y escritura con el texto sensible como `•••`) se dibujan en el
  vídeo por defecto; `format:"mp4"` (VP9 nativo) y `codec:"h264"` (`ffmpeg` del sistema); sesiones
  de hasta 2 h con las pausas recortadas; comando `artifacts` con carpetas de salida por tipo y
  formato de grabación por defecto; sección «Grabaciones y capturas» en Preferencias.
- **Límites de subida**: configurables por archivo y en total (por defecto 4 y 8 GiB), con su
  sección en Preferencias.
- **MCP 2026-07-28** (spec 021): `nautaz mcp` sirve 2025-11-25 y 2026-07-28 a la vez, con
  resultados compactos de `snapshot` y `status` por defecto (`detail:"full"` para el JSON
  completo), un catálogo de herramientas un 42 % más pequeño y capturas como imágenes MCP con
  `inline:true`.
- **`expect`** (spec 023): una aserción determinista por llamada (texto, URL, título, recuento,
  estado, valor, atributo, captura, `not`), con reintento hasta `timeoutMs`, detalles y candidatos
  en `EXPECT_FAILED`; comparación visual con referencias con nombre y máscaras; pasos de plan y MCP.
- **Snapshot de accesibilidad** (spec 024): `snapshot mode:"ax"` con las mismas refs que `dom`,
  `interactiveOnly`, `scopeRef`, snapshots `delta`/`since` y el comando de solo lectura `find`.
- **Gherkin con Cucumber Expressions** (spec 025): registro estático de 65 pasos en inglés y
  español con parámetros tipados, DataTables y DocStrings, `--dry-run`, `--list-steps`, `suggest` y
  salida Cucumber Messages NDJSON.
- **Red y entorno** (spec 026): `route` opcional (abort, fulfill, continue), emulación de red, CPU,
  geolocalización y permisos por espacio, `har` y `trace`, todo accesible por MCP; distintivo «Red
  simulada» en la ventana.
- **Almacenamiento, estado y `evaluate`** (spec 027): `storage` para localStorage, sessionStorage e
  IndexedDB de los orígenes cargados; archivos de estado portátiles `nautaz.state/v1`; `evaluate`
  en un mundo aislado tras dos llaves, ninguna accesible por MCP.
- **Paquetes de Windows x86_64 y macOS Apple Silicon** (spec 028): instalador NSIS por usuario y zip
  portátil para Windows, `.dmg` para macOS, compilados en el CI de release. Vista previa sin firmar:
  el motor del navegador responde `UNSUPPORTED_PLATFORM` en ambos hasta la spec 034.

### Corregido

- `serverInfo.version` de MCP informa la versión del producto.
- El clic sobre una ref espera al frame desplazado antes de enviar el clic.
- La detección de `ffmpeg` se reintenta tras agotar el tiempo de la prueba.
- Las carpetas de artefactos rechazan los alias `/private` de macOS de carpetas del sistema.
- `serve` responde `UNSUPPORTED_PLATFORM` fuera de Linux, igual que la ventana.
- Dependencias actualizadas por avisos de RustSec (`curve25519-dalek`, `url`, `pin-project-lite`).

## [0.1.5] - 2026-11-20

Primera versión publicada: Nautaz Browser para Linux x86_64.

### Añadido

- Chromium real (CEF 154) en espacios aislados, controlado por agentes desde la CLI `nautaz`, un
  daemon por socket local (`serve`), MCP por stdio y un runner Gherkin nativo; `plan` para scripts
  de varios pasos y `cancel` prioritario.
- Control y observación: refs ligadas a la identidad del elemento, snapshots del DOM, `wait`,
  `act`, clics, escritura, gestos táctiles, desplazamiento, diálogos y popups, descargas y subidas,
  iframes cross-origin, `text`/`html`/`meta`, capturas, exportar a PDF, grabaciones WebM, líneas de
  tiempo de evidencia, consola, recursos, métricas, CrUX, emulación y gestión explícita del
  consentimiento.
- Modo sin pantalla nativo en Linux (sin `DISPLAY` ni Xvfb), modo servicio, aislamiento de fallos
  por espacio y cuotas y retención de artefactos.
- Ventana de escritorio: un espacio de trabajo en mosaico que sirve el mismo socket, con inspector
  (consola, red, actividad, SEO y rendimiento), herramientas de diseño Canopy, memoria por espacio,
  elección de monitor, temas claro y oscuro e inglés y español; las órdenes de los agentes ya no
  bloquean la ventana.
- Paquetes para Ubuntu 20.04 o posterior: `.deb`, `tar.gz` y AppImage con sus archivos SHA-256, un
  SBOM CycloneDX y un informe de licencias; actualizaciones firmadas sin red con instalación lado a
  lado y rollback (`nautaz update`, F46).
