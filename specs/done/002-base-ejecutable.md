# S1 — núcleo, protocolo y primera integración CEF

> **Estado:** done — 2026-10-20 — gate S1 cerrado en Linux con `examples/e2e_s1.py` 26/26. Evidencia en [Operación y evidencia](../../docs/operacion-y-evidencia.md).

## Objetivo y límite de esta entrega

Construir una base Rust pequeña que controle múltiples páginas Chromium integradas, con vista opcional en mosaico, sin tomar el ratón del usuario. Separar el núcleo comprobable del runtime nativo para poder desarrollar de forma incremental.

**Actualización 2026-10-20:** ejecución real validada en Linux; ver [Operación y evidencia](../../docs/operacion-y-evidencia.md). El texto siguiente describe el estado de la entrega original.

**Estado final:** código implementado, núcleo probado y runtime CEF/UI validado en Linux. Windows/macOS y headless nativo quedan fuera de S1 y pertenecen a [004 — Plataformas, rendimiento y release](../backlog/004-plataformas-rendimiento-release.md). La arquitectura final es multiplataforma; S1 no certifica esa propiedad.

## Requerimientos funcionales

| ID | Requerimiento | Código / evidencia |
| --- | --- | --- |
| F01 | Contrato JSONL correlacionado, éxito/error y duración | `lib.rs`, `main.rs`; test protocolo |
| F02 | Rechazar comandos desconocidos y cargas excesivas | Serde, límite 256 KiB en lector |
| F03 | Crear/cerrar/listar hasta 8 espacios | Registry probado; backend CEF por validar |
| F04 | RequestContext efímero único por espacio | `native.rs`; aislamiento real pendiente de E2E |
| F05 | Navegar a HTTP(S), con aceptación separada de carga | `navigate`, callbacks LoadHandler |
| F06 | Consultar created/loading/loaded/failed/closing | `status`, estado compartido |
| F07 | Viewport independiente por espacio | Validación probada, `was_resized` nativo |
| F08 | Click, texto y scroll por BrowserHost | No APIs de puntero global |
| F09 | Cursor propio por espacio en observador | Coordenadas + overlay egui |
| F10 | Último frame BGRA bounded y captura PNG | Conversión probada, callback CEF por validar |
| F11 | Mosaico nativo responsive con tamaños de página conservados | `desktop.rs`; tipos comprobados, visual QA pendiente |
| F12 | Servicio sin crear ventana de observación | `--service`; no implica headless sin display |
| F13 | Bloquear popups/descargas/permisos/file dialogs | Handlers CEF; pruebas reales pendientes |
| F14 | Cierre ordenado antes de CEF shutdown | on_before_close + límite de 5 s |
| F15 | Reportar honestamente ausencia de motor | Build default devuelve ENGINE_UNAVAILABLE |

## Requerimientos no funcionales S1

| ID | Condición |
| --- | --- |
| N01 | No dependencias Electron/Node/Playwright en producto |
| N02 | No `--no-sandbox`, `--disable-web-security` ni certificados ignorados |
| N03 | Nunca transmitir un buffer prestado por CEF después del callback; copiar o importar según ownership |
| N04 | Máximo un frame completo por espacio; reemplazar anteriores |
| N05 | Cola de entrada bounded 32; en UI procesar hasta 8 comandos por actualización |
| N06 | Todas las llamadas CEF de control en hilo UI permitido |
| N07 | Output JSONL en stdout, diagnósticos en stderr; captura devuelve ruta |
| N08 | IDs UUID opacos; rechazar operaciones sobre espacios no existentes |
| N09 | Frame máximo 3840×2160×4; validar multiplicaciones y longitud |
| N10 | No declarar que la UI/rendering fue validada con `cargo check` |

## Protocolo implementado

Una solicitud por línea; proceso persistente. `id` es string de correlación. No es MCP ni JSON-RPC 2.0: es protocolo propio v1, deliberadamente pequeño. El agente o adaptador conserva los pipes. No ejecutar un nuevo proceso por acción, porque perdería los espacios.

```json
{"id":"1","method":"space.create","params":{"viewport":{"width":1280,"height":800}}}
```

Respuesta de creación:

```json
{"id":"1","ok":true,"result":{"space":"UUID"},"duration_ms":1.2}
```

La duración del ejemplo es ilustrativa, no un benchmark.

| Método | Params | Resultado |
| --- | --- | --- |
| `capabilities` | Sin params | Backend/capacidades y límites |
| `space.create` | `viewport?` | UUID del espacio |
| `space.list` | Sin params | Estados de espacios activos |
| `space.close` | `space` | Aceptación del cierre; no esperar que sea síncrono |
| `navigate` | `space`, `url` | Aceptado; consultar status |
| `status` | `space` | Viewport, fase, URL solicitada, error, cursor, `frameGeneration` |
| `viewport` | `space`, `viewport` | Aceptado; nuevo frame llegará después |
| `click` | `space`, `x`, `y` | Coordenadas de píxel lógico, DPR 1 S1 |
| `type` | `space`, `text` | Inserción en foco actual, no reemplaza valor |
| `scroll` | `space`, `delta_y` | Positivo arriba (convención CEF) |
| `screenshot` | `space`, `min_generation?` | Ruta PNG, generación del frame, cursor excluido; `STALE_FRAME` si el frame es anterior a `min_generation`, `NO_FRAME` si aún no hubo pintura |
| `shutdown` | Sin params | Cierra todos los espacios y termina |

El error usa `COMMAND_ERROR` con mensaje en S1; S2 normaliza códigos específicos. El snapshot de pantalla es el último frame recibido; sin `min_generation` puede ser anterior a la última acción. **Frescura del frame (implementada).** `status` y cada entrada de `space.list` incluyen `frameGeneration` (0 = aún sin frame) y `screenshot` acepta `min_generation`; si el último frame es anterior responde `STALE_FRAME: frame generation N < required M`. Uso: leer `frameGeneration` antes de la acción (baseline), esperar a que supere el baseline y capturar con `min_generation = baseline + 1`. **Alcance real:** CEF fusiona pinturas, así que una acción puede producir un único frame (medido: clic+texto+clic dio baseline+1 en servicio); no exigir más de uno. La garantía es solo "se pintó un frame después de leer el baseline": ese frame pudo estar en vuelo y ser anterior a la acción. Para estabilidad, esperar además a que la generación deje de cambiar; para probar el efecto, verificarlo en la página (callback a un servidor, y en S2 snapshot DOM), no por píxeles. `navigationId` y `viewportRevision` siguen siendo S2. S2 debe añadir `navigationId`, `viewportRevision` y esperas por condición. La URL S1 es la solicitada, no el historial final de redirecciones.

## Casos de uso

### UC01 — iniciar y observar dos espacios

Actor: agente local confiable. Precondición: build CEF funcional y runtime correcto. Flujo: iniciar proceso persistente; consultar capabilities; crear dos espacios; navegar; consultar status; el usuario ve dos tarjetas. Resultado: IDs distintos, estados independientes. Alternativa: límite de espacios → error sin crear otro.

### UC02 — operar una página

Obtener screenshot, determinar coordenadas, click sobre campo, enviar texto y click sobre botón. El puntero físico no se mueve. Error por coordenada fuera del viewport no debe generar input. S1 no implementa selectores ni referencias DOM: no fingir esa capacidad.

### UC03 — responsive

Crear 390×844 y 1440×900 para la misma URL. Comparar render; cada viewport permanece fijo aunque cambie el tamaño de las tarjetas. Resize actualiza solo el espacio indicado. Emulación móvil UA/touch/DPR no forma parte de S1.

### UC04 — servicio

Iniciar `--service`; ejecutar el mismo protocolo; producir PNG sin UI. Debe probarse inicialmente con display Linux disponible o virtual. Sin display nativo: no garantizado; S3 lo resuelve.

### UC05 — cerrar

Cerrar una página; pasa a colección de cierres hasta callback; `space.list` ya no la ofrece. Al terminar el host se espera a los browsers. Si no finalizan en 5 s, salir con fallo; no continuar con una liberación CEF insegura.

## Escenarios de aceptación

```gherkin
Feature: Espacios Chromium propios
  Scenario: La acción no toma el ratón del usuario
    Given dos espacios con páginas de prueba locales
    And la posición física del ratón registrada por el harness del SO
    When el agente hace click en el segundo espacio
    Then cambia el estado de su página
    And no cambia el estado del primer espacio
    And el ratón físico conserva su posición

  Scenario: Sesiones separadas
    Given dos espacios en el mismo origen
    When el primero establece cookie y localStorage
    Then el segundo no recibe esos valores

  Scenario: Error de carga
    Given un espacio creado
    When navega a un origen local inalcanzable
    Then status comunica failed y un error
    And la aplicación sigue aceptando solicitudes

  Scenario: Recurso ausente
    Given un build sin feature cef-engine
    When el agente solicita space.create
    Then recibe ENGINE_UNAVAILABLE
    And no recibe un espacio simulado
```

Estos escenarios describen aceptación; aún no existe runner Gherkin. Las pruebas unitarias no sustituyen estos E2E.

## Compilación y verificación

```bash
cargo test --locked
cargo check --locked --features cef-check,desktop
cargo build --locked --features cef-engine
cargo build --locked --features desktop
```

`cef-check` activa `cef/dox` para revisar tipos sin instalar/enlazar Chromium. **Nunca usarlo para construir el producto ejecutable.** Los dos últimos comandos necesitan SDK/binarios CEF y dependencias nativas; consultar la guía upstream para `CEF_PATH` y loader paths. No hay todavía instalador automático de esos prerrequisitos ni bundle firmado.

El runtime debe ejecutarse como usuario normal con sandbox funcional. En Linux, verificar las condiciones del sandbox de la distribución CEF y los permisos del helper. No resolver un fallo ejecutando con `--no-sandbox`. No hay ejecución CEF soportada en este entorno de creación.

## Gate para cerrar S1

Estado a 2026-10-20 (Linux). Evidencia: `examples/e2e_s1.py` (26 comprobaciones) y [Operación y evidencia](../../docs/operacion-y-evidencia.md).

1. Pruebas unitarias y tipo-check pasan: **hecho**.
2. Enlace y ejecución CEF Linux con sandbox: **hecho** (`no_sandbox:0`).
3. Script `examples/smoke.py` sobre fixture local: **hecho** (con y sin `--desktop`).
4. Aislamiento cookies/localStorage: **hecho** (F04). Dimensiones PNG: **hecho**. Ratón físico: **hecho** (sin movimiento del puntero X durante cada click, en `--service` y `--desktop`, sobre Xephyr).
5. Cierre sin procesos huérfanos: **hecho**. Inspección visual: **hecho** con 1 y 8 espacios tras corregir el layout del mosaico (ver 04, sección 4); no se capturó el caso de 4.
6. No anunciar compatibilidad Windows/macOS ni headless nativo hasta S3: **se mantiene**.

## Resultado del intento inicial de build nativo (histórico)

> Nota: el runtime se compiló y ejecutó después en Linux; ver [Operación y evidencia](../../docs/operacion-y-evidencia.md).

Se intentó `cargo build --locked --features cef-engine`. El build script de `cef-dll-sys` no pudo descargar el runtime CEF por un error de conexión (`connection refused`). La integración no llegó a la etapa de enlace. Esta limitación se suma a la ausencia de display/dependencias de ejecución del entorno; no se desactivó el sandbox.
