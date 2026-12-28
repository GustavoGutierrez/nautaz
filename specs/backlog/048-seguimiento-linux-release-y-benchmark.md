# 048 — Linux: validación de escritorio, canal firmado y benchmark ampliado

> **Estado:** backlog — 2026-12-08 — alcance pendiente de la [004](../done/004-plataformas-rendimiento-release.md): escritorio Ubuntu (F39), publicación de actualizaciones firmadas (F46) y evaluación reproducible de agentes (F48).

## Objetivo y alcance

Completar las verificaciones de distribución en Linux que no cubren los contenedores, publicar actualizaciones mediante el formato firmado existente y ampliar el benchmark más allá de latencia y consumo de recursos. No se repiten el cierre de headless/servicio ni las pruebas ya registradas de empaquetado básico y rollback local. Windows/macOS siguen en la [028](../done/028-windows-y-macos.md) y la [034](034-windows-y-macos-ejecucion-y-firma.md); los perfiles persistentes opt-in, en la [020](020-perfiles-de-sesion-persistentes.md).

## Requisitos y aceptación

| ID | Requisito | Evidencia para cerrar |
| --- | --- | --- |
| F39 | Validar instalación de escritorio en Ubuntu limpio sin Chrome previo y documentar el soporte de X11, XWayland y Wayland nativo como escenarios distintos. | Registrar versión de Ubuntu, sesión, paquete y pasos de instalación, arranque sin privilegios, navegación y captura con sandbox activo. En Ubuntu 24.04, demostrar AppArmor activo y comprobar el perfil instalado/cargado o la vía de sandbox efectiva. Verificar solo los escenarios que se anuncien como compatibles y documentar el resultado en sesiones sin X11. |
| F46 | Publicar un canal Linux para el manifiesto firmado `nautaz.update/v1`, con origen definido y custodia, distribución de la clave pública y rotación documentadas. | Probar desde la URL publicada una actualización con firma y checksum verificados, y la recuperación mediante rollback si falla la comprobación de salud. Registrar cómo se rechazan contenidos modificados y la política de caducidad o *freeze*. **Hecho en la [059](../059-actualizacion-con-aprobacion.md)** salvo la prueba desde la URL publicada, que espera a la 0.11.0; el canal publica `nautaz.release/v1`, y `nautaz.update/v1` queda para actualizar desde archivos locales. `latest.json` sigue siendo un índice de descargas sin firma, no una fuente de confianza para instalar. |
| F48 | Extender el reporte reproducible a tokens, éxito de tareas y fidelidad visual. | Publicar corpus, scripts, configuración (versión, viewport/DPR, modo, modelo/tokenizador y presupuesto), resultados crudos y reporte. Contar catálogo, instrucciones, entrada, salida e imágenes cuando corresponda; usar aserciones independientes para éxito y referencias de página para fidelidad. Incluir repeticiones, fallos, reintentos y variabilidad sin atribuir al motor diferencias de configuración. |

## Dependencias y decisiones abiertas

- **F39:** disponer de un entorno Ubuntu limpio con kernel propio (máquina o VM de escritorio) y AppArmor activo; decidir el soporte declarado por backend antes de publicar resultados. Un contenedor sin AppArmor no cubre este criterio.
- **F46:** URL, clave, rotación y caducidad decididas en la [059](../059-actualizacion-con-aprobacion.md); queda coordinar la compatibilidad de perfiles con la 020 cuando aplique. Usar el [flujo de release Linux](../../docs/release-linux.md) como punto de partida.
- **F48:** reutilizar los [benchmarks S2](../../docs/benchmarks-s2.md) y [S3](../../docs/benchmarks-s3-perf.md); fijar baseline y umbrales antes de usar el informe como gate de release.
- **Pruebas:** TDD para reglas nuevas de confianza y caducidad del actualizador; smoke instalado para F39, E2E con paquetes y claves de prueba para F46, y ejecución reproducible con aserciones independientes para F48.
