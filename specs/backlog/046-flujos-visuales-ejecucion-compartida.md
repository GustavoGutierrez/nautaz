# 046 — Flujos visuales de QA y ejecución compartida

> **Estado:** backlog — 2026-12-07 — P2 tras probar evidencia, perfiles y CI. La ejecución alojada queda como fase condicionada.

## Objetivo y alcance

Acercar a equipos de QA las partes más valiosas de un constructor visual y un servicio de ejecución compartida. La primera versión permite editar, revisar y lanzar pruebas deterministas sobre aplicaciones de prueba propias y compartir el resultado sin que el receptor instale Nautaz. Comienza con un flujo local y archivos versionables. Las capacidades de servicio requieren validación operativa y demanda.

## Requisitos y aceptación

| ID | Requisito | Criterio verificable |
|---|---|---|
| F01 | Editor de escenarios como lista ordenable de pasos tipados en egui. Lanzar con una plantilla de prueba funcional, una de responsive y una de regresión visual. | Una persona crea un escenario «Abrir → Buscar → Verificar» desde teclado o ratón y lo guarda para abrirlo de nuevo. Reordenar o eliminar un paso inválido muestra sus dependencias antes de guardar. |
| F02 | Importar un plan compatible o iniciar desde un hallazgo, validar, previsualizar efectos y exportar Gherkin/plan cuando la conversión preserve significado. | El mismo escenario da el mismo resultado desde UI y CLI. Un paso no representable se mantiene visible con su motivo. La revisión previa lista parámetros requeridos y el perfil de prueba seleccionado. |
| F03 | Cola local acotada con estados, progreso, resultados, cancelación, límites y repetición manual. | Dos suites sobre staging propio respetan el cupo, separan perfiles y publican evidencia. Una cancelación parcial conserva lo ejecutado y causa indicada. Reiniciar no vuelve a ejecutar trabajos que estaban activos. |
| F04 | Entrega compartida por exportación a archivos y, en fase posterior, almacenamiento privado administrado por el equipo. | Un colega abre el informe con navegador corriente. Cuando se habilite un servicio, puede revocarse el enlace configurado, probar expiración y eliminar el artefacto según retención. |
| F05 | Runner privado opcional bajo administración del equipo. Añadir autenticación, autorización por proyecto, aislamiento, presupuestos, retención y trazabilidad antes de ofrecer ejecución alojada. | En una prueba con dos proyectos, resultados y sesiones quedan aislados. Revisar un job y su historial desde el servicio. Medir latencia, concurrencia sostenible y coste real de operación antes de ofrecerlo de forma general. |
| F06 | Asistencia para proponer pasos a partir de una prueba grabada o una descripción del caso, con revisión explícita. | El usuario recibe pasos editables y un diff. El texto del sitio se interpreta como datos. Solo se ejecuta el plan tipado que el usuario valida y las políticas locales permiten. |

## Diseño e implementación

- **Autoría en egui.** Reusar inspector, panel de pasos, controles ES/EN, localizadores y vista previa existente. Al seleccionar un elemento en Nautaz, sugerir localizador semántico y ofrecer un selector alternativo cuando sea ambiguo. Nada obliga a crear un lienzo de nodos ni un intérprete nuevo. El formato del proyecto de la 044 enlaza a planes/Gherkin. Exponer edición simple, duplicar, mover y deshacer. Los parámetros de sesión y valores sensibles se referencian mediante nombre. Las credenciales de un entorno se resuelven localmente y quedan fuera de plantillas y resultados.
- **Cola acotada.** Reutilizar `nautaz-runtime/src/scheduler.rs`, `spaces.rs`, cancelación y cuotas de artefactos. Persistir metadatos como `jobId`, fingerprint de revisión, timestamps, alcance y estado; nunca un token de sesión exportable. Estados propuestos: en cola, en ejecución, completado, fallido, cancelado e interrumpido. Repetir crea un job nuevo. Las acciones previas siguen quedando en el historial, sin presuponer rollback. Los fallos de ejecución distinguen pruebas, configuración y runtime.
- **Compartir primero con archivos.** La 044 ya proporciona HTML/ZIP sanitizados. Ofrecer Exportar y Abrir informe. Un repositorio corporativo de artefactos puede servir de primer mecanismo remoto. Solo añadir un backend propio si la alternativa de archivos deja una brecha que el equipo usa y pagaría. Identidad, expiración, borrado y retención se implementan antes de habilitar enlaces.
- **Runner opcional.** Prever un ejecutor por entorno con sus propios límites, identidad y cuenta de pruebas. La primera integración remota admitirá aplicaciones propias en una lista autorizada por el administrador. Separar cola de ejecución y almacenaje de evidencias. Mantener las credenciales en el ámbito de ejecución y entregar únicamente resultados redaccionados. Evitar capturar sesiones personales o promover acciones sobre sitios ajenos. Escalar capacidad siguiendo el benchmark 045 y las licencias de dependencias.

## Cortes, pruebas y condición de avance

- **046-A.** F01–F02 y F04 local. E2E de edición→validación→ejecución→exportación en una app de prueba propia. TDD para esquemas, dependencias de pasos, parámetros y conversiones con resultados parciales.
- **046-B.** F03 y primer F06 en modo borrador. TDD de transiciones, cupos, recuperación tras reinicio, cancelación propiedad del job, reintentos explícitos y filtros de datos. E2E con dos suites exitosas y una interrumpida. Evidencia con tres plantillas verificadas.
- **046-C.** F04 remoto y F05 solo si pilotos confirman que compartir archivos o usar CI resulta insuficiente, existe un comprador y hay un responsable de operar el servicio. Gate de aislamiento entre proyectos, expiración, borrado, límites y coste. Publicar primero una prueba interna.

**Dependencias.** 042 aporta identidad y perfiles. 044 aporta el tipo de resultados y el paquete portable. 045 define la capacidad de carga medida. La 047 no es requisito.

Fuentes: [Scheduler de Nautaz](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/crates/nautaz-runtime/src/scheduler.rs).
