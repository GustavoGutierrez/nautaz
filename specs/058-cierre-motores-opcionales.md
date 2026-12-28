# 058 — Correcciones finales de los motores opcionales

> **Estado:** in-progress — 2026-12-27 — corregidos en Linux C1, C4, C6, C18 y C20, que bloqueaban la 0.11.0 (causas y cifras en «Correcciones de la 0.11.0»); el resto se ejecuta al final, cuando terminen la [055](055-instalador-ligero-y-motor-separado.md), la [056](056-gestor-de-motores.md), la [057](057-nautaz-sin-motor.md) y la [047](047-firefox-webkit.md).

## Objetivo

Reunir en un solo sitio los defectos y comprobaciones pendientes que aparezcan al hacer opcionales los motores, y corregirlos juntos al final. Las demás specs de la serie enlazan aquí lo que dejen pendiente.

## Alcance / no alcance

**Alcance:** los puntos de la tabla y los que se añadan durante la serie.

**No alcance:** funciones nuevas; requisitos propios de las otras specs, que se cumplen en ellas; imágenes Docker, aplazadas por el usuario.

**Orden de entrega, decidido por el usuario (2026-12-27):** la 0.11.0 se publica antes que Firefox, WebKit y Servo, con el instalador ligero incluido. Antes de publicarla se corrigen C1, C4 y C6, y se valida C2 en GitHub Actions. El resto de esta spec se ejecuta después de los motores.

## Requisitos

| ID | Pendiente | Origen | Criterio de aceptación |
| --- | --- | --- | --- |
| C1 | **Corregido (2026-12-27).** Las pruebas de bloqueo de archivos y sockets de `nautaz-runtime` fallan al azar en torno al 4 % de las ejecuciones (10 de 200 con los cambios de la 057, 8 de 200 antes; medido por el agente de esa fase) | 057, fase 1 | Causa identificada y corregida, sin reintentos que la oculten; 0 fallos en 200 ejecuciones |
| C2 | **Hecho (2026-12-28):** el PR 17 quedó en verde en Linux, Windows y macOS y la 0.11.0 está publicada. Los cambios no se habían probado en Windows ni macOS | 057, fase 1 | Decidido por el usuario (2026-12-27): no se hace en local. La compilación, el empaquetado y el smoke del paquete se ejecutan en GitHub Actions, en runners de Windows y macOS, y quedan en verde. La prueba manual en equipos reales sigue en la 034 y no bloquea esta spec |
| C3 | `credentials list`, `cookies sources`, `state keyStatus` y `memory` responden `ENGINE_NOT_INSTALLED` sin motor, porque los atiende el adaptador de CEF | 057, fase 1 | Los atiende el host y responden igual con motor y sin él, sin devolver valores secretos |
| C4 | **Corregido (2026-12-27).** `click` por ref devuelve a veces `focus.after` vacío, y `e2e_s2.py` falla entonces en «F22 click by ref» (137 de 600 clics con el motor aparte y 144 de 600 con el paquete completo, con seis procesos a la vez). El mismo efecto pierde el primer clic tras cargar en `e2e_s2_dialogs.py`: el diálogo no llega a abrirse (13 de 50 antes del enrutador y 12 de 50 después, con nueve procesos a la vez) | 055, nivel 1 | Causa identificada y corregida; 0 de 600 con la misma carga |
| C5 | La ventana no incluye AccessKit: los nombres accesibles y los avisos de fase existen en egui, pero un lector de pantalla no los recibe. Es anterior a esta serie | 056, M15 | Decidir si se añade; si se hace, Orca lee los controles y los cambios de fase de «Motores web» |
| C6 | **Resuelto (2026-12-27): se conservan.** Las pausas y revocaciones de agentes viven en memoria: cualquier reinicio de Nautaz las anula. El botón de reinicio lo avisa | 057, N02 | Decidir si deben conservarse entre arranques |
| C7 | La ventana no puede borrar el motor sobre el que corre; hay que cerrarla y usar la CLI | 056, M12 | Borrarlo desde la ventana, por ejemplo al reiniciar sin motor, o confirmar el límite actual |
| C8 | **Resuelto (2026-12-27, 056).** El informe de una ejecución nombraba Chromium pero no su versión | 057, N09 | `capabilities.engines[]` da versión y build, y `summary.json` los guarda |
| C9 | Cerrar Nautaz, o matar el proceso de una ejecución con SIGKILL, puede dejar sin exportar la evidencia de los escenarios a medias; en «Informes» sale como «Incompleta». Si muere solo el proceso de la ejecución, sus espacios siguen abiertos en la ventana | 057, N08 | Decidir si Nautaz limpia esos espacios y carpetas al detectar que el proceso murió |
| C10 | «Informes» solo mira la carpeta de salida declarada en cada proyecto: las ejecuciones con `--artifacts-dir` en otra carpeta no aparecen | 057, N09 | Decidir si se registran otras carpetas o se confirma el límite |
| C11 | Los secretos de un proyecto solo llegan por variables de entorno; desde la ventana hay que cerrar Nautaz y abrirlo con ellas. La bóveda solo se usa con `nautaz projects run --allow-credentials` | 057, N08 | Decidir si la ventana puede ofrecer la bóveda con permiso explícito |
| C12 | Un ejecutor no puede decir por qué no arranca (biblioteca o sandbox ausentes): su salida de error se descarta para no filtrar datos de la página y solo llega `ENGINE_START_FAILED` | 056, M11 y M16 | `ENGINE_DEPENDENCY_MISSING` nombra lo que falta, con un mensaje acotado y sin contenido de páginas |
| C13 | La RAM de los espacios con motor en proceso aparte no se mide: el panel y `status.memory` dicen «no disponible» | 056, riesgos | `memory` atribuye el árbol del ejecutor a su espacio y al total |
| C14 | Con el paquete completo de Chromium, `nautaz engines` sigue sin funcionar, así que no puede añadir otros motores | 056 | Decidir si el paquete completo admite motores adicionales |
| C15 | Los ejecutores solo existen en Unix; en Windows dan `ENGINE_PLATFORM_UNSUPPORTED` | 056, M16 | Canal privado heredado en Windows, o confirmar el límite |
| C16 | Si el proceso del motor muere, la ventana dice «El renderer falló», y los mensajes de Cucumber (`--messages`) no llevan el motor | 056, M07 y M15 | Texto propio para el motor terminado y motor en el `meta` de los mensajes |
| C17 | Un espacio de otro motor no admite `evidence`: no hay informe portátil de una suite en ese motor, solo JSON, JUnit y CTRF | 056, M07 | Evidencia mínima (pasos y capturas) en el host, igual para todos los motores |
| C18 | **Corregido (2026-12-27).** Una vez, con tres suites a la vez, Nautaz no terminó en 15 s tras `shutdown` en `e2e_s2_profiles.py`. No se repitió en 560 cierres con hasta 14 procesos a la vez | 056 | Causa identificada, o 0 de 1000 cierres con la misma carga |
| C19 | **Corregido (2026-12-27), falta confirmarlo con el tiempo.** La ventana se cerró una vez con SIGSEGV: Chromium recorre la pila al tomar una muestra y leyó más allá de la pila de una tarea cooperativa (016). Ahora cada pila deja 128 KiB libres por encima | 016, visto en la 056 | Ningún SIGSEGV en `TraceStackFramePointers` en las pruebas de ventana de la serie |
| C20 | **Corregido (2026-12-27).** En `e2e_s3_library_ui.py`, con otras suites a la vez, `capabilities` tardó dos veces 2,03 s mientras corría un proyecto (N08 exige menos de 1 s). No se repitió con carga ni por separado (0,36–0,66 s). Un valor tan fijo apunta a un plazo de 2 s de alguna orden anterior de la cola | 057 | Orden identificada, y N08 en verde dentro de la batería |
| C21 | La actualización de la 059 no se ha probado con un AppImage real (se usó un ejecutable que hace su papel) ni con el diálogo real de `pkexec`. 2026-12-28: la ventana actualiza el `.deb` con el `pkexec` real en una máquina virtual de Ubuntu 24.04 y 22.04 (`e2e_s3_deb_vm055.py`), pero una regla de polkit sustituye a la contraseña; falta ver el diálogo | 059 | Con los paquetes del CI: un AppImage se actualiza en su sitio y vuelve atrás, y el `.deb` se actualiza desde la ventana en un escritorio limpio |
| C22 | En Windows y macOS, Nautaz solo busca la versión nueva y abre la página de descarga | 059 | Decidir si se instala desde la ventana (instalador al cerrar, intercambio de la app); requiere equipos reales (034) |
| C23 | Con carga, Chromium descarta a veces la navegación de un clic que empieza unos 30 ms después de una descarga cancelada: la página recibe el clic (evento de confianza, sin `preventDefault`), pero no se hace la petición. Hace fallar `e2e_s2_files.py` al ejecutarlo varias veces a la vez; por separado pasa | 058, al medir C4 | Causa confirmada en Chromium y decisión: esperar a que termine la navegación cancelada o documentar el límite |
| C24 | En `serve`, `capabilities` y `nautaz doctor` esperan a que termine la orden en curso; con una espera de más de 20 s, el cliente agota su plazo. En la ventana está corregido (C20) | 058, al corregir C20 | `capabilities` contesta en `serve` durante un `wait` largo, o el límite queda documentado |
| C25 | En macOS, `SOCKET_BUSY` todavía puede aparecer un momento al reabrir Nautaz: `shutdown` no cierra un socket que escucha si un proceso hijo a medio arrancar conserva la copia. En Linux está corregido (C1) | CI de la 0.11.0 (2026-12-28) | Decidir si se reintenta el enlace en macOS; requiere equipo real (034) |
| C26 | **Corregido (2026-12-28).** Con un perfil temporal y el disco ocupado, `serve` terminaba al cumplirse el límite de C18 sin borrar su socket: el arranque siguiente daba `SOCKET_STALE`. Está en la 0.11.0. Ahora el socket se borra en cuanto deja de atender, antes del cierre de CEF, como en la ventana. Con el disco saturado: de 8 de 14 cierres con el socket olvidado a 0 de 20 | Validación de la 055 con una compilación a la vez | El socket no existe cuando empieza el cierre del motor (prueba del bucle del servicio) y los cierres con el disco saturado no lo dejan |

## Correcciones de la 0.11.0 (2026-12-27, Linux)

Medidas en el mismo equipo, con el binario de depuración anterior y el corregido.

### C4 — Clics perdidos y foco vacío

**Causas**, las tres por suponer que «enviado» es «recibido»:

1. Chromium descarta sin avisar la entrada que llega antes del primer fotograma de un documento.
2. Al cambiar de página pasa lo mismo hasta que se pinta la nueva: con una página ya cargada, la entrada todavía va dirigida a la anterior.
3. La sonda que lee el foco va por otro canal que la entrada y puede adelantarla: `focus.after` salía vacío aunque el clic llegara.

**Corrección.** La entrada espera al primer fotograma del documento (2 s como máximo). `click` espera además a que la página confirme que lo recibió, con un oyente nativo en el renderer que la página no puede quitar ni falsear, y entonces lee el foco. Si la página cambia antes de enviar nada, el objetivo se resuelve otra vez. Nunca se envía dos veces. Sin confirmación en 2 s, el error es `INPUT_NOT_RECEIVED` con `effectsMayHaveApplied:true`. Sin esperas fijas ni opciones de Chromium que quiten su protección. `click` devuelve el campo nuevo `received`.

| Medida | Antes | Después |
| --- | --- | --- |
| `focus.after` vacío, 6 procesos × 100 clics por ref | 21 de 600 | 0 de 600 |
| `press Tab` con el foco equivocado, 6 × 100 | 39 de 600 | 0 de 600 |
| Primer clic perdido en un proceso nuevo, 9 a la vez | 86 de 90 | 0 de 180 |
| Clic perdido al cambiar de página, 4 × 250 | 45 de 1000 | 0 de 2000 |
| `e2e_s2_dialogs.py`, 9 a la vez | 24 de 27 en verde | 108 de 108 en verde |
| Latencia del clic por ref con esa carga, p50 / p95 | 14,4 / 23,7 ms | 14,9 / 27,7 ms |
| Latencia del clic con un solo proceso, p50 / p95 | 14,8 / 22,9 ms | 16,3 / 23,1 ms |
| Clic nada más cargar la página, p50 / p95 | 23 / 38 ms | 31 / 53 ms |

El primer clic de un proceso recién arrancado tarda ahora unos 290 ms, lo que Chromium tarda en pintar por primera vez; antes contestaba en 12 ms y se perdía.

### C1 — Pruebas inestables de bloqueos y sockets

**Causa.** Un bloqueo de archivo pertenece al archivo abierto, no al descriptor. Un proceso hijo entre `fork` y `exec` tiene copia de todos los descriptores, así que cerrar el propio no libera ni el bloqueo ni un socket que escucha. Es un defecto del producto, no solo de las pruebas: abrir un perfil o la ventana mientras otro hilo lanza un proceso (`ffmpeg`, un motor) podía dar `PROFILE_BUSY` o `SOCKET_BUSY` sin que nadie los usara.

**Corrección.** `file_lock.rs` libera el bloqueo de forma explícita, para todas las copias, en los perfiles y en los perfiles de QA; el socket se cierra con `shutdown`. Dos pruebas detienen un hijo justo entre `fork` y `exec` y fallaban siempre antes. Resultado: de 5 fallos en 100 ejecuciones a **0 en 200**.

**Ampliado (2026-12-28).** El CI de la 0.11.0 falló una vez por la misma causa en la comprobación de salud de los motores. El bloqueo se libera ahora de forma explícita también en la carpeta de motores (`store::Lock`), en esa comprobación y en las descargas de la actualización. Una copia del descriptor lo reproduce siempre en las pruebas, que fallan sin el arreglo.

### C6 — Pausas y revocaciones entre arranques

Se guardan en `<config>/agent-stops.json` (0600, escritura atómica, con bloqueo entre procesos, 64 agentes como máximo y conservando los campos desconocidos), en la ventana y en `serve`.

- Tras reiniciar se aplican a **todas las sesiones de ese agente** (canal y nombre de cliente; sin nombre, solo a su id), porque un agente que se vuelve a abrir trae otro id. Duran hasta que la persona pulsa «Reanudar» o ejecuta `connections resume`, también las revocaciones. El agente aparece en la lista antes de volver a conectarse. Dentro de una misma ejecución nada cambia: una revocación afecta a esa sesión.
- **Archivo dañado:** no se sabe a quién se detuvo, así que Nautaz arranca y todo cliente identificado empieza en pausa (puede leer) hasta que la persona lo reanude. El archivo se conserva como `agent-stops.json.damaged`. Para quitar esa pausa general se borra `agent-stops.json`.
- Si no se puede guardar, la pausa se aplica igual, la respuesta dice `saved:false` y el botón de reinicio avisa de que se perderá.
- **Qué protege y qué no.** Detiene a un agente que dice quién es, también tras reiniciar el equipo. No es una barrera contra un programa que cambie su nombre, se conecte sin identificarse o pueda ejecutar `nautaz cli`: el nombre sigue sin dar ni quitar autoridad (042-B) y los leases son la única autorización.
- Dos Nautaz abiertos a la vez no pierden los cambios del otro, pero cada uno los lee al arrancar. Con dos sesiones del mismo agente, detener una detiene ambas después de reiniciar.

### C18 — Cierre que no terminaba

**Causa.** `cef::shutdown()` espera sin límite a que terminen las escrituras en disco pendientes de Chromium. Con el disco saturado, los hilos quedan en `rq_qos_wait` y `jbd2_log_wait_commit`: se midieron cierres de hasta 20,55 s.

**Corrección.** Con un perfil temporal esas escrituras no sirven, porque su carpeta se borra justo después: `serve` y `--service` esperan 3 s, borran la carpeta y terminan. Con la misma carga (9 procesos a la vez y el disco saturado, 54 cierres), el máximo baja de 13,42 a 5,35 s; sin carga de disco, 0,2 s. Lo que queda por encima de los 3 s es el propio borrado, que también usa el disco.

**Límite.** Con un perfil persistente, y en la ventana, se sigue esperando: cortar podría perder sesiones del usuario. Queda el aviso en el registro a los 5, 20 y 60 s.

### C20 — `capabilities` en 2 s

**Causa.** La ventana ejecuta las órdenes de una en una, y `capabilities` esperaba en la cola. La orden de delante era el `expect` de la suite que falla a propósito: reintenta su aserción durante los 2 s de su plazo (de 2004 a 2036 ms en las 13 ejecuciones registradas) y después da `EXPECT_FAILED`. La prueba no lo veía casi nunca porque otra consulta suya solía llegar antes y esperaba en su lugar. Con una espera más larga era peor: durante un `wait` de 25 s, `capabilities` agotaba los 20 s del cliente.

**Corrección.** En la ventana, `capabilities` por el socket ya no entra en la cola. Si una orden ocupa el motor, se contesta con la última lectura hecha con el motor libre, que se renueva después de cada orden que pueda cambiarla (el uso de disco puede tener algo más de 1 s). Un cliente revocado sigue sin respuesta. `e2e_s3_desktop_socket.py` lo comprueba durante un `wait` largo: de 20,32 s con error a 0,04 s. N08 pasa dentro de la batería, con 33 ms como máximo, y con 21 ejecuciones seguidas del proyecto y otras suites a la vez, con 39 ms (antes, 2021 ms).

**Otro defecto encontrado al buscarla.** Si la página cambiaba mientras se ejecutaba una sonda, el documento que debía contestar ya no existía y se esperaba el plazo completo: 2 s en `click` y 10 s en `find`, con las demás órdenes en cola. Ahora la sonda termina 250 ms después de que su documento se sustituya, con `PROBE_FAILED` («the page navigated»). En 840 órdenes enviadas justo después de navegar, el máximo pasa de 10 029 ms a 530 ms.

**Límite.** `serve` sigue atendiendo las órdenes de una en una: durante un `wait` largo solo contesta a `cancel`.

## TDD

Casos que deben fallar primero:

1. C1: una prueba que reproduzca la causa de forma determinista.
2. C3: cada comando con un host sin motor, y la misma respuesta con un motor doble; ningún valor secreto en la salida.

C2 se valida en GitHub Actions.

## Evidencia esperada

- Registro de las 200 ejecuciones de C1.
- Resultados de los E2E de ventana y enlace a la ejecución de GitHub Actions con Windows y macOS en verde.
- `cargo test --locked` y los E2E de las specs de la serie en verde.

## Dependencias y riesgos

- C2 necesita subir la rama y lanzar `release-linux.yml` con `workflow_dispatch` sobre `develop`, que valida sin publicar. Requiere permiso del usuario para el commit y la subida. La prueba en equipos reales corresponde a la [034](backlog/034-windows-y-macos-ejecucion-y-firma.md).
- Si un pendiente resulta ser un fallo de seguridad o de pérdida de datos, se corrige en cuanto se detecta y no espera a esta spec.
