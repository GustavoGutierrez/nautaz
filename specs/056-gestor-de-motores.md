# 056 — Gestor de motores: contrato, catálogo e instalación

> **Estado:** in-progress — 2026-12-27 — orden aprobado por el usuario; hechas en Linux las fases 1 y 6 (enrutador, capacidades, trazabilidad y contrato del ejecutor con un ejecutor de prueba) y la parte de las fases 2 y 5 que necesita la 055: descriptor, registro, instalación desde archivo con claves de prueba y «Motores web» en la ventana. D1 y D6 decididas; D2–D5 abiertas. La [059](059-actualizacion-con-aprobacion.md) añade la clave de release y la descarga del Chromium de la versión en uso; falta publicarlo en CI. 2026-12-28 — Firefox es el segundo motor instalable, el primero en un proceso propio ([047](047-firefox-webkit.md#fase-2-de-firefox-instalación-y-publicación-2026-12-28-linux-x86_64)); D4 decidida. El mismo día, el `.deb` pasa a gestionar motores como la copia ligera ([055](055-instalador-ligero-y-motor-separado.md#evidencia-del-deb-ligero-2026-12-28)): cada usuario los instala en su carpeta y como root se rechaza (`ENGINE_AS_ITS_USER`). **Firefox como segundo motor publicado en la 0.12.0 (2026-12-28).**

> **Principio (decisión del usuario, 2026-12-27):** los cuatro motores son opcionales y Nautaz se inicia sin ninguno ([057](057-nautaz-sin-motor.md)). Chromium es el recomendado, nunca una dependencia obligatoria del núcleo.

## Problema y resultado esperado

Nautaz solo conoce un motor, CEF, enlazado dentro del binario. No hay forma de instalar otro, elegirlo ni saber qué admite, y un cliente no puede pedir uno concreto.

Resultado: una persona o un servidor instala un motor con una orden explícita, lo verifica, lo elige por defecto o por espacio, lo actualiza y lo borra. Cada espacio dice qué motor usa, y lo que un motor no admite falla con un error claro. El primer motor gestionado es el propio Chromium, para probar todo el camino con un motor que ya funciona antes de añadir Firefox, WebKit o Servo.

## Reparto entre specs

| Spec | Se ocupa de |
| --- | --- |
| **056** (esta) | Identidad, selección, capacidades, catálogo, descarga, instalación y contrato del ejecutor |
| [055](055-instalador-ligero-y-motor-separado.md) | Sacar CEF del instalador y arrancar desde un paquete de motor |
| [047](047-firefox-webkit.md) | Adaptadores de Firefox, WebKit y Servo, matriz de motores y `engines lock` |
| [057](057-nautaz-sin-motor.md) | Lo que Nautaz ofrece sin motor: agentes, proyectos e informes |
| Posterior | Mosaico interactivo con otros motores |

## Revisión del documento de origen

**Lo que aporta y se conserva aquí:** precedencia de selección, motor fijo por espacio, ningún cambio silencioso a Chromium, transacción de instalación, almacenamiento por build, instalación nunca disponible por MCP, errores con recuperación y escenarios de prueba. Los detalles de cada motor y de CI pasan a la 047.

**Lo que falta o choca con el código (0.10.0, `0797dd4`):**

| # | Hallazgo | Evidencia | Cómo se resuelve |
| --- | --- | --- | --- |
| G1 | El instalador no pesa menos: mantiene Chromium integrado y excluye retirarlo | §1, «No alcance» | Chromium pasa a ser también un paquete; la 055 publica la variante ligera (D1) |
| G2 | «Resolver la gestión antes de inicializar CEF» no basta | El binario tiene `libcef.so` como `NEEDED`: sin ella no llega a `main` | La gestión vive en un ejecutable sin CEF (055, nivel 1) |
| G3 | Reutilizar las firmas de `nautaz-update` no cubre lo que pide el catálogo | `Manifest` rechaza campos desconocidos y no tiene caducidad, revisión ni revocación | Esquema propio `nautaz.engine-catalog/v1`; solo se reutilizan primitivas (M08) |
| G4 | No existe clave de producción ni canal firmado | Pendiente en la 048 (F46) | Bloquea la publicación, no el desarrollo con claves de prueba |
| G5 | El límite de espacios está dentro del motor CEF | `MAX_SPACES` se comprueba en `crates/nautaz-cef/src/engine.rs` | El límite global pasa al host (M05) |
| G6 | `capabilities.engine` ya existe con valor `"cef"` | `engine.rs`, `Command::Capabilities` | Se conserva; lo nuevo va en `engines[]` (M04) |
| G7 | Faltan reglas para funciones con datos sensibles | `login`, `cookies import`, `state load` y los perfiles de QA dependen de CEF | Denegadas en motores nuevos hasta certificarlas (M06) |
| G8 | No hay matriz comando × motor | El protocolo tiene más de 70 comandos; §5 lista una docena | Tabla generada y comprobada en pruebas (M04) |
| G9 | Las referencias visuales no guardan el motor | `BaselineMeta` guarda tamaño, DPR, modo, `userAgent` y URL | Motor en los metadatos y rechazo si no coincide (M07) |
| G10 | Los ejemplos de CI usan opciones inexistentes | No hay `--parallel` ni `--report junit`; hay `--junit FILE` y `concurrency` en `--project` | La matriz se diseñará sobre `nautaz.project/v1` |
| G11 | No trata el sandbox de cada motor en Linux | La 004 y la guía de release documentan la restricción de AppArmor en Ubuntu 24.04 | Comprobación en `verify` y requisito visible (M11) |
| G12 | Sin plazo para parches de seguridad de los motores | §6.3 deja la consulta en manual, sin compromiso de publicación | Política en D5 y aviso local (M12) |
| G13 | Formato de spec incompleto | ID 050 ya usado, sin banner, requisitos con ID, casos TDD ni riesgos | Esta spec |
| G14 | Alcance de siete entregas en un documento | §8 | Se divide en 055, 056, 047 y posteriores |

## Alcance / no alcance

**Alcance:** contrato de motores en el protocolo, enrutado por espacio, preferencias, catálogo firmado, gestor de descargas e instalación, CLI `nautaz engines`, lectura por MCP, sección «Motores web» de Ajustes y paquete de Chromium como primer cliente real. Linux x86_64 primero.

**No alcance:** implementar Firefox, WebKit o Servo; dibujar otros motores en la ventana; extensiones de terceros o motores por URL libre; usar navegadores instalados en el sistema; migrar perfiles entre motores; Windows y macOS hasta tener evidencia en máquinas reales (034).

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| M01 | Identidad y selección | `space.create` acepta `engine` y `engineBuild` opcionales. Precedencia: petición > opción de ejecución > `serve --engine` > `NAUTAZ_ENGINE` > preferencia del modo > Chromium, si está instalado. Sin preferencia ni Chromium, `ENGINE_NOT_INSTALLED` (ningún motor) o `ENGINE_NOT_SELECTED` (hay otros: los enumera). La respuesta indica `engine` y `engineSource` |
| M02 | Motor fijo por espacio | Un espacio conserva motor y build hasta cerrarse. Pedir otro da `ENGINE_MISMATCH`, también con `reuse:true`. Una actualización no afecta a espacios abiertos |
| M03 | Sin sustitución silenciosa | Motor desconocido, ausente, revocado o incompatible: error tipado, sin crear espacio, sin red y sin actuar en Chromium |
| M04 | Capacidades | `capabilities.engines[]` informa por motor `verified`, `unsupported` o `unknown` por comando. Todo comando del protocolo tiene entrada: añadir uno sin clasificarlo hace fallar las pruebas. Un comando no admitido da `ENGINE_CAPABILITY_UNSUPPORTED` antes de actuar. Las respuestas actuales de Chromium no cambian |
| M05 | Enrutado en el host | `EngineRouter` implementa `BrowserEngine`, admite de cero a varios motores y delega por espacio. Leases, cesión, pausa, redacción, cuotas y límite global de espacios se aplican antes de delegar, igual para todos los motores |
| M06 | Datos sensibles | `login`, `fill` con credencial, `cookies import`, `state load` y perfiles de QA se rechazan en cualquier motor sin aislamiento y redacción certificados. Lo escrito en campos sensibles no aparece en registros del ejecutor |
| M07 | Trazabilidad | `status`, evidencia, informe, CTRF y JUnit incluyen motor, versión y build. Una referencia visual de otro motor da un error propio; las antiguas sin motor se tratan como Chromium |
| M08 | Catálogo firmado | `nautaz.engine-catalog/v1` con revisión monótona, caducidad, revocaciones y componentes con origen, tamaño y sha256. La firma se verifica sobre los bytes exactos antes de interpretar el contenido. Un catálogo antiguo no sustituye a uno más nuevo |
| M09 | Instalación transaccional | Resolver, descargar, verificar, extraer, probar y activar. Un fallo o corte en cualquier fase conserva la versión activa y no deja builds parciales seleccionables. Dos peticiones iguales comparten un trabajo |
| M10 | Descarga robusta | Solo HTTPS y orígenes del catálogo, también tras redirecciones. Pausa, reanudación y cancelación; proxy y certificados del sistema. Espacio insuficiente se detecta antes de descargar |
| M11 | Comprobación de salud | Antes de activar, el motor abre una página local con perfil desechable, encuentra un elemento, hace clic, captura y cierra sin procesos huérfanos. Si falta sandbox o una biblioteca, indica cuál. Nunca se prueba ni ejecuta sin sandbox |
| M12 | Mantenimiento | `verify`, `repair`, `update`, `rollback` y `remove`. No se borra un motor en uso. Borrar el predeterminado pide un sustituto o confirmar que queda sin elegir. Chromium se borra como cualquier otro, aunque sea el último. Los perfiles se conservan. Un build revocado no arranca y uno superado por un parche de seguridad se avisa |
| M13 | CLI local y servidor | `nautaz engines` funciona sin CEF, `DISPLAY` ni D-Bus, con salida JSON y progreso por stderr. Admite instalación desde archivo, sin red. Sin terminal exige `--yes` y no pregunta |
| M14 | Autorización | Solo la CLI local, la ventana o un paso explícito de CI instalan, cambian o borran motores. El socket y MCP solo consultan; MCP puede devolver el comando sugerido |
| M15 | Ventana | Ajustes › «Motores web» con estado, versión, tamaño, progreso y acciones; el trabajo no bloquea la interfaz. ES/EN, teclado, nombres accesibles y ambos temas |
| M16 | Contrato del ejecutor | IPC local privado con versión, límite de mensaje, plazos y cancelación. Un ejecutor caído interrumpe solo su espacio y no repite acciones. Se valida con un ejecutor de prueba; la 047 lo usa con motores reales |
| M17 | Núcleo sin Chromium | `nautaz-protocol`, `nautaz-runtime`, `nautaz-interfaces`, `nautaz-engines`, `nautaz-desktop` y el ejecutable base no dependen de `nautaz-cef` ni enlazan `libcef`. Compilan, pasan sus pruebas y arrancan sin CEF en el sistema. Un servicio con otro motor certificado funciona sin haber instalado nunca Chromium |
| M18 | Chromium recomendado | La CLI, la ventana y la documentación lo sugieren primero con la marca «Recomendado» y el motivo: mayor cobertura de funciones. Nunca se instala, preselecciona para descargar ni sustituye a otro motor sin una orden |

## Diseño

### Crates

`nautaz-protocol`: `engines.rs` puro (identidad, selección, capacidades y errores). `nautaz-engines`, nuevo: registro, catálogo, descarga, instalación y cliente de ejecutores; único crate con acceso a red para esta función, sin CEF ni UI. `nautaz-update` conserva su regla de no abrir conexiones; sus primitivas de firma y hash se reutilizan. `nautaz-runtime`: `EngineRouter`, que recibe los motores por inyección. `tests/architecture.rs` fija estas reglas.

### Dos formas de motor

`embedded` (CEF, en el proceso que lo carga) y `worker` (proceso auxiliar). Chromium empieza como `embedded`: el ejecutable de su paquete reúne el núcleo y CEF, y convive con motores `worker` en el mismo servicio. La dependencia va siempre del paquete de Chromium hacia el núcleo, nunca al revés (M17).

### Preferencias

Por usuario, en el directorio de configuración, con escritura atómica. Se conservan los campos de versiones posteriores y las instalaciones existentes, que ya tienen Chromium, empiezan con `chromium` en ambos modos; una instalación ligera nueva empieza sin motor elegido. Una configuración corrupta se informa y se repara eligiendo un motor válido; no se sustituye en silencio.

```json
{
  "schemaVersion": 1,
  "defaults": { "headless": "firefox", "desktop": "chromium" },
  "downloads": { "maxConcurrent": 2, "checkUpdates": "manual", "offline": false },
  "channels": { "firefox": "stable", "webkit": "stable", "servo": "experimental" }
}
```

Cambiar el predeterminado solo afecta a espacios futuros. Si una opción del servicio tiene prioridad, la interfaz lo muestra.

### Selección al crear un espacio

```json
{ "name": "Checkout Firefox", "engine": "firefox",
  "requiredCapabilities": ["navigate", "click", "fill", "screenshot.viewport"] }
```

```json
{ "space": "sp_42", "engine": "firefox", "engineSource": "request",
  "engineInfo": { "family": "gecko", "backend": "webdriver-bidi", "mode": "headless",
                  "buildId": "example-build-42" } }
```

`requiredCapabilities` se comprueba antes de crear el espacio. `engineInfo` añade versión real, plataforma, variante y capacidades negociadas.

### Contrato del ejecutor

- **Arranque:** desde una ruta registrada y verificada, sin *shell* y con entorno mínimo; un proceso por espacio al principio.
- **Saludo `hello`:** versión de protocolo, build, motor, variante, modos y capacidades. Se activa solo la intersección entre lo certificado en el catálogo y lo declarado.
- **Mensajes:** JSON delimitado por longitud con `requestId`, `spaceId`, generación y plazo. Las respuestas de otra generación se descartan. Las capturas grandes van por canal binario acotado o archivo temporal del host.
- **Fallo:** cancelar, esperar el plazo de gracia y cerrar el árbol de procesos. El espacio queda interrumpido y conserva su evidencia.
- **Perfiles:** separados por motor, variante y espacio. Nunca se abre el perfil personal de un navegador instalado.

### Catálogo `nautaz.engine-catalog/v1`

El cliente lleva una raíz de confianza y la dirección del catálogo. Cada artefacto es independiente por motor, variante, sistema, arquitectura y ABI.

| Metadatos | Uso |
| --- | --- |
| `schemaVersion`, `revision`, `issuedAt`, `expiresAt`, `keyId` | Frescura, emisor y protección contra retrocesos |
| `engine`, `variant`, `channel`, `buildId`, `engineVersion`, `workerVersion` | Distinguir el paquete de la versión del navegador |
| `os`, `arch`, `abi`, `minOs`, `hostRequirements` | Filtrar plataforma, bibliotecas y pantalla |
| `nautazMin`, `nautazMaxExclusive`, `ipcMajor`, `ipcMinor` | Compatibilidad antes de descargar y tras actualizar |
| `components[]` | Origen HTTPS, tamaño, sha256, formato, tamaño expandido, destino relativo, licencia y proveedor |
| `entrypoint`, `modes`, `capabilities`, `evidenceId` | Ejecutable, modos certificados y su evidencia |
| `revokedBuilds`, `minSafeRevision` | Impedir instalar, arrancar o revertir a builds bloqueados |

Se prevén rotación de claves autorizada por la raíz vigente y revocación. Sin conexión, los motores verificados siguen disponibles salvo revocación conocida.

### Instalación

1. **Resolver:** paquete exacto, espacio temporal máximo y bloqueo por motor.
2. **Descargar:** hasta tres reintentos con espera creciente y aleatoria, respetando `Retry-After`. Una firma inválida no se reintenta.
3. **Reanudar:** se guardan build, hash, bytes confirmados y `ETag` fuerte. Solo se acepta un 206 con el rango exacto; ante 200, otro `ETag` o rango incoherente, se empieza de nuevo.
4. **Verificar:** tamaño y sha256 completos de cada componente.
5. **Extraer:** en un área privada del mismo volumen, con límites de archivos y tamaño, y sin ejecutar scripts del paquete.
6. **Probar:** M11, desde el área temporal.
7. **Activar:** mover a la carpeta del build y sustituir el registro de forma atómica.
8. **Recuperar:** tras un corte, reconciliar diario, registro y archivos bajo bloqueo.

Estados visibles: en cola, descargando, en pausa, verificando, extrayendo, probando, activando, instalado, cancelado y error. Se puede cancelar en cualquier fase anterior a la activación: cancelar borra los temporales y pausar los conserva. El estado del trabajo se muestra aparte del estado del motor.

### Almacenamiento

Directorios del usuario de cada plataforma (XDG, `%LOCALAPPDATA%`, Application Support y Caches). `NAUTAZ_ENGINES_DIR` los cambia, con validación de propietario y permisos. Una instalación del sistema (`.deb`) es de solo lectura para el usuario.

| Ruta lógica | Contenido |
| --- | --- |
| `data/engines/registry.json` | Builds activos y anteriores, recibos y verificación |
| `data/engines/{engine}/{target}/{buildId}/` | Descriptor firmado: qué componentes forman el build |
| `data/engines/components/{role}-{contenido}/` | Archivos inmutables de un componente, una sola vez aunque lo usen varios builds |
| `data/engines/.staging/{jobId}/` | Extracción temporal |
| `cache/engine-downloads/{sha256}/` | Descargas parciales y verificadas |
| `data/profiles/{engine}/{variant}/{profileId}/` | Datos del usuario, separados de los binarios |

`repair` reinstala desde el área temporal y nunca modifica un build en uso. `rollback` solo admite builds compatibles y no revocados, sin retroceder el catálogo; si el perfil cambió de formato, usa uno nuevo o una copia compatible confirmada.

### CLI

```bash
nautaz engines list
nautaz engines catalog --refresh
nautaz engines install servo              # avisa de que es experimental
nautaz engines install chromium firefox webkit
nautaz engines install --from <descriptor firmado>   # sin red; los archivos, junto a él
nautaz engines jobs | pause ID | resume ID | cancel ID
nautaz engines verify | repair | update | rollback | remove firefox
nautaz engines default servo              # todos los modos que admite
nautaz engines default firefox --mode headless
nautaz serve --headless --engine firefox
nautaz cli space.create '{"name":"QA-WebKit","engine":"webkit"}'
```

`install` admite varios motores: cada uno es una instalación independiente, el fallo de uno no deshace los demás, y la salida informa del resultado de cada uno con código distinto de cero si alguno falla. Instalar no cambia el predeterminado. `default` sin `--mode` se aplica a los modos certificados del motor e indica cuáles no cambia: un motor solo headless no pasa a ser el de la ventana.

Pedir un motor por su nombre basta para usar su canal por defecto; el de Servo es experimental.

`install` espera al resultado final. `--background` exige un gestor activo y devuelve `jobId`. `serve --engine` fija la preferencia del proceso, sin impedir espacios de otros motores.

### Errores

| Código | Recuperación |
| --- | --- |
| `ENGINE_NOT_INSTALLED` | Incluye `suggestedCommand`: el motor pedido o, si no se pidió ninguno, Chromium como recomendado |
| `ENGINE_NOT_SELECTED` | Enumerar los motores instalados y cómo elegir uno |
| `ENGINE_UNKNOWN`, `ENGINE_PLATFORM_UNSUPPORTED` | Mostrar combinaciones válidas |
| `ENGINE_MODE_UNSUPPORTED`, `ENGINE_CAPABILITY_UNSUPPORTED` | Nombrar el modo o la función que falta, antes de actuar |
| `ENGINE_DISK_FULL`, `ENGINE_DOWNLOAD_INTERRUPTED` | Liberar espacio o reanudar |
| `ENGINE_SIGNATURE_INVALID`, `ENGINE_HASH_MISMATCH`, `ENGINE_REVOKED` | Bloquear y conservar la versión sana permitida |
| `ENGINE_DEPENDENCY_MISSING`, `ENGINE_IPC_INCOMPATIBLE` | Requisito exacto o versión compatible |
| `ENGINE_IN_USE`, `ENGINE_MISMATCH` | Cerrar los espacios o crear otro |
| `ENGINE_HEALTHCHECK_FAILED`, `ENGINE_WORKER_EXITED` | Fase y diagnóstico redactado, sin repetir acciones |

### Ventana: Ajustes › «Motores web»

- **Cabecera:** predeterminado para pruebas y servidor, predeterminado para ventana, buscar actualizaciones y descargas. Una opción deshabilitada explica por qué.
- **Orden:** Chromium primero, con la marca «Recomendado».
- **Fila por motor:** versión instalada y disponible, plataforma, modos, tamaño de descarga y en disco, estado y acción principal. WebKit avisa de que Safari se valida aparte; Servo aparece como «Experimental». Sin paquete compatible, «Ver requisitos» sustituye a «Instalar».
- **Antes de instalar:** componentes, origen, versión, tamaño, espacio libre y dependencias. «Usar para pruebas al terminar» empieza desmarcado.
- **Durante:** fase, bytes, porcentaje si se conoce el total, pausar, continuar, cancelar y reintentar. Se puede cerrar Ajustes; si se cierra Nautaz, se ofrece reanudar.
- **Al terminar:** «Probar motor» abre un espacio efímero con una página local, sin tocar los espacios abiertos.
- **Nuevo espacio:** elegir un motor ausente abre la instalación y conserva los parámetros; después se ofrece «Crear espacio». Si el motor solo funciona sin ventana, se ofrece «Ejecutar sin ventana».
- **Cambiar de motor:** «Abrir en otro espacio» con la URL confirmada, sin copiar cookies, credenciales, historial ni POST.
- **Accesibilidad:** se anuncian los cambios de fase, no cada porcentaje, y el foco se conserva al actualizar filas.

### Compatibilidad

Con Chromium instalado, los clientes que no envían `engine` obtienen el mismo comportamiento y las mismas respuestas que hoy. Los campos nuevos son opcionales. El catálogo MCP tiene un tope de 15 360 B en las pruebas (subió de 15 000 B con la 053) y no puede crecer sin recortar o decidir otro (D6).

## Decisiones abiertas

| ID | Decisión | Propuesta |
| --- | --- | --- |
| D1 | Chromium en los instaladores | **Decidida:** nunca obligatorio. La variante ligera no lo incluye. La completa es la base más el paquete de Chromium preinstalado, para usarlo sin red, y permite borrarlo |
| D2 | Nombre del comando | `nautaz engines`, en plural |
| D3 | Alojamiento | GitHub Releases con etiquetas por build; el catálogo, en nautaz.dev |
| D4 | Redistribución de Firefox y WebKit | **Decidida para Firefox (2026-12-28):** no se aloja; se descarga de Mozilla, sin modificar, con hash fijado y cubierto por nuestra firma. WebKit, abierta |
| D5 | Parches de seguridad | Definir plazo de publicación por motor antes de ofrecerlo como estable. Sin mantenimiento asignado, queda «experimental» |
| D6 | Presupuesto MCP | **Decidida:** solo `engine` en `workspace create`, compensado recortando descripciones. `inspect capabilities` ya devuelve `engines[]` |

## Fases

1. **Contrato y enrutado:** `engines.rs`, `EngineRouter`, límite global de espacios y capacidades, con motores dobles y Chromium embebido (M01–M07).
2. **Gestor local:** catálogo, instalación desde archivo y CLI con claves de prueba (M08, M09, M11–M14).
3. **Descarga por red** contra un servidor local de pruebas (M10). La publicación real espera a la 048.
4. **Paquete de Chromium** junto con la fase 1 de la 055: primera instalación real de principio a fin.
5. **Ventana:** «Motores web» y elección de motor al crear un espacio (M15).
6. **Ejecutor de prueba y contrato IPC** (M16), que habilita la 047.

## TDD

Casos que deben fallar primero:

1. Tabla de precedencia completa, conflicto con `reuse` y preferencia corrupta (M01–M03).
2. Cada comando del protocolo tiene clasificación por motor (M04).
3. El enrutador no entrega un comando a otro motor; el límite de espacios suma todos los motores; lease, pausa y cesión se comprueban antes (M05).
4. Comandos sensibles denegados en un motor sin certificar (M06).
5. Referencia visual de otro motor y referencia antigua sin motor (M07).
6. Catálogo con firma ajena, bytes alterados, caducado, revisión anterior, build revocado o campo desconocido (M08).
7. Extracción con rutas absolutas, `..`, enlaces externos, archivos especiales o tamaño excesivo (M09).
8. Corte en cada fase y recuperación, incluido justo antes y después de activar (M09).
9. Respuestas 200/206, `ETag` distinto, rango incoherente y redirección a un origen no previsto (M10).
10. Borrado con motor en uso, del predeterminado y del último motor (Chromium incluido), y reversión a un build revocado (M12).
11. Peticiones de instalación por MCP o socket rechazadas sin efecto (M14).
12. `install` con varios motores y fallo parcial; `default` sin `--mode` con un motor solo headless.
13. Sin preferencia: con Chromium, sin ningún motor y solo con otro motor (M01, M18).
14. `tests/architecture.rs`: ningún crate del núcleo ni la ventana llega a `nautaz-cef`, ni de forma transitiva (M17).
15. IPC: versión incompatible, mensaje excesivo, respuesta tardía y proceso caído (M16).

## Evidencia esperada

- `cargo test --locked` y `tests/architecture.rs` en verde, en una máquina sin CEF.
- `ldd` y el inventario del paquete base sin rastro de `libcef`; ciclo completo con el ejecutor de prueba y Chromium nunca instalado.
- E2E nuevo sin pantalla contra un servidor HTTP local y claves desechables, con los escenarios de la tabla siguiente.
- Regresión de Chromium: `smoke.py`, `e2e_s2.py --headless`, `e2e_s2_mcp.py --headless`, `e2e_s3_expect.py` y `e2e_s3_supervision042b.py`.
- E2E de ventana con capturas ES/EN en ambos temas.

| ID | Escenario | Resultado exigido |
| --- | --- | --- |
| QA03 | Fijar un motor, reiniciar, pedir otro y luego omitirlo | El primer espacio usa el pedido y el siguiente el fijado |
| QA04 | Pedir por MCP un motor ausente | Error con solución, cero descargas, cero espacios y cero acciones en Chromium |
| QA05 | Pausar al 40 %, reiniciar y cambiar el `ETag` | Se reinicia ese componente; con `ETag` estable solo se descarga lo pendiente |
| QA06 | Alterar archivo, firma, ruta o índice | Rechazo antes de ejecutar; lo anterior sigue intacto |
| QA07 | Actualizar con un espacio activo y un paquete que falla | El espacio conserva su build y la versión anterior sigue activa |
| QA08 | Dos instalaciones simultáneas del mismo build | Un trabajo, una activación y el mismo resultado para ambas |
| QA10 | Borrar el predeterminado con espacios abiertos | Bloqueado hasta cerrarlos; después pide sustituto o confirmar que queda sin elegir. Se conservan los perfiles |
| QA13 | Plataforma sin paquete certificado | Se indica el motivo y no se ofrece un binario de otro destino |
| QA15 | Corte antes y después de sustituir el registro | Una única versión activa verificada y ninguna parcial seleccionable |

Los ID son los del documento de origen. QA01 queda en la 055; QA02, QA09, QA11, QA12 y QA14, que necesitan motores reales, en la 047.

## Evidencia parcial (2026-12-27, Linux)

**Hecho:** la instalación desde archivo con claves de prueba, en `crates/nautaz-engines`.

- **M08, solo la firma del paquete:** descriptor `nautaz.engine/v1` en un sobre ed25519 `nautaz.engine.signed/v1`, verificado antes de interpretarlo. Sus `components[]` son un `runtime` y un `adapter`, cada uno con `contentSha256`, archivo, lista de archivos y licencias. Una sola firma cubre los dos y fija la pareja. No hay catálogo, revisión, caducidad ni revocaciones.
- **M09, desde archivo:** verificar, extraer solo los componentes que faltan, probar la pareja y activar. Uno ya instalado se comprueba entero antes de reutilizarlo. Los cortes durante la extracción y durante la prueba conservan el build activo. `registry.json` se sustituye de forma atómica.
- **M12, en parte:** `verify`, `rollback` y `remove`; un motor en uso se detecta con un bloqueo del sistema, no por PID. Al borrar el último build del predeterminado, la preferencia se borra (`clearedDefaults`); `--yes` o la respuesta en el terminal es la confirmación. Al actualizar se conserva el build anterior. Un componente se borra con el último build que lo usa. `rollback` exige la misma versión de Nautaz y repite la prueba. Sin `repair` ni `update`: instalar de nuevo el mismo descriptor repone lo dañado.
- **CLI:** `list`, `install --from`, `rollback`, `verify`, `remove`, `default` y `path`, más `sign` para quien empaqueta.

- **M14:** instalar, cambiar y borrar solo desde la CLI local y la ventana. El socket y MCP no tienen ninguna orden para ello, tampoco con `source:"ui"`.
- **M15, sin red:** Ajustes › «Motores web», en la ventana sin motor y en la que corre sobre un motor instalado, con la misma carpeta y preferencias que la CLI. Muestra versión, compilación, tamaño, modos, estado, uso, predeterminados y versión anterior. Antes de instalar enseña las piezas, las que se reutilizan, el espacio y la clave que firma. Instala, comprueba, elige predeterminado, revierte y borra con confirmación. El trabajo va en un hilo aparte: la ventana respondió siempre en menos de 40 ms durante una instalación. En el paquete completo, Chromium figura como incluido.
- **M17:** el núcleo, la ventana y el ejecutable base no dependen de `nautaz-cef`. Falta la parte de otro motor certificado.
- **M18:** Chromium va primero, con «Recomendado» y el motivo. WebKit y Servo («Experimental») aparecen como no disponibles, sin acción. Firefox se instala desde la misma sección desde el 2026-12-28.

**Límites de la ventana:** no puede borrar el motor sobre el que corre: explica que hay que cerrar Nautaz y usar `nautaz engines remove`. La clave pública se elige en cada instalación y no se recuerda. Los cambios de fase se anuncian con el evento de salida de egui, pero la ventana no incluye AccessKit, así que un lector de pantalla aún no los recibe.

**Verificación:** 73 pruebas del crate, `e2e_s3_engines_ui.py` 54/0 con paquetes reales y `e2e_s3_engines055.py` 87/0/0; el detalle está en la [055](055-instalador-ligero-y-motor-separado.md).

**Segundo motor (2026-12-28).** Con Firefox, `install`, `verify`, `rollback`, `remove`, `default` y `path` funcionan con cualquier motor empaquetado. `install` admite varios: una pregunta, cada uno por su cuenta y salida 1 si alguno falla. `default` sin `--mode` se aplica a los modos del motor y devuelve los demás en `unchanged`. `ENGINE_NOT_INSTALLED` lleva `suggestedCommand` con el motor que falta. La descarga detecta una pieza instalada dañada y la pide otra vez.

## Evidencia: varios motores a la vez (2026-12-27, Linux)

**Cómo se compone.** El enrutador (`crates/nautaz-runtime/src/router.rs`) va entre el host y el motor del proceso. Chromium sigue dentro del proceso; cualquier otro motor corre en un proceso propio por espacio.

- **Con Chromium instalado**, la base se convierte en su adaptador, como en la 055, aunque el predeterminado sea otro motor: los espacios de Chromium lo necesitan en su proceso y a los demás les da igual quién los arranque. No se añade ningún proceso ni salto a Chromium.
- **Sin Chromium**, la base ejecuta el enrutador ella misma y nunca lo necesita (M17).
- Si Chromium está instalado pero roto y se eligió otro motor, Nautaz arranca y solo falla quien pida Chromium.

| Requisito | Estado |
| --- | --- |
| M01–M03 | Hechos. `requiredCapabilities` no se ha implementado: el rechazo antes de actuar cubre el caso |
| M04 | Hecho. `capabilities.engines[]` con `verified`, `unsupported` o `unknown` para los 73 comandos. `unknown` es lo que Nautaz sabe pedir y el ejecutor no declara |
| M05 | Hecho. El límite de 8 suma los espacios de todos los motores, los que abren o cierran y las ventanas emergentes |
| M06 | Hecho. Denegado salvo en Chromium. El ejecutor no recibe las variables del entorno, tampoco `NAUTAZ_SECRET_*` |
| M07 | Hecho en `status`, evidencia e informe de Chromium, JSON, JUnit, CTRF y ejecuciones de proyecto. Una referencia de otro motor da `EXPECT_BASELINE_ENGINE_MISMATCH` |
| M16 | Hecho con el ejecutor de prueba `nautaz-test-executor`, que solo aceptan las compilaciones de depuración |
| M17 | Hecho: servicio con otro motor y sin CEF en el proceso ni en el disco |

**Contrato del ejecutor** (`crates/nautaz-protocol/src/executor.rs`, `crates/nautaz-runtime/src/{executor,worker}.rs`):

- **Canal:** un par de sockets cuyo otro extremo solo hereda el ejecutor. Sin puerto ni ruta.
- **Trabajo del ejecutor:** navegar, cambiar el tamaño, evaluar un probe en un mundo aislado, entrada y captura. Localizadores, refs, esperas, decisión de `expect` y redacción siguen en Nautaz.
- **Refs:** cada espacio reparte números de un tramo propio, así que una ref de otro motor, espacio o documento da `STALE_REFERENCE`.
- **Límites:** 8 MiB por mensaje y un fotograma de 3840×2160, comprobados antes de reservar memoria. 30 s para el saludo, 10 s por petición, 30 s por navegación y 2 s de gracia tras cancelar.
- **Respuestas tardías o repetidas:** se descartan; más de 64 cierran el proceso.
- **Muerte o cuelgue:** se cierra el grupo de procesos, el espacio queda en `crashed` y el error lleva `effectsMayHaveApplied`. Nada se repite.
- **Sin huérfanos:** el ejecutor termina si se cierra el canal y, en Linux, con `PR_SET_PDEATHSIG`. Uno que lance procesos debe darles la misma señal.
- **El host no espera:** cada orden se aparca y las de otros espacios siguen respondiendo.

**Descriptor.** `nautaz.engine/v1` distingue `embedded` y `executor`. Las reglas de firma, contenido y prueba de salud son las mismas; un ejecutor se prueba abriendo una página real con él antes de activarlo.

**Ventana.** Un espacio con ejecutor no se ve en directo: el panel lo dice y muestra la última captura. No ofrece control manual, y pedir una cesión a la ventana se rechaza. El nombre del motor aparece en el pie cuando hay más de uno.

**Verificación:** 1439 pruebas y 299 de `nautaz-desktop`. `e2e_s3_engine_router047.py` 74/0/0 con Chromium real y el ejecutor de pruebas, y `e2e_s3_engine_panels_ui.py` 10/0 con capturas revisadas. Con un ejecutor colgado, tres órdenes en otros espacios tardaron 41 ms de mediana y 43 como máximo. Chromium responde igual que antes del enrutador (p50 en ms, 360 órdenes por versión): `status` 7,2 → 7,3, `find` 15,0 → 15,0, `click` 16,7 → 15,4, `snapshot` 18,1 → 17,9 y `screenshot` 19,5 → 19,4. En la batería completa, con tres suites a la vez, fallaron `e2e_s2_dialogs.py` (C4) y `e2e_s3_library_ui.py` (C20 de la 058); los dos pasan por separado.

**Pendiente:** catálogo, pausa y reanudación de descargas (M10; cancelar, orígenes y espacio libre están en la [059](059-actualizacion-con-aprobacion.md)), trabajos compartidos y pausables, elegir motor al crear un espacio desde la ventana, y motores reales (047). Los límites conocidos del ejecutor están en la [058](058-cierre-motores-opcionales.md) (C12–C17).

## Riesgos

- **Cadena de suministro (alto):** el gestor descarga y ejecuta código. No se publica sin clave de producción, custodia, rotación y revocación probadas.
- **Mantenimiento (alto):** cada motor añade publicaciones de seguridad, plataformas y pruebas. D5 lo limita antes de comprometer soporte.
- **Regresión del núcleo (medio):** el enrutador pasa por todos los comandos. Por eso la fase 1 se cierra solo con Chromium y sin cambios visibles.
- **Recursos (medio):** un proceso por espacio con otro motor multiplica la memoria; `memory` debe atribuirla antes de dar cifras.
- **Falsa equivalencia (medio):** WebKitGTK no es Safari y Servo es experimental; nombres e informes deben decirlo.
