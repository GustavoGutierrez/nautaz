# 045 — Paridad de escritorio, rendimiento e interoperabilidad MCP

> **Estado:** backlog — 2026-12-07 — Medición y diagnóstico primero. Grabación Windows y escritorio macOS por cortes independientes.

## Objetivo y alcance

Reducir las diferencias entre paquetes, hacer visible la capacidad real por máquina y medir qué ahorro aportan refs, deltas y planes frente a alternativas. Mejora el transporte local publicado, la grabación y el escritorio. La revisión de firma de código, certificados y notarización se difiere a un trabajo posterior. La evaluación de Firefox y WebKit vive en 047.

## Requisitos y aceptación

| ID | Requisito | Criterio verificable |
|---|---|---|
| P01 | Medir eficiencia y estabilidad en tareas de navegador equivalentes mediante el benchmark de esta especificación. | Publicar versión exacta, hardware, modelo/cliente si aplica, fixtures, configuraciones, logs redactados y resultados de éxito, tokens, duración p50/p95, memoria y transferencia. Publicar fallos y funciones no comparables. |
| P02 | Permitir cancelación cooperativa de una solicitud MCP en espera, y admitir trabajo de espacios distintos solo hasta el límite comprobado. | Una cancelación no bloquea la sesión, no cancela otro cliente y da un resultado coherente con la revisión MCP usada. Un cliente con una revisión anterior conserva el comportamiento pactado. La CLI de cancelación sigue funcionando. |
| P03 | Diagnóstico y capacidades por paquete y plataforma. | El binario, el asistente, README y descargas reflejan el mismo estado de motor, ventana, grabación y funciones por sistema. Cada función parcial muestra el motivo. |
| P04 | Grabación en Windows x64, primero WebM con cursor y acciones y luego los formatos que puedan verificarse. | Instalador o ZIP reproducen la fixture grabada, con marcas y redacción de escritura sensible. Probar inicio, pausa/stop donde corresponda, cierre abrupto, cuota y recuperación de archivos parciales. |
| P05 | Ventana macOS Apple Silicon con observación de espacios. | Primer corte: arranque, una página, teclado/ratón y cierre repetido en hardware real. Segundo: mosaico, inspector, leases y smoke de ventana. La tabla pública cambia a disponible solo tras el segundo corte. |
| P06 | Verificación separada de paquetes Linux, Windows y macOS y decisión posterior sobre arquitecturas. | El CI verifica el contrato común y, para cada artefacto, lo declarado disponible. Pruebas en X11/Wayland, Windows 11 x64 y macOS Apple Silicon con resultados publicados. Linux ARM64, Windows ARM64 e Intel Mac se estiman con disponibilidad de CEF, artefactos y demanda. |

## Diseño y orden de implementación

### Pruebas de benchmark · 045-A

Evaluar Nautaz con [Vercel agent-browser](https://github.com/vercel-labs/agent-browser) y [Playwright MCP](https://github.com/microsoft/playwright-mcp) como referencias de medición. Separar la ruta común de las pruebas exclusivas de cada interfaz. Registrar qué interfaces se utilizaron en cada ejecución.

**Medir antes de cambiar los valores por defecto.** Reusar `bench/tasks.py`, `bench/transports.py`, `bench/mcp_sizes.py` y fixtures de Chromium. Separar microbenchmarks de protocolo de tareas completas. El primero fija documento y acciones y mide bytes, latencia y tamaño del catálogo. El segundo usa las mismas páginas, modelo, prompt de objetivo y presupuesto de acciones. Fijar versiones, viewport y configuración de aislamiento, registrar navegador real y número de iteraciones. Correr al menos 30 repeticiones por tarea determinista tras calentamiento. Medir éxito por aserción externa, no por el texto del agente. Capturar tokens de catálogo, observación y total del proveedor cuando estén disponibles; indicar costes con tarifa fechada. Cada combinación usa un fixture estático, uno dinámico y uno responsive con iframe. El resultado sirve para elegir entre `find`, DOM, AX interactivo, delta y plan. Mantener DOM como valor por defecto hasta que exista una decisión con datos. Antes de proclamar mejora, hacer un gate de calidad: ningún deterioro en las aserciones obligatorias de fixtures; meta del corte comprimido, al menos 20 % menos tokens medianos que la línea base de Nautaz en tareas donde aplique, con medición publicada. Cualquier conclusión comparativa se limita a las tareas y condiciones que se midieron.

### Implementación · 045-B a 045-D

**045-B · Cancelación e independencia.** Reusar el scheduler de runtime, la cancelación por generaciones y el endpoint local. En `nautaz-interfaces/src/mcp.rs` independizar lectura de stdin, procesamiento y escritura ordenada por mensaje completo. Mantener tabla acotada de trabajos en curso por conexión y `requestId`, mapear al trabajo interno y cancelar con ownership aplicado por daemon. Confirmar las diferencias de notificación y respuesta en las dos revisiones soportadas antes de cambiar la lógica de `era.rs`. Empujar concurrencia solo cuando scheduler y lease la habiliten; el mismo espacio conserva serialización de mutaciones. Los errores de saturación son recuperables e indican el límite. Presupuesto de catálogo medido con `bench/mcp_sizes.py`. Priorizar la compacidad y compatibilidad de las cinco herramientas públicas.

**045-C · Windows.** El script actual documenta incompatibilidad del CRT dinámico de la versión precompilada de libvpx con el build MSVC estático. Primero validar encoder fijado compilado con CRT compatible mediante el mecanismo de source-build existente o un artefacto CI reproducible. Confirmar qué DLLs distribuye y cómo se licencian. Después integrar la feature `recording` al paquete Windows con WebM comprobado y reutilizar muxer y overlays existentes. Si requiere alternativas, medir WebM y memoria/CPU antes de publicar formatos extra. No supeditar este corte a firma de instaladores.

**045-D · macOS.** La 034 documenta que el servicio arranca, con la ventana bloqueada por la coordinación CEF/winit en `NSApplication`. Hacer spike nativo sobre `crates/nautaz-cef/src/mac.rs`, bootstrap y desktop, con un único propietario del event loop y trabajo OSR en el hilo correspondiente. Validar lifecycle de helpers, escala Retina, foco, menús, crash/reap, memoria y cierre antes de quitar el gate. Mantener servicio y ventana como capacidades distintas hasta tener evidencia. Actualizar la 034 con resultados de estas entregas al integrarlas.

## Pruebas y evidencia

- **TDD de lógica crítica.** Propiedad y alcance de cancelación, expiración de trabajos, lectura después de cancelar, contrapresión, jobs intercalados, detección de capacidades, códigos de error y resultados parciales. Pruebas de compatibilidad con ambas eras de MCP y clientes reales de 042.
- **E2E.** Extender `e2e_s2_cancel.py`, `e2e_s2_mcp.py` y `e2e_s3_recording019.py`. Registrar versión y tipo de paquete, fixture, límites y conducta observable al revocar una acción. Comparar con tests actuales de lanzamiento y humo por sistema.
- **Riesgos.** CEF condiciona el desktop macOS y los targets. Si el spike macOS falla, publicar la evidencia técnica y sostener servicio. Si la grabación Windows degrada recursos, habilitarla únicamente al pasar pruebas de carga y producir cifras. Revisar saturación de catálogo para clientes y no aumentar superficie sin uso medido.

Fuentes: [Spec 034](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/specs/backlog/034-windows-y-macos-ejecucion-y-firma.md) · [Guía de empaquetado Windows/macOS](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/docs/release-windows-macos.md) · [MCP actual](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/docs/mcp-current-state.md) · [Benchmarks AX Nautaz](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/docs/benchmarks-snapshot-ax.md).
