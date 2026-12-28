# 047 — Firefox, WebKit y Servo para pruebas entre motores

> **Estado:** in-progress — 2026-12-27 — hecha la base común en Linux: enrutador, contrato del ejecutor, ejecutor de prueba, `--engine` y matriz de motores en los proyectos (detalle y evidencia en la [056](056-gestor-de-motores.md)). 2026-12-28 — fase 1 de Firefox hecha en Linux: un ejecutor propio maneja Firefox 162.0.2 sin modificar por WebDriver BiDi ([evidencia](#fase-1-de-firefox-ejecutor-bidi-2026-12-28-linux-x86_64)). Fase 2 hecha en Linux: `nautaz engines install firefox` y «Motores web» lo instalan desde Mozilla, y el release lo publica ([evidencia](#fase-2-de-firefox-instalación-y-publicación-2026-12-28-linux-x86_64)). Sin commit ni release todavía. **Publicado en la 0.12.0 (2026-12-28):** Firefox se instala desde el release firmado; quedan WebKit y Servo.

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

## Fase 1 de Firefox: ejecutor BiDi (2026-12-28, Linux x86_64)

`crates/nautaz-firefox` (binario `nautaz-firefox-executor`) habla el contrato del ejecutor versión 1, sin cambios, y maneja un Firefox sin modificar por espacio. Verificado con el archivo oficial de Mozilla 162.0.2 (build 20261218144139, SHA-256 `3d49013a713e8b3d17782bfc691fc1990f8a29b95c6548b6916b9c7a15106a31`, comprobado con su `SHA256SUMS`).

**Dónde está Firefox.** El ejecutor lo toma de `LD_LIBRARY_PATH`, que Nautaz fija con la carpeta del runtime (`Launch::library_dir`), y ejecuta `<runtime>/firefox/firefox`. Esa carpeta solo contiene `firefox/`, así que el cargador no encuentra nada en ella, y la variable no se pasa a Firefox.

**Cómo se prueba sin paquete.** Solo en compilaciones de depuración: `NAUTAZ_FIREFOX_EXECUTOR` (el ejecutor) y `NAUTAZ_FIREFOX_RUNTIME` (la carpeta con `firefox/`). Versión y build salen de `application.ini` y tienen que coincidir con las que dice el navegador al abrir la sesión.

**Decisiones:**

- **Perfil y red.** Perfil temporal 0700 dentro de la carpeta de trabajo, con un `user.js` que apaga actualizaciones, telemetría, primera ejecución y red de fondo. Los archivos de Firefox no se tocan. La versión publicada solo respeta el servidor de ajustes vacío con `MOZ_REMOTE_SETTINGS_DEVTOOLS=1`; sin ella llama a tres servidores de Mozilla al arrancar. No hay ninguna variable ni preferencia que relaje el *sandbox*.
- **Orden de los eventos.** Cada respuesta de la página trae el *realm* que la evaluó. La de un documento que Nautaz aún no conoce espera a su `committed`; la de uno que ya no está se rechaza.
- **Página de error = carga fallida**, con el código de Firefox (`dnsNotFound`, `deniedPortAccess`…). También lo son un 204 y una descarga, que se deniega.
- **Diálogos** (`alert`, `confirm`, `prompt`): se descartan solos; `beforeunload` se acepta. Una petición de usuario y contraseña HTTP se declina y se ve la página 401.
- **Popups y pestañas nuevas**: se cierran. Solo existe la página del espacio.
- **Sin caché de páginas anteriores** (*bfcache*), para que una ref de un documento viejo no reviva.
- **Final.** Firefox muere con el ejecutor (`PR_SET_PDEATHSIG`) y todo comparte grupo de procesos con él. Un cierre normal pide `browser.close` y espera 1,2 s como máximo.

**Resultado.** `examples/e2e_s3_firefox047.py`: 99 PASS / 0 FAIL / 0 GAP sin pantalla, con Chromium a la vez. Ejecuta los 12 comandos que `capabilities.engines[]` da por `verified` en Firefox: `navigate`, `viewport`, `click`, `type`, `press`, `fill`, `clear`, `screenshot`, `find`, `text`, `expect` y `wait`. Con un servicio sin CEF, donde Firefox es el único motor, 97 / 0 / 1 (el GAP es Chromium). Ahí apareció un defecto ya corregido: `nautaz gherkin` y los proyectos decían `ENGINE_NOT_INSTALLED` si el único motor corría en proceso aparte. Regresión: `e2e_s3_engine_router047.py` 74/0/0. 34 pruebas puras en el crate (TDD).

| Medida (compilación de depuración) | Resultado |
|---|---|
| `space.create` hasta tener la página lista, 5 veces | mediana 1,2–1,7 s según la corrida; máximo 2,5 s |
| Primera página de la fixture | 0,19 s |
| Memoria (PSS) de un espacio, 3 s después de cargar · de dos | 439 MiB en 7 procesos (ejecutor incluido) · 739 MiB |
| `find` · captura 800×600 | mediana 19 ms · 163 ms |
| `fill` de 10 000 caracteres, el máximo | 5,6 s; por eso el plazo de escribir crece 1 ms por carácter |
| Cerrar el servicio con dos Firefox | 0,38 s |

**Límites:**

| Límite | Efecto |
|---|---|
| El contrato no tiene evento de diálogo | Un `alert` descartado no aparece en `status` |
| Una página en un bucle infinito | `cancel` responde, pero las órdenes siguientes agotan sus 10 s. BiDi no puede interrumpirla: hay que cerrar el espacio |
| Una página que se cierra con `window.close()` | Firefox termina y el espacio queda `crashed` |
| `reload`, `back`, `forward`, `snapshot`, `evidence`, datos sensibles | Rechazados por nombre, como en cualquier ejecutor |
| Texto con caracteres de uso privado U+E000–U+E05D | Rechazado: WebDriver los toma por teclas especiales |
| Sin Safe Browsing ni listas de certificados revocados (CRLite) | Se apagan con la red de fondo. Firefox no avisa de sitios peligrosos conocidos; los certificados se validan igual. Es un motor para pruebas y no recibe datos sensibles |
| Puerto BiDi en loopback | Otro proceso local puede adelantarse a la sesión; entonces el espacio no se abre. Una página web no puede conectarse (comprobado) |
| El motivo de un arranque fallido | No llega al cliente (C12 de la 058) |
| Solo Linux | En Windows y macOS el crate compila y el ejecutor se niega a arrancar |

No se ha medido la estabilidad en sesiones largas ni el comportamiento sin espacios de nombres de usuario.

## Fase 2 de Firefox: instalación y publicación (2026-12-28, Linux x86_64)

Solo en el paquete ligero. Uso y publicación en [`docs/release-linux.md`](../docs/release-linux.md#firefox-spec-047).

**Decisiones:**

- **Firefox no se redistribuye** (D4 de la 056). El *runtime* es el archivo oficial de Mozilla y cada usuario lo descarga de `archive.mozilla.org/pub/firefox/releases/`, el único origen nuevo que acepta `nautaz-download`, también tras una redirección (hoy responde 200 sin redirigir). Nuestra firma cubre su URL, tamaño, hash y cada archivo extraído. La ficha `packaging/engines/firefox.json` es la única fuente.
- **Identidad.** El build de la carpeta de motores es `162.0.2-nautaz<V>-<contenido>`, como en Chromium, porque el adaptador cambia con cada Nautaz. El `BuildID` de Firefox va en el campo opcional `engineBuild`, y con él se compara el saludo. Un ejecutor también exige la versión exacta de Nautaz.
- **`.tar.xz`** con `lzma-rust2` (Rust puro, Apache-2.0). El formato se declara en `archive.format`, no se adivina; sin él es `tar.gz`. Mismas reglas de extracción que antes, y un diccionario de 64 MiB como máximo, el que usa Mozilla.
- **Licencia.** El archivo de Mozilla no trae un texto suelto: `licenseUrl` lo sustituye, y solo se admite en el *runtime* de un ejecutor. Nuestras piezas siguen obligadas a incluir sus licencias.
- **Sin reinicio.** Firefox corre aparte y el enrutador lo encuentra al momento, también en una ventana sin Chromium.
- **Solo sin ventana.** El descriptor declara `headless`. `default firefox` se aplica a ese modo y dice que el de la ventana no cambia; pedirlo para la ventana da `ENGINE_MODE_UNSUPPORTED`.
- **Los paquetes completos siguen sin gestionar motores** (`ENGINE_PLATFORM_UNSUPPORTED`). El ejecutable completo compila otra ruta de arranque y no lleva el código que instala desde el release; abrirlo exigiría que dos Chromium (el incluido y uno instalado) compartieran reglas de elección, actualización y borrado. Desde el 2026-12-28 el `.deb` es ligero e instala Firefox como la copia ligera (E16–E18 de la 055); siguen fuera el `tar.gz` completo y el AppImage.

| Prueba | Resultado |
| --- | --- |
| `e2e_s3_engines_firefox047.py` (compilación de depuración, versiones 0.11.0 y 0.11.1) | 84/0: instalar desde el servidor HTTPS local y con `--from`, hash y firma falsos, origen no permitido, cortes al extraer y al probar, archivo alterado y reparado, en uso, predeterminado, borrar; actualizar con solo Firefox y con los dos motores descargando solo los adaptadores; `rollback`; la página la abre el Firefox instalado; sin procesos restantes |
| La misma, solo `local`, con los paquetes de release del contenedor | 21/0 |
| `e2e_s3_engines_firefox_ui.py` (DP-0) | 26/0, capturas claro/oscuro y ES/EN revisadas; el número varía en uno porque comprueba cada fase del progreso que llega a ver |
| Descarga real de `archive.mozilla.org` con el cliente de producción | Correcta, el hash coincide con la ficha |
| Firma de `SHA256SUMS` de Mozilla | Correcta, clave `14F2 6682 D091 6CDD 81E3 7B6D 61B7 B526 D98F 0353` |
| Ubuntu 24.04 limpio (contenedor, sin privilegios) | Se instala con GTK 3, ALSA y D-Bus; sin ellos, `ENGINE_DEPENDENCY_MISSING` nombra las 27 bibliotecas y no se activa nada |
| Regresiones | `e2e_s3_firefox047.py` 99/0, `e2e_s3_engine_router047.py` 74/0, `e2e_s3_engines055.py` 88/0, `e2e_s3_no_engine057.py` 54/0, `e2e_s3_updates059.py --only light,base` 59/0, `e2e_s3_engines_ui.py` 55/0, `e2e_s3_updates_ui.py` 25/0 |
| glibc de los paquetes | 2.30 como máximo |

| Medida (compilación de release, disco local) | Resultado |
| --- | --- |
| Descarga: Mozilla · adaptador | 93,1 MB · 0,7 MB |
| En disco: Firefox · adaptador | 347,7 MB · 1,9 MB |
| `engines install --from`: comprobar, extraer 51 archivos, probar una página y activar | 6,1 s (Chromium, 4,8 s) |
| Memoria máxima de Nautaz al instalar | 74 MiB, casi todo el diccionario xz (Chromium, 11 MiB) |

**Compatibilidad con la 0.11.0 publicada.** Con su paquete ligero real, descargado del release: `update verify-release` acepta un manifiesto con los dos motores y `engines install --from` instala el Chromium de los paquetes nuevos. Rechaza el descriptor de Firefox con `ENGINE_PACKAGE_INVALID` y no instala nada. No conoce Firefox, así que actualiza solo Chromium, como hasta ahora.

**Límites:**

| Límite | Efecto |
| --- | --- |
| Volver a la 0.11.0 con Firefox instalado | Esa versión lo lista como `incomplete` y sigue con Chromium. Si Firefox era el predeterminado sin ventana, hay que quitarlo con `engines default --unset` |
| Una pieza dañada durante `update install` | Falla antes de cambiar nada; la repara `nautaz engines install <motor>`, que comprueba los hashes y descarga solo esa pieza |
| Firefox depende de que Mozilla conserve el archivo | Si lo retira, no se instala hasta otra versión de Nautaz; el ya instalado sigue |
| Los parches de seguridad de Firefox llegan con cada versión de Nautaz | D5 de la 056 sigue abierta |
| Predeterminado ausente | Con solo Firefox y sin elegirlo, un espacio sin `engine` da `ENGINE_NOT_SELECTED` |
| Sin Chromium, la ventana | Mantiene desactivado lo que necesita su propio motor, aunque Firefox esté instalado |
| Bibliotecas del sistema | Un servidor sin escritorio necesita GTK 3, ALSA y D-Bus; Nautaz dice cuáles faltan, no las instala |
| Sin ejecutar | Los jobs de CI, la firma con la clave de release y la publicación |

## TDD, evidencia y final del spike

TDD de validación por backend, rechazo de refs cruzadas, negociación de capacidades, matriz de referencias, deadlines, aislamiento de worker y faltantes de motor. E2E con al menos un flujo funcional y una comprobación visual en cada backend viable. Registrar binario, versión, instalación, diez arranques en frío, huella RAM y resultados de fixtures. El entregable del spike es una recomendación de **integrar, conservar como runner opcional o diferir** cada motor y plataforma, con las capacidades realmente comprobadas. Un backend headless puede ser útil aunque no alcance paridad de escritorio.

### Pruebas de benchmark de motores

Usar [las distribuciones de Playwright](https://playwright.dev/docs/browsers) como referencia del laboratorio para medir arranque, memoria, estabilidad y cobertura de fixtures. Su Firefox incorpora parches y su build de WebKit tiene su propia procedencia. Registrar versión exacta y procedencia en cada corrida. Mantener una fila separada para un ensayo en Safari real si llega a ejecutarse. Esta prueba ayuda a estimar el coste de un runner opcional.

Fuentes: [Servo](https://servo.org/) · [WebDriver BiDi](https://www.w3.org/TR/webdriver-bidi/) · [Geckodriver](https://github.com/mozilla/geckodriver) · [Puerto BrowserEngine de Nautaz](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/crates/nautaz-runtime/src/engine.rs).
