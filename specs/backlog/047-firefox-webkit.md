# 047 — Firefox y WebKit para pruebas entre motores

> **Estado:** backlog — 2026-12-07 — Investigación independiente. Las entregas del navegador Chromium pueden avanzar sin esta spec.

## Objetivo y alcance

Ejecutar un subconjunto de los mismos escenarios de QA en Chromium, Firefox y WebKit. La primera evidencia buscada es una incompatibilidad funcional o visual que Chromium por sí solo no muestra. Comenzar en modo headless. Evaluar coste de descarga, empaquetado, soporte y diferencias de fidelidad antes de integrar motores a la ventana.

## Opciones y decisión propuesta

| Ruta | Valor | Coste y límites |
|---|---|---|
| **A. Runner externo opcional, primero como spike** | Permite medir valor con Firefox y WebKit en CI usando distribuciones versionadas. El núcleo Rust mantiene su contrato y solo usa un límite de proceso. | Puede utilizar compilaciones específicas del ejecutor. El informe identifica el binario y el origen de cada build. La compatibilidad con ediciones comerciales se verifica por separado. Requiere dependencias externas opt-in y revisión de licencias. |
| **B. Adaptador Rust y WebDriver/BiDi según motor** | Mayor control de la integración desde Rust. Firefox ofrece un camino razonable para investigar con geckodriver/WebDriver BiDi. | La cobertura BiDi, capturas, layout, AX, red y perfiles difiere entre implementaciones. Safari se evalúa por separado con las interfaces de Apple sobre macOS real. El contrato disponible se determina por prueba, no por nombre del estándar. |
| **C. Motores embebidos** | Integración más estrecha con el mosaico si cada motor ofrece un camino sostenible de renderizado e interacción. | Mayor esfuerzo de ciclo de vida, seguridad, actualizaciones y distribución. Evaluar después de demostrar que el runner headless tiene valor y que una ventana para otros motores es necesaria. |

**Decisión propuesta para el spike:** A es la referencia de alcance y tiempo. Hacer en paralelo una prueba técnica pequeña de B para Firefox si reduce dependencias. Conservar Chromium/CEF en el flujo principal. Descargar motores auxiliares solo bajo una acción explícita del usuario o una configuración CI versionada. Los reportes dirán «WebKit» o «Safari» según el binario real medido.

## Requisitos y aceptación

| ID | Requisito | Criterio verificable |
|---|---|---|
| M01 | Ejecutar la misma fixture con Chromium, Firefox y WebKit, con registro exacto de motor, build, sistema, viewport, DPR y backend. | Una corrida CI produce tres resultados trazables y deja ver cuál no pudo ejecutarse y por qué. |
| M02 | Negociar capacidades de cada backend. Empezar por navegación, localización, clic/relleno, espera, texto y captura cuando se demuestren. | La UI/CLI marca `unsupported` para operaciones fuera del contrato y mantiene un código de error inequívoco. Ningún motor es sustituido en silencio. |
| M03 | Reutilizar contratos de Gherkin, `expect` y evidencia, así como IDs de ejecución. | Un escenario funcional pasa en motores aplicables. Uno diseñado para una diferencia de motor produce un hallazgo reproducible con el motor y las condiciones. |
| M04 | Aislar refs, perfiles, navegación, caché y artefactos por motor/worker y versión de referencia. | Una ref de otro motor, worker o documento no se puede usar. Cancelar un worker no interrumpe otro. El cierre limpia hijos y temporales según la política. |
| M05 | Crear referencias visuales por motor, sistema y viewport/DPR con tolerancias y máscaras explícitas. | La comparación de regresión de cada motor usa su propia referencia. El informe ofrece una vista lado a lado entre motores como diagnóstico etiquetado. La actualización de referencias se solicita por separado. |
| M06 | Establecer un gate de soporte y distribución antes de ofrecer integración estable. | Medir tamaños, tiempo de arranque, CPU/RAM, estabilidad, frecuencia de actualización, seguridad de paquetes y licencias. Decidir qué motor y plataforma se mantienen según evidencia y demanda. |

## Diseño técnico y fases

1. **Matriz de contrato.** Fijar fixtures en localhost: navegación, formulario, CSS responsive, foco, iframe y diferencia visual controlada. Describir expectativas comunes y excepciones por backend en un manifiesto. Definir un resultado explícito por capacidad y motivo. Publicar tabla «verificado / parcial / no disponible» para DOM/AX, refs, interacción, red, vídeo y overlay.
2. **Adaptador de proceso.** Reutilizar el puerto `BrowserEngine` donde sea compatible con su propiedad de hilo. Hacer el laboratorio con un runner externo si el bucle del backend difiere de CEF. El proceso auxiliar tiene un saludo versionado y mensajes tipados locales; evitar exponerlo por red como dependencia de la prueba. La siguiente integración adapta comandos del subconjunto común en un crate separado, sin meter tipos del backend externo a Gherkin ni a la UI. El supervisor gestiona deadline, grupos de procesos, errores estructurados y limpieza ordenada. CEF mantiene su event loop actual.
3. **Identidad y artefactos.** Requerir un descriptor de motor en cada corrida externa y conservar su trazabilidad hasta el HTML/JUnit de la 044. Los localizadores portables pueden repetirse; las refs de una inspección se resuelven solo en el backend que las emitió. No compartir perfiles Chromium con trabajadores Firefox/WebKit. Mantener capturas y vídeos detrás de capacidades verificadas.
4. **Distribución y fidelidad.** Fijar versión, plataforma, fuente y checksum de las dependencias que administre Nautaz. Verificar licencias y avisos antes de un bundle. Mantener caché explícita por motor y versión y documentar GitHub Actions para instalación opcional. Comparar Safari real en macOS mediante un fixture propio antes de hacer afirmaciones sobre Safari. Evaluar oferta de escritorio solo cuando aparezcan casos que requieran inspección y no se resuelvan con la evidencia headless.

## TDD, evidencia y final del spike

TDD de validación por backend, rechazo de refs cruzadas, negociación de capacidades, matriz de referencias, deadlines, aislamiento de worker y faltantes de motor. E2E con al menos un flujo funcional y una comprobación visual en cada backend viable. Registrar binario, versión, instalación, diez arranques en frío, huella RAM y resultados de fixtures. El entregable del spike es una recomendación de **integrar, conservar como runner opcional o diferir** cada motor y plataforma, con las capacidades realmente comprobadas. Un backend headless puede ser útil aunque no alcance paridad de escritorio.

### Pruebas de benchmark de motores

Usar [las distribuciones de Playwright](https://playwright.dev/docs/browsers) como referencia del laboratorio para medir arranque, memoria, estabilidad y cobertura de fixtures. Su Firefox incorpora parches y su build de WebKit tiene su propia procedencia. Registrar versión exacta y procedencia en cada corrida. Mantener una fila separada para un ensayo en Safari real si llega a ejecutarse. Esta prueba ayuda a estimar el coste de un runner opcional.

Fuentes: [WebDriver BiDi](https://www.w3.org/TR/webdriver-bidi/) · [Geckodriver](https://github.com/mozilla/geckodriver) · [Puerto BrowserEngine de Nautaz](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/crates/nautaz-runtime/src/engine.rs).
