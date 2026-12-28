# 047 — Firefox, WebKit y Servo para pruebas entre motores

> **Estado:** in-progress — 2026-12-27 — hecha la base común en Linux: enrutador, contrato del ejecutor, ejecutor de prueba, `--engine` y matriz de motores en los proyectos (detalle y evidencia en la [056](056-gestor-de-motores.md)). Medida la viabilidad de Firefox. Todavía no hay ningún motor real aparte de Chromium.

## Objetivo y alcance

Ejecutar un subconjunto de los mismos escenarios de QA en Chromium, Firefox y WebKit, y evaluar Servo como motor experimental. La primera evidencia buscada es una incompatibilidad funcional o visual que Chromium por sí solo no muestra. Comenzar en modo headless. Evaluar coste de descarga, empaquetado, soporte y diferencias de fidelidad antes de integrar motores a la ventana.

## Opciones y decisión propuesta

| Ruta | Valor | Coste y límites |
|---|---|---|
| **A. Runner externo opcional, primero como spike** | Permite medir valor con Firefox y WebKit en CI usando distribuciones versionadas. El núcleo Rust mantiene su contrato y solo usa un límite de proceso. | Puede utilizar compilaciones específicas del ejecutor. El informe identifica el binario y el origen de cada build. La compatibilidad con ediciones comerciales se verifica por separado. Requiere dependencias externas opt-in y revisión de licencias. |
| **B. Adaptador Rust y WebDriver/BiDi según motor** | Mayor control de la integración desde Rust. Firefox ofrece un camino razonable para investigar con geckodriver/WebDriver BiDi. | La cobertura BiDi, capturas, layout, AX, red y perfiles difiere entre implementaciones. Safari se evalúa por separado con las interfaces de Apple sobre macOS real. El contrato disponible se determina por prueba, no por nombre del estándar. |
| **C. Motores embebidos** | Integración más estrecha con el mosaico si cada motor ofrece un camino sostenible de renderizado e interacción. | Mayor esfuerzo de ciclo de vida, seguridad, actualizaciones y distribución. Evaluar después de demostrar que el runner headless tiene valor y que una ventana para otros motores es necesaria. |

**Decisión propuesta para el spike:** A es la referencia de alcance y tiempo. Hacer en paralelo una prueba técnica pequeña de B para Firefox si reduce dependencias. Conservar Chromium/CEF en el flujo principal. Descargar motores auxiliares solo bajo una acción explícita del usuario o una configuración CI versionada. Los reportes dirán «WebKit» o «Safari» según el binario real medido.

### Servo: alcance experimental

Servo está escrito en Rust y se desarrolla como motor embebible, por lo que su ruta natural es la C (un adaptador propio en Rust), sin pasar por un navegador externo. Publica versiones frecuentes ([0.9 en diciembre de 2026](https://phoronix.com/news/Servo-0.9-Released)) y su compatibilidad web sigue incompleta.

- **Para qué sirve:** medir un motor pequeño e independiente y comprobar que el contrato de motores no depende de Chromium.
- **Para qué no:** certificar que una web funciona para usuarios reales. Un fallo en Servo se informa como diferencia del motor experimental y no hace fallar una suite salvo que se pida.
- **Por comprobar en el spike:** API de embebido y su estabilidad, render sin pantalla en Linux de servidor, Windows y macOS, cobertura WebDriver/BiDi, árbol de accesibilidad, aislamiento y sandbox del contenido, tamaño, licencias y compatibilidad de su árbol de dependencias con `cargo deny`.
- **Seguridad:** hasta verificar su aislamiento, solo se usa con fixtures locales y nunca con credenciales, cookies importadas ni perfiles de QA.

## Requisitos y aceptación

| ID | Requisito | Criterio verificable |
|---|---|---|
| M01 | Ejecutar la misma fixture con Chromium, Firefox y WebKit, con registro exacto de motor, build, sistema, viewport, DPR y backend. | Una corrida CI produce tres resultados trazables y deja ver cuál no pudo ejecutarse y por qué. |
| M02 | Negociar capacidades de cada backend. Empezar por navegación, localización, clic/relleno, espera, texto y captura cuando se demuestren. | La UI/CLI marca `unsupported` para operaciones fuera del contrato y mantiene un código de error inequívoco. Ningún motor es sustituido en silencio. |
| M03 | Reutilizar contratos de Gherkin, `expect` y evidencia, así como IDs de ejecución. | Un escenario funcional pasa en motores aplicables. Uno diseñado para una diferencia de motor produce un hallazgo reproducible con el motor y las condiciones. |
| M04 | Aislar refs, perfiles, navegación, caché y artefactos por motor/worker y versión de referencia. | Una ref de otro motor, worker o documento no se puede usar. Cancelar un worker no interrumpe otro. El cierre limpia hijos y temporales según la política. |
| M05 | Crear referencias visuales por motor, sistema y viewport/DPR con tolerancias y máscaras explícitas. | La comparación de regresión de cada motor usa su propia referencia. El informe ofrece una vista lado a lado entre motores como diagnóstico etiquetado. La actualización de referencias se solicita por separado. |
| M06 | Establecer un gate de soporte y distribución antes de ofrecer integración estable. | Medir tamaños, tiempo de arranque, CPU/RAM, estabilidad, frecuencia de actualización, seguridad de paquetes y licencias. Decidir qué motor y plataforma se mantienen según evidencia y demanda. |
| M07 | Evaluar Servo por separado, con versión fijada. | Ejecuta la fixture de navegación, texto y captura sin pantalla en Linux, o queda documentado por qué no puede. El informe lo etiqueta «experimental» y sus fallos no cambian el resultado de la suite por defecto. |

## Diseño técnico y fases

1. **Matriz de contrato.** Fijar fixtures en localhost: navegación, formulario, CSS responsive, foco, iframe y diferencia visual controlada. Describir expectativas comunes y excepciones por backend en un manifiesto. Definir un resultado explícito por capacidad y motivo. Publicar tabla «verificado / parcial / no disponible» para DOM/AX, refs, interacción, red, vídeo y overlay.
2. **Adaptador de proceso.** Reutilizar el puerto `BrowserEngine` donde sea compatible con su propiedad de hilo. Hacer el laboratorio con un runner externo si el bucle del backend difiere de CEF. El proceso auxiliar tiene un saludo versionado y mensajes tipados locales; evitar exponerlo por red como dependencia de la prueba. La siguiente integración adapta comandos del subconjunto común en un crate separado, sin meter tipos del backend externo a Gherkin ni a la UI. El supervisor gestiona deadline, grupos de procesos, errores estructurados y limpieza ordenada. CEF mantiene su event loop actual.
3. **Identidad y artefactos.** Requerir un descriptor de motor en cada corrida externa y conservar su trazabilidad hasta el HTML/JUnit de la 044. Los localizadores portables pueden repetirse; las refs de una inspección se resuelven solo en el backend que las emitió. No compartir perfiles Chromium con trabajadores Firefox/WebKit. Mantener capturas y vídeos detrás de capacidades verificadas.
4. **Distribución y fidelidad.** Fijar versión, plataforma, fuente y checksum de las dependencias que administre Nautaz. Verificar licencias y avisos antes de un bundle. Mantener caché explícita por motor y versión y documentar GitHub Actions para instalación opcional. Comparar Safari real en macOS mediante un fixture propio antes de hacer afirmaciones sobre Safari. Evaluar oferta de escritorio solo cuando aparezcan casos que requieran inspección y no se resuelvan con la evidencia headless.
5. **Servo.** Después de Firefox y WebKit, con el contrato ya probado por dos motores. Prototipo aislado en un crate fuera de `default-members`, para no cargar la compilación normal.

La instalación, el descriptor `nautaz.engine/v1`, la selección y las capacidades por motor se definen en la [056](056-gestor-de-motores.md) y aquí se reutilizan. El spike headless puede empezar antes; una integración estable espera a esos contratos.

### Detalle por motor

Puntos de partida de la propuesta del usuario (2026-12-27), por comprobar en el spike.

**Firefox.** Ejecutor en Rust que gestiona una versión identificada de Firefox y, si hace falta, un geckodriver compatible: WebDriver para crear la sesión y BiDi para eventos, scripts y navegación. Perfil temporal propio, modo headless y puertos de control solo en loopback, cerrados al terminar. Se registran por separado las versiones de Firefox, controlador y ejecutor. Antes de alojar binarios se revisa la [política de distribución de Mozilla](https://www.mozilla.org/en-US/foundation/trademarks/distribution-policy/); si no procede, se descarga de Mozilla con hash fijado.

La prueba de viabilidad (más abajo) recomienda hablar BiDi directamente, sin geckodriver.

**WebKit.** Primera variante en Linux: WebKitGTK con WebKitWebDriver y un navegador anfitrión que admita automatización; el controlador solo no basta. Si necesita pantalla virtual, se declara `virtual-display`; `headless-native` se certifica solo si funciona sin X11, Wayland ni Xvfb. WPE se evalúa como variante para servidores. No se instalan paquetes del sistema con privilegios: se entrega un diagnóstico de lo que falta. El informe indica port, revisión y anfitrión, nunca «Safari».

**Servo.** Ejecutor en Rust con una revisión fijada y su [API WebView](https://doc.servo.org/src/servo/webview.rs.html). Bombeo de eventos sin pantalla, espera de carga y de fotograma, y cierre ordenado, sin `DISPLAY` ni `WAYLAND_DISPLAY` y sin GPU dedicada. Las funciones web experimentales quedan desactivadas salvo petición y se registran. Un árbol aproximado desde el DOM no se anuncia como AX nativo.

**Mínimo para publicar un motor:** navegar, encontrar, hacer clic, rellenar, esperar, leer texto, ejecutar un `expect` y capturar el viewport en una fixture local. PDF, grabación, Canopy, AX, red, trazas, iframes, shadow DOM y emulación se certifican aparte. Una compilación correcta no acredita compatibilidad.

### Matriz de motores en CI

- **Hecho (2026-12-27):** `engines` en `nautaz.project/v1` (suites × viewports × motores) y `nautaz gherkin --engine <motor>`. Con `--project`, `--engine` sustituye a la lista del perfil. Falta el motor obligatorio por escenario: una celda que lo contradiga se rechazará antes de ejecutar.
- `nautaz engines lock` genera `nautaz-engines.lock.json` con variante, build, versión y hash por plataforma. `install --locked` instala exactamente eso. El lock fija versiones y no sustituye la validación de firma.
- Las pruebas nunca descargan motores. Si falta uno obligatorio, la ejecución falla antes de actuar. Una celda experimental omitida se informa con su motivo y nunca cuenta como superada.
- Los informes separan motor no disponible, fallo de infraestructura y aserción fallida.

| ID | Escenario | Resultado exigido |
|---|---|---|
| QA02 | Instalar cada motor por separado en una imagen limpia | Solo se descargan sus componentes y funciona sin los otros |
| QA09 | Terminar un ejecutor durante una suite mixta | Solo se interrumpe su espacio; no se cruzan perfiles, refs ni evidencia |
| QA11 | Pedir AX nativo o traza donde no existe | Error de capacidad, ningún dato simulado y JUnit no lo da por bueno |
| QA12 | Repetir con lock y caché completa, sin catálogo | Mismos builds, sin descargas y verificados; si falta uno, se bloquea |
| QA14 | Fixture con formulario, navegación, iframe, CSS responsive y diferencia visual | El informe separa aserciones comunes, límites y evidencia por motor |

## Prueba de viabilidad de Firefox (2026-12-27, Linux x86_64)

Firefox 162.0 sin modificar (build 20261205010950, paquete snap), sin pantalla, perfil temporal, solo loopback y **sin geckodriver**: WebDriver BiDi directo con `--remote-debugging-port 0`, el puerto leído de la salida de error y `session.new`.

| Medida | Resultado |
|---|---|
| Diez arranques hasta tener sesión | 1,9 s el primero; los demás, 1,24–1,41 s |
| Memoria (PSS) | 449 MB sin páginas (7 procesos); 555 MB con una (11 procesos) |
| Contexto aislado (`browser.createUserContext`) · pestaña · viewport 800×600 | 135 ms · 54 ms · 26 ms |
| Navegar hasta la carga completa (fixture local) | 83 ms |
| Script en un mundo aislado (*sandbox*) | p50 1,1 ms en 50 llamadas |
| Clic · escritura con `ñ` y emoji | 5–26 ms · 15–26 ms, valor correcto y eventos `isTrusted` |
| Captura del viewport · del documento | p50 10,6 ms, 800×600 exactos · 29 ms (800×3230) |
| PDF | 2,6 s |

**Encaja con el contrato.** El registro de refs de Nautaz funciona dentro del *sandbox* y conserva la identidad de los elementos; las variables globales de la página no se ven desde él. Con navegar, evaluar, entrada y captura se cubren `find`, `wait`, `text`, `expect`, clic y relleno sin código propio de Firefox para cada uno.

**No admitido:** `browsingContext.locateNodes` por `innerText`. No hace falta: Nautaz busca con su propio probe.

**Aislamiento y cierre.** Todos los procesos de contenido tienen seccomp en modo 2 y `NoNewPrivs`. Al matar Firefox con SIGKILL, el cliente lo ve en unos 20 ms y no quedan procesos.

**Límites por resolver al integrarlo:**

- BiDi solo escucha en un puerto TCP de loopback; no hay *pipe*. Con la sesión abierta, un segundo cliente recibe «Maximum number of active sessions», pero otro proceso de la misma máquina puede adelantarse. El ejecutor abre la sesión en cuanto aparece el puerto y trata un rechazo como fallo del arranque.
- El snap no admite perfiles en carpetas ocultas ni en `/tmp`, y su versión cambia sola. La distribución candidata es el archivo oficial de Mozilla con hash fijado, instalado por `nautaz engines` (D4 de la 056).
- Un proceso de Firefox por espacio cuesta unos 450 MB. Conviene medir un solo Firefox con un contexto por espacio frente a perder el aislamiento ante un cierre inesperado.

El Firefox de Playwright (162.0, build 20261208141627, con parches) arranca en 1,0 s y ocupa 402 MB, pero crear una pestaña en un contexto aislado agotó el plazo. No se usa como base.

**Recomendación: integrar por la ruta B**, con un ejecutor propio en Rust que habla BiDi con Firefox sin modificar. No se ha probado en Windows ni macOS, ni la estabilidad en sesiones largas.

## TDD, evidencia y final del spike

TDD de validación por backend, rechazo de refs cruzadas, negociación de capacidades, matriz de referencias, deadlines, aislamiento de worker y faltantes de motor. E2E con al menos un flujo funcional y una comprobación visual en cada backend viable. Registrar binario, versión, instalación, diez arranques en frío, huella RAM y resultados de fixtures. El entregable del spike es una recomendación de **integrar, conservar como runner opcional o diferir** cada motor y plataforma, con las capacidades realmente comprobadas. Un backend headless puede ser útil aunque no alcance paridad de escritorio.

### Pruebas de benchmark de motores

Usar [las distribuciones de Playwright](https://playwright.dev/docs/browsers) como referencia del laboratorio para medir arranque, memoria, estabilidad y cobertura de fixtures. Su Firefox incorpora parches y su build de WebKit tiene su propia procedencia. Registrar versión exacta y procedencia en cada corrida. Mantener una fila separada para un ensayo en Safari real si llega a ejecutarse. Esta prueba ayuda a estimar el coste de un runner opcional.

Fuentes: [Servo](https://servo.org/) · [WebDriver BiDi](https://www.w3.org/TR/webdriver-bidi/) · [Geckodriver](https://github.com/mozilla/geckodriver) · [Puerto BrowserEngine de Nautaz](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/crates/nautaz-runtime/src/engine.rs).
