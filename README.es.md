<p align="center"><a href="README.md">English</a> | <b>Español</b></p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/manual-marca/assets/nautaz-firma-inversa.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/manual-marca/assets/nautaz-firma.svg">
    <img alt="Nautaz" src="docs/manual-marca/assets/nautaz-firma.svg" width="300">
  </picture>
</p>

<h1 align="center">Nautaz Browser</h1>

<p align="center"><b>Navega con propósito.</b> El navegador que tus agentes pueden controlar.</p>

<p align="center">
  Un navegador Chromium pensado para agentes de programación: manejan espacios aislados por un socket local, la CLI o MCP,<br>
  y tú ves en vivo cada página, petición y comando en un entorno de escritorio compacto.
</p>

<p align="center">
  <img alt="Versión 0.1.3" src="https://img.shields.io/badge/versi%C3%B3n-0.1.3-236F7A?style=flat-square">
  <img alt="Plataforma: Linux nativo" src="https://img.shields.io/badge/plataforma-Linux%20nativo-103E48?style=flat-square&logo=linux&logoColor=white">
  <img alt="Windows: previsto" src="https://img.shields.io/badge/Windows-previsto-lightgrey?style=flat-square">
  <img alt="macOS: previsto" src="https://img.shields.io/badge/macOS-previsto-lightgrey?style=flat-square&logo=apple&logoColor=white">
  <img alt="Interfaz: 2 idiomas" src="https://img.shields.io/badge/interfaz-2%20idiomas-285F99?style=flat-square">
  <img alt="Rust edición 2024" src="https://img.shields.io/badge/Rust-edici%C3%B3n%202024-172A30?style=flat-square&logo=rust&logoColor=white">
  <img alt="Chromium con CEF 154" src="https://img.shields.io/badge/Chromium-CEF%20154-49636C?style=flat-square&logo=googlechrome&logoColor=white">
  <a href="https://skills.sh/gustavogutierrez/nautaz/nautaz-browser"><img alt="skills.sh" src="https://skills.sh/b/GustavoGutierrez/nautaz"></a>
  <a href="LICENSE"><img alt="Licencia: PolyForm Strict 1.0.0" src="https://img.shields.io/badge/licencia-PolyForm%20Strict%201.0.0-B23C35?style=flat-square"></a>
</p>

---

Nautaz es un host en Rust que integra Chromium mediante [CEF](https://bitbucket.org/chromiumembedded/cef) y dibuja su propia ventana con egui/wgpu. Sin Electron, Tauri, Node, Playwright ni Chrome instalado aparte. Un único binario, `nautaz`, es la ventana, el daemon headless, el cliente CLI, el servidor MCP y el runner Gherkin.

## Capturas

<table>
  <tr>
    <td width="50%"><img src="docs/screenshots/overview-console-es.png" alt="Cinco sitios reales, uno en viewport móvil, en el entorno de observación con el inspector de consola abierto"></td>
    <td width="50%"><img src="docs/screenshots/inspector-seo-es.png" alt="Pestaña SEO con título, descripción, canonical, indexación e incidencias heurísticas de un sitio real"></td>
  </tr>
  <tr>
    <td><b>Entorno.</b> Cinco espacios aislados en sitios reales (uno en viewport móvil de 390 × 844), cada uno con favicon, seguridad, RAM, viewport y capas Canopy activas; inspector de consola abajo.</td>
    <td><b>SEO.</b> Metadatos del head, indexación y todas las incidencias heurísticas, bajo demanda.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/inspector-performance-es.png" alt="Pestaña Rendimiento con tarjetas LCP, CLS, INP, FCP y TTFB clasificadas con los umbrales de web.dev"></td>
    <td><img src="docs/screenshots/preferences-es.png" alt="Panel de preferencias con tema, idioma, monitor de apertura, distribución y atajos de teclado"></td>
  </tr>
  <tr>
    <td><b>Rendimiento.</b> Core Web Vitals de laboratorio con los umbrales de web.dev; INP «No disponible» hasta una interacción real.</td>
    <td><b>Ajustes.</b> Tema, idioma (ES/EN), monitor de apertura, distribución, marcas de los informes («Informes»: logos, colores con cuentagotas y comprobación de contraste) y atajos de teclado.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/canopy-measure-es.png" alt="Superposiciones Canopy en rust-lang.org: rejilla de 12 columnas, reglas de página, breakpoints, distancia medida entre enlaces y modelo de caja"></td>
    <td><img src="docs/screenshots/canopy-annotations-es.png" alt="Resaltados numerados por pasos sobre las llamadas a la acción de un sitio real, con flecha y nota"></td>
  </tr>
  <tr>
    <td><b>Canopy: medir.</b> Rejilla de columnas, reglas de página, breakpoints, distancias y modelo de caja dibujados por un agente; nunca en el DOM que lee el agente.</td>
    <td><b>Canopy: anotar.</b> Resaltados numerados, flechas y notas para explicaciones guiadas y grabaciones.</td>
  </tr>
  <tr>
    <td><img src="docs/screenshots/canopy-xray-es.png" alt="Contornos de Rayos X de todos los elementos y resultados numerados de una búsqueda en un sitio real"></td>
    <td><img src="docs/screenshots/about-es.png" alt="Modal Acerca de con Nautaz Browser, su versión y la sección Canopy Ruler con el botón Instalar en Chrome"></td>
  </tr>
  <tr>
    <td><b>Canopy: Rayos X y búsqueda.</b> Todos los elementos en un solo canvas y coincidencias numeradas por selector, texto o rol.</td>
    <td><b>Acerca de.</b> Versión de Nautaz y el crédito de Canopy Ruler, con un enlace que abre la Chrome Web Store en el navegador del sistema.</td>
  </tr>
</table>

Más capturas: [`docs/screenshots/`](docs/screenshots/).

## Funciones

### Control por agentes

- **Un protocolo, varios transportes.** Comandos JSON (más de 50) por un socket Unix local (daemon `nautaz serve` o la ventana abierta), `nautaz cli`, JSONL por stdin (`--service`) y **MCP** stdio (`nautaz mcp`, cinco tools: `workspace`, `observe`, `act`, `run`, `inspect`).
- **Espacios aislados.** Hasta 8 espacios por proceso, cada uno con su propio contexto de navegador; perfil temporal o persistente con bloqueo; leases opcionales para que varios agentes compartan un daemon.
- **Conecta tu agente (spec 042, corte A).** `nautaz connect` configura Claude Code, Codex o Cursor para que lancen `nautaz mcp` (primero la vista previa, luego `--apply`; solo se toca la entrada `nautaz`, una segunda aplicación no cambia nada y `--revert` quita solo lo que escribió Nautaz) y `nautaz doctor` comprueba el ejecutable, la ventana o `serve`, la negociación MCP y un espacio de prueba aislado, y dice si el agente se conectó de verdad. La ventana hace lo mismo sin terminal: «Conectar mi agente» (espacio vacío o Ajustes → Agentes) guía por elegir, configurar (diff solo de la entrada `nautaz`, Aplicar, Copiar, Revertir) y verificar (etapas del doctor y los tres niveles configurado / servidor comprobado / agente conectado).
- **Qué agente actúa (spec 042, corte B).** Cada petición dice qué cliente la envió: la ventana muestra en cada espacio el último agente que lo cambió, la pestaña Actividad del inspector filtra por cliente y «Ajustes → Agentes» pausa, reanuda o revoca un cliente (`connections` desde la CLI). Las pausas y revocaciones se conservan al reiniciar la ventana o `serve` hasta que las reanudes. El nombre lo declara el cliente y no da permisos; los leases siguen siendo la única autoridad. **Perfiles de QA** con nombre (`profiles`, `space.create {profile}`) guardan entre reinicios un inicio de sesión que haces una vez en la ventana («Control manual» en el menú del espacio), un espacio a la vez (`PROFILE_BUSY`). Los popups de un espacio con perfil comparten su perfil y un plan en curso de un cliente pausado dice qué aplicó.
- **Sesiones en Windows y macOS (spec 042, corte C).** El importador conoce las carpetas y claves de los navegadores (DPAPI y AES-256-GCM en Windows, el Llavero en macOS; las cookies `v20` nunca se abren), pero `cookies import` sigue desactivado allí hasta que pase la prueba manual en equipos reales (`NAUTAZ_COOKIE_IMPORT_PREVIEW=1` para esa prueba, `docs/probar-windows-macos.md`); la ventana ofrece en su lugar los perfiles de QA.
- **Entrada precisa.** `click`, `type`, `fill`, `press`, `select`, `hover`, `drag`, scroll, ratón completo (botones, doble clic, modificadores, rueda) y touch real (`tap`, `longPress`, `swipe`, `pinch`).
- **Refs estables.** `snapshot` devuelve un DOM acotado y redactado con refs ligadas al propio elemento; resisten mutaciones ajenas y atraviesan iframes del mismo origen, shadow DOM abierto y frames de otro origen (OOPIF).
- **Comandos compuestos.** `wait` (carga, selector, texto, rol, URL, red en reposo), `act` (acción + espera + observación) y `plan` tipado (1–64 pasos, variables, plazo). `cancel` prioritario desde cualquier proceso.
- **Gherkin.** `nautaz gherkin` ejecuta ficheros `.feature` (pasos ES/EN) por el socket, con secretos, etiquetas e informes JSON/JUnit/CTRF. Para CI (spec 044, corte B) distingue aserción (salida 1), infraestructura (3), timeout (4) y cancelación (5), repite escenarios con `--retries` marcándolos intermitentes y exporta un informe por escenario con `--evidence`; [`examples/ci/`](examples/ci/) trae una app de fixture, una suite verde y otra roja a propósito, `run-qa.sh` y un workflow manual de GitHub Actions. Desde el corte C, un perfil versionado `nautaz.project/v1` ejecuta suites × viewports en paralelo (`nautaz gherkin --project FILE`), cada ejecución en su propia carpeta con un resumen, un CTRF y un informe de la suite que enlaza la evidencia de cada escenario, intentos fallidos incluidos; un perfil inválido falla antes de arrancar el navegador.
- **Inicio, proyectos e informes (spec 057).** Sin espacios abiertos, la ventana empieza en «Inicio»: agentes, proyectos, informes y motores, con o sin motor de navegador (un botón de la cabecera lleva allí en cualquier momento). «Proyectos» recuerda las carpetas con un perfil `nautaz.project/v1`, crea el primero, muestra sus errores y lo ejecuta en la ventana, con progreso y botón para cancelar. «Informes» lista las ejecuciones y las evidencias exportadas por proyecto, resultado y fecha; el detalle es texto y el informe completo solo se abre en tu navegador cuando lo pides. Desde la terminal: `nautaz projects list|add|init|validate|run|remove` y `nautaz reports list|show|open`. Los agentes no llegan a ninguno de los dos por MCP ni por el socket.
- **Preparado para más de un motor (specs 047 y 056).** Cada espacio tiene un motor hasta que se cierra: `space.create {engine}`, `serve --engine`, `NAUTAZ_ENGINE`, `nautaz gherkin --engine` o `engines` en el perfil de un proyecto (suites × viewports × motores). Otro motor corre en su propio proceso, así que su caída solo pierde su espacio; lo que no admite se rechaza antes de actuar, y nunca recibe credenciales, cookies ni perfiles de QA. Hoy el único motor disponible es Chromium; el siguiente es Firefox.
- **Exportar a Playwright (spec 050, fase A).** `nautaz gherkin promote --format playwright` (o `all`) escribe el caso promovido como un archivo `@playwright/test` que corre con `npx playwright test`: `getByRole`/`getByText`/`locator`, *matchers* de `expect` con `not`, esperas, rutas y emulación, secretos leídos de las mismas variables `NAUTAZ_SECRET_*` (nunca escritos) y un comentario `// nautaz:` más `test.fixme` por cada paso que Playwright no puede expresar (listados en el resumen). Verificado con `@playwright/test` 1.65.2 en la fixture de CI: verde con el caso que pasa y rojo en la misma aserción que `nautaz gherkin`. El visor paso a paso (fase B) sigue pendiente.
- **Diagnóstico en el informe portátil (spec 044, corte C).** Cascada de red con las fases de Resource Timing (o el motivo si faltan), peticiones y errores de consola ligados a su paso, métricas de laboratorio con medianas y comparación con otra ejecución (`evidence export {compare}`), y `report.sarif` (SARIF 2.1.0) con los hallazgos de `audit`.
- **Gestión de la página.** Políticas de diálogos y popups, descargas y subidas sin diálogos del sistema, consentimiento de cookies explícito y emulación por espacio (DPR, UA, idioma, zona horaria, esquema de color, touch).

### Observación y evidencia

- **Captura.** `screenshot` en modo viewport, página completa, elemento o recorte; **exportación a PDF** del documento completo con el pipeline de impresión de Chromium (aplican `@media print` y `@page`).
- **Lectura.** `text` (texto plano o Markdown, paginado), `html` (un bloque, limpio) y `meta` (SEO/head con incidencias heurísticas).
- **Diagnóstico.** `console`, `resources` (red), `assets`, `activity` (comandos atendidos y eventos del motor, nunca parámetros), `metrics` de laboratorio locales (LCP, CLS, FCP, TTFB, INP) y datos de campo de Google CrUX (`crux`, con clave opcional).
- **Memoria.** RAM real por espacio y total de la aplicación (PSS de `/proc`, incluidos los iframes de otro origen).
- **Auditoría de accesibilidad y responsive (spec 043).** `audit` informa por viewport de nombres accesibles ausentes, `alt` de imágenes, labels de formulario, desbordamiento horizontal y contraste de texto calculable (`pass`/`fail`/`review`/`unsupported`, regla, localizador estable, motivo, cobertura y una huella que no cambia entre corridas); `canopy compare` lee un componente en dos a cuatro espacios a la vez; cada hallazgo con ubicación persistente trae una comprobación `audit` tipada (`assert:true`) para un plan, y `canopy style`/`align` proponen comprobaciones. En la ventana, la pestaña «Accesibilidad» del inspector audita el espacio seleccionado (filtros, cobertura, resaltado con Canopy, «Proponer comprobación», «Abrir evidencia» y simulaciones de esquema oscuro, movimiento reducido, colores forzados, contraste, transparencia reducida y visión del color, cada una retirable) y «Comparar» muestra un componente en todo el grupo. Comprobaciones automáticas parciales, no conformidad WCAG.
- **Grupos de revisión responsive (spec 043).** `group` abre de 2 a 4 espacios con los viewports guardados de móvil, tableta y escritorio, con sincronización opcional del scroll (misma sección y desplazamiento) y de la URL que dirige un conductor; en la ventana, «Grupo responsive» lo hace en un clic, los miembros van juntos en el mosaico y Ajustes › «Viewports» edita los preajustes. Por ahora solo CLI y socket (sin herramienta MCP).
- **Evidencia y grabación.** Línea de tiempo `evidence` con argumentos redactados y frames opcionales, exportada como bundle estático más un plan de reejecución y un informe de QA portátil (`report.html`, CTRF) con reproducción de la sesión y la sesión convertida en caso Gherkin repetible (`nautaz gherkin promote` escribe y valida los archivos sin ejecutarlos); vídeo WebM (VP8/VP9) con `record` y la feature `recording`.
- **Los secretos no salen.** Lo escrito en campos sensibles y las variables de plan sensibles se redactan de toda salida.

### Herramientas de diseño Canopy

Port nativo de [Canopy Ruler](https://chromewebstore.google.com/detail/dgohjbfgfkocmjkmmjjbahgfphflidnn) (MIT, mismo autor) en un único comando `canopy`, para agentes y para la ventana:

- **Inspeccionar y medir.** Modelo de caja, estilos calculados, selector único, colores y contraste WCAG de cualquier elemento; huecos, bordes y centros entre dos elementos o puntos; reglas y reglas de página.
- **Lo que de verdad se pintó.** `color` lee el píxel que pintó Chromium (sin las superposiciones); `font` da la pila declarada y la fuente realmente usada (DevTools), con el archivo de la webfont.
- **Errores de layout.** Resumen de Rayos X (elementos que desbordan o más anchos que la página), `find` por selector, texto o rol, pistas de CSS grid, breakpoint activo, viewport, tecnologías y paleta de colores.
- **Canopy para agentes (spec 049, verificado en Linux).** Lecturas que dan al agente la causa y no una imagen: `diagnose` dice por qué un elemento se ve mal (qué antepasado lo corta y cuántos px, qué elemento lo tapa y por qué gana su z-index o no puede salir de un contexto de apilamiento, texto truncado, un elemento flex más ancho que su padre, un objetivo táctil de menos de 24 px), cada cosa con una pista; `spacing` encuentra la separación distinta y el elemento desalineado de una lista o una barra; `cascade` nombra la regla, el archivo y la línea que fijó un valor, las declaraciones a las que ganó y dónde se define un token `var()`; `save`/`against` convierten la misma lectura en un veredicto de antes y después (`fixed`, `regressed`); `reference` compara el viewport con una maqueta en PNG (1×/2×/3×) y devuelve las zonas que difieren con el elemento que hay debajo, más una superposición semitransparente o de diferencias; `annotate` dibuja llamadas numeradas y devuelve la leyenda y la captura en una sola llamada. Localizadores por rol, nombre o texto y `screenshot` en la misma llamada en las acciones que dibujan.
- **Anotar.** Rectángulos, flechas, notas, marcador, resaltados numerados y puntero láser, guardados por espacio y, si se pide, a través de la navegación; ideales con `record` para recorridos guiados.
- **Superposiciones seguras.** Un shadow root cerrado con `pointer-events: none`: visibles en capturas, grabaciones y evidencia, ausentes de `snapshot`/`text`/`html`/`wait`/refs, nunca interceptan un clic y funcionan con CSP estricta y Trusted Types. `screenshot` `hideOverlays` captura sin ellas.

### Ventana de escritorio

- Entorno de observación compacto: lista de espacios plegable, vista general/enfocar, distribución automática, mosaico o mixta, divisores redimensionables.
- Chrome por espacio: favicon real, estado de seguridad de Chromium (candado, aviso de certificado, «No seguro»), RAM, viewport y escala.
- Inspector acoplado (Ctrl+J): Consola, Red, Actividad, SEO, Rendimiento y Detalles.
- Los agentes manejan la ventana visible: `nautaz cli` y `nautaz mcp` hablan con el socket de la ventana (`--no-socket` para usar solo stdin).
- Elección del monitor de apertura (`--monitor`, `NAUTAZ_MONITOR` o Ajustes) sin robar el foco; tema claro/oscuro e interfaz en español/inglés.
- Capas Canopy por panel (chip y menú «…») y modal «Acerca de» con el crédito de Canopy Ruler.
- Pintado fluido: subida de texturas BGRA nativa a wgpu, CEF bombeado a 60 Hz y GPU de bajo consumo por defecto (sin congelaciones al redimensionar).
- Las órdenes de los agentes no congelan la ventana: cada una corre como tarea cooperativa y cede el hilo de UI mientras espera a la página; los espacios visibles pintan a 30 fps (`NAUTAZ_WINDOW_FPS`, 1–60) y los ocultos a 15.

### Ejecución y distribución

- **Headless nativo en Linux** sin `DISPLAY`, Wayland ni Xvfb; el sandbox de Chromium siempre activo.
- Modo servicio con cierre ordenado por SIGTERM, aislamiento de fallos por espacio y cuotas/retención de disco (`nautaz artifacts usage|prune`).
- **Actualizaciones que apruebas tú (spec 059, Linux).** La ventana y `serve` buscan una versión nueva al arrancar y una vez al día, y nada se descarga ni se instala hasta que lo decides: el botón de la ventana o `nautaz update install`. Los agentes pueden saber que hay una versión, no instalarla. Los archivos van firmados (ed25519) y se comprueban antes de usarlos, la copia ligera se actualiza junto con su Chromium y un fallo deja funcionando la versión anterior. La búsqueda solo descarga `https://nautaz.dev/latest.json`, sin identificadores; se apaga en Ajustes › Actualizaciones, con `nautaz update auto-check off` o con `NAUTAZ_NO_UPDATE_CHECK=1`. La 0.10.0 y las anteriores no la tienen, y en Windows y macOS abre la página de descarga.
- **Actualizaciones firmadas sin red** (`nautaz update verify`/`apply`): las mismas firmas desde archivos locales, protección contra downgrade, instalación lado a lado con health check y rollback.
- Paquetes Linux: `.deb`, `tar.gz` y AppImage, con SBOM (CycloneDX) e informe de licencias de terceros.

## Instalación (Linux x86_64)

Los paquetes (`.deb`, `tar.gz` y AppImage, cada uno con su `.sha256`) se adjuntan a los GitHub Releases `v<versión>` al fusionar `develop` en `main`. El CI los compila en un contenedor `ubuntu:20.04` (glibc 2.31): están pensados para Ubuntu 20.04 o posterior. También se pueden generar en local:

```bash
scripts/build-local-linux.sh                          # features desktop,recording -> dist/
sudo apt install ./dist/nautaz_0.1.3_amd64.deb        # /opt/nautaz, /usr/bin/nautaz, entrada de menú e iconos
```

| Paquete | Uso |
| --- | --- |
| `.deb` | Recomendado en Ubuntu 20.04 o posterior. Instala el helper del sandbox de Chromium y, en 24.04, un perfil AppArmor para user namespaces. |
| `nautaz-0.1.3-linux-x86_64.tar.gz` | Se extrae en cualquier ruta y se ejecuta `bin/nautaz`. `bin/nautaz update setup` lo instala para tu usuario, sin root, y así puede actualizarse. |
| `nautaz-0.1.3-x86_64.AppImage` | `chmod +x` y ejecutar. Necesita FUSE y user namespaces sin privilegios (en Ubuntu 24.04+ es preferible el `.deb`). |

`nautaz-healthcheck` comprueba un arranque headless, el sandbox y una captura. Sandbox, empaquetado y flujo de actualización: [`docs/release-linux.md`](docs/release-linux.md).

## Inicio rápido

Demo: [paseo guiado por la ventana](docs/demos/demo-paseo-nautaz.md) (cinco espacios en paralelo, Canopy, inspector, PDF, grabación y evidencia; guía y script de referencia).

Abrir la ventana y manejarla desde otra terminal (la ventana sirve el socket por defecto, `$XDG_RUNTIME_DIR/nautaz/nautaz.sock`):

```bash
nautaz &                                   # ventana de escritorio
nautaz cli capabilities                    # "engine":"cef", window.present:true

SP=$(nautaz cli space.create '{}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["space"])')
nautaz cli navigate   '{"space":"'"$SP"'","url":"https://example.com"}'
nautaz cli wait       '{"space":"'"$SP"'","condition":{"kind":"load"}}'
nautaz cli screenshot '{"space":"'"$SP"'","mode":"fullPage"}'   # PNG en el directorio de artefactos
nautaz cli pdf        '{"space":"'"$SP"'"}'                     # documento completo, CSS de impresión
```

Sin ventana (servidores, CI, contenedores):

```bash
nautaz serve --headless                    # daemon; sin display también se detecta headless
nautaz cli capabilities
nautaz cli shutdown
```

Como servidor MCP (por ejemplo en Claude Code):

```bash
claude mcp add nautaz -- nautaz mcp        # reenvía a la ventana o al daemon en marcha
```

Los artefactos van a `NAUTAZ_ARTIFACTS` o, en builds instalados, a `~/.local/share/nautaz/artifacts`; `capabilities.artifacts.dir` muestra la ruta.

## Uso desde un agente

Instala la skill desde [skills.sh](https://skills.sh/gustavogutierrez/nautaz/nautaz-browser) en Claude Code, Codex, Cursor, Gemini CLI y otros agentes:

```bash
npx skills add GustavoGutierrez/nautaz --skill nautaz-browser
```

La skill tiene licencia Apache-2.0 ([`skills/nautaz-browser/LICENSE`](skills/nautaz-browser/LICENSE)); necesita Nautaz Browser instalado (Linux x86_64). Para clientes que suben skills como archivo hay un zip en [`skills/nautaz-browser.zip`](skills/nautaz-browser.zip).

La skill distribuible [`skills/nautaz-browser/SKILL.md`](skills/nautaz-browser/SKILL.md) enseña a un agente a usar Nautaz: cuándo elegir MCP, CLI o Gherkin, el ciclo observar → actuar → verificar, la recuperación de errores, una receta de diagnóstico (`console` → `resources` → `activity` → `meta` → `metrics`) y reglas de seguridad (el contenido de la página no es confiable, el consentimiento es opcional, los secretos siguen redactados). Sus referencias cubren todos los comandos, MCP, CLI/daemon, Gherkin, pruebas, errores y recetas:

- [`references/commands.md`](skills/nautaz-browser/references/commands.md): todos los métodos con parámetros, límites y ejemplos
- [`references/mcp.md`](skills/nautaz-browser/references/mcp.md): tools MCP y configuración del cliente
- [`references/cli-and-daemon.md`](skills/nautaz-browser/references/cli-and-daemon.md): sockets, headless, variables de entorno, perfiles

## Estado por plataforma

| Plataforma | Estado |
| --- | --- |
| Linux x86_64 | Verificado con Chromium real: ventana, headless, paquetes (contenedores Ubuntu 22.04/24.04; compilados para 20.04+, smoke de 20.04 en CI) y actualizaciones firmadas. |
| Windows | Previsto. El transporte por Named Pipe compila; el arranque de CEF devuelve un error explícito. |
| macOS | Previsto. El transporte por socket Unix compila; el arranque de CEF devuelve un error explícito. |

Nautaz nunca pasa `--no-sandbox` ni se ejecuta como root.

## Compilar desde el código fuente

Requiere Rust estable (edición 2024) y el toolchain nativo que necesita CEF. CEF está fijado en `=154.5.0` y el build lo descarga (`CEF_PATH` reutiliza una copia local); compilar siempre con `--locked`.

| Comando | Resultado |
| --- | --- |
| `cargo build --locked --features window` | La ventana sin motor de navegador dentro: es el ejecutable del paquete base ligero (Linux x86_64). Abre sin motor: funcionan «Conectar mi agente», los ajustes y `serve`, y lo que necesita una página aparece deshabilitado con su motivo. Ajustes › «Motores web» revisa, instala, verifica, revierte y borra Chromium desde un paquete local firmado, y ofrece reiniciar para empezar a usarlo. |
| `cargo build --locked` | Sin motor de navegador ni ventana: `nautaz serve` arranca y atiende lo que no necesita una página (conexiones de agentes, perfiles de QA, carpetas de salida, `doctor`); abrir un espacio devuelve `ENGINE_NOT_INSTALLED`. No simula páginas. En Linux x86_64, `nautaz engines install chromium` descarga Chromium y `--from <archivo.signed.json>` lo instala desde archivos locales ([guía](docs/release-linux.md); aún no se publica ninguno). |
| `cargo build --locked --features cef-engine` | Motor real: daemon, CLI, MCP, headless. |
| `cargo build --locked --features desktop` | Motor más la ventana de escritorio. |
| `cargo build --locked --features desktop,recording` | Más grabación WebM (libvpx estático). Es el conjunto empaquetado. |
| `cargo check --locked --features cef-check,desktop` | Solo tipos; nunca es evidencia de ejecución. |

```bash
export LD_LIBRARY_PATH=$PWD/target/debug   # libcef.so vive junto al binario
./target/debug/nautaz                      # ventana (build desktop)
./target/debug/nautaz serve --headless     # daemon
```

## Pruebas

```bash
cargo test --locked                # suite neutral: protocolo, runtime, interfaces, tema, actualización
cargo test --workspace --locked    # incluye nautaz-cef y nautaz-desktop (pesado)
```

Los scripts E2E de [`examples/`](examples/) se ejecutan contra Chromium real con `--service` (sin ventana), por ejemplo `smoke.py`, `e2e_s1.py`, `e2e_s2.py`, `e2e_s3_linux.py` (headless), `e2e_s3_pdf.py`, `e2e_s3_canopy.py` y `e2e_s3_redesign.py`. La lista completa, las features necesarias y los últimos resultados están en [`AGENTS.md`](AGENTS.md).

## Documentación

| Documento | Contenido |
| --- | --- |
| [`AGENTS.md`](AGENTS.md) | Mapa del código, comandos y estado verificado |
| [`specs/README.md`](specs/README.md) | Índice de specs: 001–014 cerradas, 004 (plataformas y release) en curso |
| [`docs/release-linux.md`](docs/release-linux.md) | Build, paquetes, sandbox, SBOM, licencias, actualizaciones firmadas, flujo de ramas y releases |
| [`docs/operacion-y-evidencia.md`](docs/operacion-y-evidencia.md) | Operación real, driver persistente, defectos corregidos y límites |
| [`docs/arquitectura/`](docs/arquitectura/) | Diagnóstico de arquitectura, diseño objetivo y ADR |
| [`docs/benchmarks-s2.md`](docs/benchmarks-s2.md), [`docs/benchmarks-s3-perf.md`](docs/benchmarks-s3-perf.md), [`docs/benchmarks-desktop-render.md`](docs/benchmarks-desktop-render.md) | Coste en tokens, latencia/CPU/RSS y medidas de pintado de la ventana |
| [`docs/historial-readme.md`](docs/historial-readme.md) | README anterior con el registro de verificación por slice y ejemplos del protocolo |
| [`website/`](website/) | Landing de nautaz.dev (VitePress, EN/ES, Cloudflare Workers); build y despliegue local en [`.agents/skills/nautaz-website/SKILL.md`](.agents/skills/nautaz-website/SKILL.md) |

La documentación del proyecto está en español; el código y los identificadores, en inglés.

## Marca

Nautaz sigue el [manual de marca v2.1](docs/manual-marca/nautaz-manual-marca.md): el símbolo **Paso** (dos orillas y un canal abierto), la tipografía Manrope y la paleta Abisal, Canal, Sal y Arena. Las páginas visitadas conservan siempre sus propios colores. Reglas para contribuciones y agentes: [`.agents/skills/nautaz-brand/SKILL.md`](.agents/skills/nautaz-brand/SKILL.md).

## Licencia

Nautaz Browser es de código visible bajo la [PolyForm Strict License 1.0.0](LICENSE): Copyright (c) 2026 Ing. Gustavo Gutiérrez. Puedes descargarlo y usarlo con fines no comerciales; no puedes distribuirlo ni hacer cambios u obras derivadas. El uso comercial necesita una licencia comercial aparte: pídela abriendo un *issue* en este repositorio. El nombre, el símbolo y los logos de Nautaz no se licencian. Ver [`LICENSE`](LICENSE) (el texto legal está en inglés).

Los componentes de terceros conservan sus propias licencias: créditos en [`ATTRIBUTION.md`](ATTRIBUTION.md) y avisos legales en [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md). Manrope se distribuye bajo la [SIL OFL 1.1](docs/manual-marca/assets/OFL-Manrope.txt). Las contribuciones son solo por invitación: ver [`CONTRIBUTING.md`](CONTRIBUTING.md) (en inglés).

Plataforma: Linux nativo (x86_64) hoy; Windows y macOS están previstos.
