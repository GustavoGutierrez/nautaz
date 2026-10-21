# S3 — plataformas, headless, rendimiento y release comercial

> **Estado:** backlog — especificación pendiente. El bootstrap de plataformas puede adelantarse cuando se decida iniciar S2/S3; no autoriza anunciar soporte no probado.

Estado: especificación pendiente. Las tareas de bootstrap pueden adelantarse en paralelo al desarrollo funcional de S2; no requieren terminar todo S2. No autoriza a anunciar soporte no probado.

## Resultado esperado

Distribución autocontenida para Ubuntu, Windows y macOS, y servicio Linux sin escritorio del usuario. El agente controla el mismo contrato en todos los modos. CEF está incluido en el producto; no se descarga un Chrome externo en cada ejecución.

## Requerimientos

| ID | Requerimiento | Gate verificable |
| --- | --- | --- |
| F39 | Ubuntu desktop | Bundle y smoke en máquina limpia, X11 y Wayland según soporte declarado |
| F40 | Windows desktop | Bootstrap sandbox CEF, input sin foco global, empaquetado y actualización |
| F41 | macOS desktop | App/helper bundles, NSApplication, sandbox configurado, firma/notarización |
| F42 | Linux servicio | Sin observador; misma API y evidencia que desktop |
| F43 | Linux headless nativo | Ejecutar sin DISPLAY ni WAYLAND_DISPLAY ni Xvfb; renderer/sandbox/PNG/E2E correctos |
| F44 | Recuperación | Renderer crash afecta espacio correspondiente; reporta error y permite recrear |
| F45 | Perfiles persistentes opt-in | Cifrado de secretos del SO, locking, exportación autorizada y versión de perfil |
| F46 | Actualización | Paquetes/manifiestos firmados, verificación, rollback compatible |
| F47 | Limpieza y retención | Cuotas de memoria/disco/frames, cierre sin procesos huérfanos |
| F48 | Benchmark reproducible | Reporte de latencia, CPU/RSS, tokens, éxito y fidelidad, con dataset y scripts |

## Matriz de plataformas

| Plataforma | Primer target | Bloqueo en código S1 | Trabajo para habilitar |
| --- | --- | --- | --- |
| Ubuntu 24.04 x86_64 | Primero | Runtime no probado | SDK CEF + dependencias, loader, sandbox, display, smoke |
| Windows 11 x86_64 | Segundo | Retorno de error deliberado | CEF sandbox bootstrap ejecutable/DLL, manifests, recursos, paths y ACL |
| macOS Apple Silicon | Tercero | Retorno de error deliberado | Framework/helper layout, carga dinámica, NSApplication/event loop, firma |
| macOS Intel | Posterior | Sin validación | Build nativo y matriz GPU/fonts |
| Linux/Windows ARM64 | Posterior | Sin validación | CI y bundles separados; upstream compatible no garantiza producto compatible |

No basta con que Rust compile para otro target. Los archivos CEF, sandbox, helpers y event loops cambian por plataforma. No eliminar los errores explícitos de S1 antes de completar pruebas nativas.

## PoC obligatorio de headless

1. Fijar versión exacta CEF/Chromium, commit del binding y plataforma.
2. Crear browser offscreen en servicio, sin compositor UI.
3. Probar lanzamiento en proceso no-root sin variables DISPLAY/WAYLAND_DISPLAY. Investigar opciones Ozone/headless soportadas por esa distribución: no asumir que un flag de Chrome funciona igual en CEF.
4. Verificar sandbox activo y límites de recursos; navegar fixture con JS/CSS/fuentes/canvas/WebGL según capacidades.
5. Obtener screenshot, input, AX, red, video y métricas; comparar con modo desktop. Documentar diferencias de GPU/visibility/timing.
6. Si no funciona, mantener backend Linux+Xvfb como fallback explícito y abrir decisión entre ajustar integración CEF o construir un target headless Chromium empotrado propio. No sustituir silenciosamente por Chrome del sistema.

El release que anuncie “headless nativo” queda bloqueado si este PoC falla. Un servicio sin monitor con Xvfb puede distribuirse como modo alternativo identificado, pero no satisface por sí solo ese término.

## Optimización por evidencia

### Event loop y scheduling

S1 sondea periódicamente. Reemplazarlo por integración de `on_schedule_message_pump_work` con deadlines monotónicos y wake del event loop; fairness entre UI/control/render. Sin busy loop permanente y sin sleeps arbitrarios de larga duración. El comando `cancel` debe tener prioridad. Medir cola, tiempo de ejecución y tiempo total por separado.

Para N espacios: cuotas de concurrencia; espacios en medición no se suspenden automáticamente; previews de mosaicos fuera de vista sí pueden reducirse sin modificar el viewport. Suspensión explícita debe advertir que afecta JS/timers/mediciones y no es válida durante una prueba temporal.

### Render y memoria

Primero asegurar corrección del pipeline CPU BGRA. Instrumentar copias por frame y bytes/s. A 1280×800, un frame de cuatro bytes/píxel ocupa 4.096.000 bytes antes de compresión; ocho espacios a 30 fps exceden 983 MB/s si se copian todos completos una vez. No confundir menor tamaño PNG con menor coste del framebuffer.

Optimizar dirty rectangles, reutilizar buffers y evitar BGRA→RGBA en cada presentación si el compositor admite BGRA. Luego importar texturas compartidas: D3D en Windows, IOSurface/Metal en macOS y mecanismos disponibles Linux según CEF/wgpu. Validar synchronization fences, ownership y cierre; nunca reutilizar handles expirados. No afirmar zero-copy hasta instrumentar las copias reales.

El frame más nuevo reemplaza pendientes. Grabación necesita otra cola bounded y política explícita de dropping; no puede bloquear el hilo CEF. PNG/video y escritura van a workers con snapshots de datos inmutables. No retener el mutex del estado durante encoding o I/O.

### Motor mínimo

No desactivar por defecto JS, imágenes, CSS, fuentes, WebGL, accesibilidad, site isolation o sandbox para mejorar números. Modos de bloqueo de recursos son opt-in y se etiquetan como semánticamente distintos. Mantener builds debug/release separados. Auditar flags y el runtime distribuido con pruebas de funcionalidades.

Construcción custom de Chromium/CEF solo si el perfil demuestra un ahorro material que compensa seguridad/mantenimiento. ADR adicional debe indicar componente eliminado, bytes/RSS/latencia ganados, webs afectadas, actualización upstream y tests que detectan regresiones.

## Rendimiento y metodología

Usar los presupuestos de `../done/001-arquitectura.md`; primero medir baseline, después fijar gates definitivos. Corpus mínimo:

- HTML estático, formulario React controlado, SPA con router, tabla 1000 filas.
- Iframe cross-origin y OOPIF, shadow DOM abierto, canvas, redirecciones, errores TLS.
- Streaming/WebSocket, heavy JS, WebGL y fonts.
- 1/4/8 espacios; resize/DPR; CPU-only y GPU cuando esté soportado.

Comparar versiones del mismo producto antes/después y, si procede, herramientas externas con mismo modelo, mismo presupuesto, misma tarea y criterio de éxito. Incluir fallos, reintentos y flaky rate. No llamar “mejor que ego-lite” a una inferencia sobre arquitectura.

| Métrica | Definición |
| --- | --- |
| Control latency | Recepción→aceptación motor, con cola aparte |
| Visual latency | Acción→frame presentado del efecto observado |
| End-to-end | Solicitud de negocio→aserción cumplida |
| Memoria | RSS por proceso y agregado; PSS cuando disponible; GPU aparte |
| CPU | Tiempo de CPU acumulado / ventana; normalización documentada |
| Tokens | Tokenizer/modelo exactos, catálogo/skill/input/output/imágenes incluidos |
| Éxito | Aserciones independientes; no autocalificación del agente |
| Estabilidad | Repeticiones por tarea y tasa de fallo; intervalo de confianza |

## Diseño UI

Mosaico de observación, sin controles de navegador en tarjetas. Paleta neutra cálida, grafito y verde de estado, contraste legible, tipografía del sistema o licenciada. Jerarquía: espacio/tarea, fase, viewport, superficie y error contextual. Nada de degradados obligatorios ni morado ornamental.

Compositor conserva aspect ratio, permite foco visual de un espacio y vuelve a mosaico; no cambia el foco de input de la página por observar. Estado loading/failed/recording visible sin depender solo de color. Escalado HiDPI correcto, textos de UI localizables y navegación accesible en controles de la aplicación. El cursor del agente mantiene coordenadas CSS; transformar para DPR/zoom/escala de tarjeta. Preview debe mostrar antigüedad si deja de actualizar.

La fidelidad E2E compara solo contenido de página con su configuración declarada. Las sombras, títulos y cursor de la UI no forman parte de screenshot de página salvo exportación explícita.

## Distribución y comercialización

- Fijar versiones y guardar lockfile, checksums del SDK y manifest del bundle; no descargar dependencias arbitrarias en startup del cliente.
- Generar SBOM SPDX/CycloneDX de crates, SDK, recursos y codecs. Revisar licencias directas/transitivas; conservar notices.
- Documentar licencia del código propio y de assets/font. Que un SDK permita venta no elimina condiciones de terceros.
- Windows: firma de código e instalador con desinstalación limpia; sin cambiar configuración global de seguridad.
- macOS: firma de host, framework y helpers; notarización y prueba en máquina limpia.
- Linux: paquete/bundle con dependencias del SO declaradas; sandbox funcional como usuario no-root.
- Política CVE: seguimiento Chromium/CEF, severidad, plazo de actualización definido por el equipo, test de regresión y rollback.
- Artefactos con retención configurable; no telemetría de páginas/credenciales por defecto. Logs de diagnóstico opt-in y redactados.

## Casos de uso de aceptación

**UC12 instalación:** máquina sin Chrome instala el producto, crea espacio, navega y captura sin descarga de navegador externo. **UC13 servidor:** CI sin escritorio ejecuta suite, devuelve reports y termina sin procesos huérfanos. **UC14 upgrade:** nueva versión verifica firma y conserva perfil opt-in compatible; rollback manejado. **UC15 saturación:** al exceder cuotas devuelve BUSY/RESOURCE_LIMIT y mantiene UI/control responsivos.

## Secuencia incremental

1. Cerrar gate S1 en Linux, sandbox y smoke real.
2. Integrar scheduler/observación semántica S2; bootstrap Windows/macOS puede ejecutarse en paralelo.
3. Resolver headless nativo antes de prometer soporte servidor sin display.
4. Completar Gherkin, grabación, métricas y MCP por lotes de funcionalidades.
5. Medir corpus; optimizar bottlenecks, no reescribir componentes sin evidencia.
6. Firmar/empacar, validar en máquinas limpias y publicar únicamente capacidades comprobadas.
