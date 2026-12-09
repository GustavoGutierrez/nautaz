# Estado del servidor MCP (auditoría de la spec 021)

Auditoría del servidor `nautaz mcp` antes de la spec 021 (rama `develop`, commit `c5d75df`,
Linux x86_64, 2026-12-06) y cifras después del cambio. Documentación, no spec: el contrato
vive en [`specs/done/021-mcp-2026.md`](../specs/done/021-mcp-2026.md) y la referencia de uso en
[`skills/nautaz-browser/references/mcp.md`](../skills/nautaz-browser/references/mcp.md).

## Arquitectura (verificada en el código)

- Un único proceso `nautaz mcp [--socket PATH]`: JSON-RPC 2.0 por stdin/stdout, una línea por
  mensaje, logs a stderr. Código: `crates/nautaz-interfaces/src/mcp.rs` (escrito a mano, sin
  `rmcp`). No arranca CEF ni necesita display.
- Cada `tools/call` se traduce (`map_tool_call`) a **un** comando del protocolo del daemon y se
  envía por el socket local (`client::exchange_line`, timeout 20 s, reintento de conexión
  hasta 10 s). El daemon (`nautaz serve` o la ventana) valida otra vez todos los argumentos.
- Secuencial: una llamada a la vez. Mientras espera al daemon no lee stdin, así que
  `notifications/cancelled` no se reenvía; la cancelación es `nautaz cli cancel` desde otro
  proceso (el listener del daemon la atiende aunque la UI esté ocupada).
- Estado: el servidor MCP no guarda nada entre llamadas salvo un contador para los ids del
  daemon. Todo el estado (espacios, leases, refs, buffers, evidencia) vive en el daemon y se
  nombra con identificadores explícitos (`space`, `lease`, `ref`+`revision`, sesión de
  cookies). No hay «pestaña activa» implícita: cada herramienta que toca una página exige
  `space`.
- Versión anunciada antes de la spec 021: `initialize` → `2025-11-25`; `capabilities.tools.listChanged:false`;
  sin recursos, prompts, logging ni suscripciones. `ping` responde `{}`. No exigía
  `initialize` antes de `tools/call`.
- Errores: JSON-RPC `-32700` (parseo), `-32600` (petición inválida), `-32601` (método),
  `-32602` (herramienta desconocida, argumentos que no son objeto, acción o argumento no
  permitido, detectado antes de llamar al daemon). Los errores del daemon van como resultado
  con `isError:true` y texto `{"error":{"code","message"}}`.
- Clientes conocidos: Claude Code (`claude mcp add nautaz -- nautaz mcp`, documentado en la
  skill), `examples/e2e_s2_mcp.py` y `skills/nautaz-browser/scripts/check_examples.py`.

## Inventario por herramienta

| Herramienta | Acciones → comando del daemon | Efectos laterales | Resultado | Estado implícito |
| --- | --- | --- | --- | --- |
| `workspace` | `create`→`space.create` (con `profile` desde la 042-B), `list`→`space.list`, `close`→`space.close`, `status`→`status`, `claim`/`release`→`space.claim`/`space.release` (032), `maximize`/`restore`/`layout`→`layout`, `profiles`→`profiles list` (042-B), `group`→`group` `create`/`list`/`status`/`dissolve`/`presets` (043-A) | crea y destruye espacios (máx. 8); `close` pierde la página y sus buffers; `maximize` con `fitViewport` cambia el viewport (lease); `group create` con `url` carga páginas (mundo abierto) | objeto; `list` es un array | ninguno: `space` explícito |
| `observe` | `snapshot`, `wait`, `status`, `screenshot`, `text`, `html`, `meta`, `pdf` | ninguno sobre la página salvo `pdf` (dispara `beforeprint`/`afterprint`, lease); `screenshot` y `pdf` escriben un archivo en la carpeta de artefactos | objeto; `screenshot`/`pdf` devuelven la **ruta** del archivo, nunca base64 | refs con `revision` opcional (spec 007) |
| `act` | 22 acciones: entrada (`click`…`scrollBy`, `touch`), navegación, `dialog`, `upload`, `canopy` (cambios), `cookies` (`import`/`clear`/`setDefault`) | cambia la página y puede cambiar estado remoto (enviar formularios, compras); importa o borra cookies; lease si está reclamado | objeto con `target`, foco, `accepted`… | `space`, `lease`, `ref` |
| `run` | `plan` (1–64 pasos, `deadlineMs`, `stopOnError`, variables) | los de cada paso; sin rollback | objeto con resultado por paso, `completed`, `variables` | `space`, `lease` |
| `inspect` | `capabilities`, `status`/`navigation`, `resources` (solo resumen), `console`, `assets`, `frames`, `metrics`, `memory`, `activity`, `connections` (solo `list`, 042-B), `evidence`, `canopy` (lecturas), `cookies` (lecturas), `artifacts` | `console` con `clear:true` vacía el buffer; `evidence` `start`/`stop`/`export` cambia el estado de la línea de tiempo y escribe archivos | objeto | `space` |

Errores de dominio frecuentes (del daemon, con `isError:true`): `STALE_REFERENCE`,
`TARGET_OBSCURED`, `OUT_OF_VIEWPORT`, `NO_TARGET`, `LEASE_*`, `WAIT_TIMEOUT`, `CANCELLED`,
`ENGINE_UNAVAILABLE`, `RENDERER_CRASHED` (lista completa en `references/errors.md`).

## Clasificación

| Componente | Decisión |
| --- | --- |
| Transporte stdio propio, dispatcher único, mapeo a comandos del daemon | conservar |
| Cinco herramientas y sus nombres | conservar (contrato público) |
| Esquemas de entrada | adaptar: recortar descripciones y sub-esquemas repetidos |
| `initialize`/`ping`/`tools/list`/`tools/call` 2025-11-25 | conservar byte a byte (salvo el catálogo recortado y las anotaciones) |
| Revisión 2026-07-28 | implementar: `server/discover`, `_meta` por petición, `resultType`, caché, `-32022` |
| Resultado como texto JSON | adaptar: vistas compactas (snapshot, status) y `structuredContent` en 2026-07-28 |
| Capturas | adaptar: imagen MCP opcional (`inline:true`); por defecto sigue la ruta |
| Cancelación por `notifications/cancelled` | aplazar (servidor secuencial; `nautaz cli cancel`) |
| HTTP, OAuth, Tasks, MRTR, suscripciones, recursos, prompts | no implementar (ver la spec 021) |

## Tamaños y latencias

Medido con `bench/mcp_sizes.py` (daemon `serve --headless`, binario debug `cef-engine`,
página fija de 60 filas con formulario y párrafo largo, viewport 1280×800, mediana de 5).
«Texto» = bytes del bloque `text` que lee el modelo; «respuesta» = línea JSON-RPC completa.

| Respuesta | Antes (texto / respuesta) | Después 2025-11-25 | Después 2026-07-28 (respuesta) |
| --- | --- | --- | --- |
| `tools/list` | — / 21 730 B | — / 12 631 B (−42 %) | 12 951 B (con `outputSchema`) |
| `observe snapshot` (100 nodos) | 21 920 / 25 840 B | 9 504 / 11 234 B (−57 % texto) | 20 866 B |
| `observe text` | 4 301 / 4 485 B | igual | 8 914 B |
| `observe status` | 1 648 / 1 953 B | 1 132 / 1 381 B (−31 % texto) | 2 641 B |
| `observe screenshot` | 228 / 343 B (ruta) | igual | 699 B |
| `inspect console` (vacía) | 64 / 165 B | igual | 357 B |

- Latencia mediana (incluye el daemon): `status`/`text`/`console`/`scrollBy` ≈ 10 ms,
  `snapshot` ≈ 20 ms, `screenshot` ≈ 430–450 ms (PNG + escritura). Sin cambios medibles por la
  spec 021: las vistas compactas cuestan microsegundos.
- En 2026-07-28 cada resultado lleva el JSON dos veces (`structuredContent` y el bloque de
  texto que la especificación pide por compatibilidad), así que la respuesta en el cable
  duplica, pero el texto que ve un modelo es el mismo que en 2025-11-25. stdio es local: el
  coste está en tokens, no en el canal.
- `tools/list`: ~21,7 KB → ~12,6 KB; a ~4 caracteres por token, de ~5 400 a ~3 200 tokens por
  sesión (estimación, no tokenizador real).

## Catálogo tras las specs 042-B y 043-A (2026-12-08)

Bytes de cada herramienta en `tools/list` (JSON compacto, 2025-11-25; prueba
`s021_r11_tools_list_fits_the_size_budget` y un `initialize`/`tools/list` real por
`nautaz mcp`). El tope sigue en 14 750 B.

| Herramienta | Antes | Compactado | Con 042-B/043-A |
| --- | --- | --- | --- |
| `workspace` | 1 145 | 1 043 | 1 476 |
| `observe` | 4 558 | 4 320 | 4 320 |
| `act` | 4 109 | 3 758 | 3 996 |
| `run` | 2 279 | 2 233 | 2 233 |
| `inspect` | 2 632 | 2 380 | 2 431 |
| **`tools/list`** | **14 739** | **13 750** | **14 472** |

Línea JSON-RPC completa: 14 771 → 14 502 B (2025-11-25) y 15 091 → 14 822 B (2026-07-28, con
`outputSchema`).

- **Compactación (989 B, sin perder información de llamada):** descripciones más cortas (la
  lista de acciones ya está en cada `enum`, así que la prosa solo dice lo que el esquema no
  dice: efectos, seguridad, dónde van los parámetros); la lista de acciones de Canopy se
  reparte entre `inspect` (15 que pueden leer) y `act` (14 que pueden cambiar la
  superposición) en vez de repetir las 23 en ambas, lo que además hace que el esquema rechace
  antes una acción en la herramienta equivocada; `idempotentHint:false` y
  `additionalProperties:true` se omiten porque son los valores por defecto; el alias antiguo
  `inspect` `profile` (= `capabilities`) sale del `enum` (se sigue aceptando) para no
  confundirlo con los perfiles de QA. Los pasos de `run` siguen listando sus campos
  (`additionalProperties:false`), como decidió la spec 021.
- **Superficie nueva, mínimo privilegio:** `workspace create {profile}` (patrón del nombre en el
  esquema) y `workspace profiles` (solo lista); `workspace group` (`create`, `list`, `status`,
  `dissolve`, `presets`) y `act group` (`navigate` con `leases` por miembro, `sync`, `update`);
  `inspect connections` (solo lista). Las listas de acciones de grupo por herramienta están en
  `nautaz-protocol` (`GROUP_MCP_WORKSPACE`/`GROUP_MCP_ACT`) y salen en `capabilities.group.mcp`.
- **Fuera de MCP a propósito:** `connections` `pause`/`resume`/`revoke` (un agente nunca
  desactiva a otro agente ni levanta una pausa que el usuario le puso), `profiles`
  `create`/`delete` (el usuario inicia sesión y es dueño de los perfiles; borrar pide su
  confirmación) y `group` `setPreset`/`resetPresets` (los preajustes guardados son ajustes del
  usuario). Siguen en la CLI, el socket y la ventana.
- **Anotaciones:** `workspace` pasa a `openWorldHint:true` (`group create` con `url` carga
  páginas); el resto no cambia. Iguales en las dos eras.

## Catálogo tras las specs 043 y 044-B (2026-12-08)

Medido igual que la tabla anterior. El tope sigue en 14 750 B: no hizo falta subirlo.

| Herramienta | Con 042-B/043-A | Con 043/044-B |
| --- | --- | --- |
| `workspace` | 1 476 | 1 473 |
| `observe` | 4 320 | 4 363 |
| `act` | 3 996 | 3 990 |
| `run` | 2 233 | 2 435 |
| `inspect` | 2 431 | 2 428 |
| **`tools/list`** | **14 472** | **14 705** |

Línea JSON-RPC completa: 14 502 → 14 739 B (2025-11-25) y 14 822 → 15 059 B (2026-07-28, con
`outputSchema`). Con el marco del E2E (`json.dumps` escapa lo que no es ASCII): 14 733 B antes de
quitar los `§` del catálogo, 14 705 B después (el catálogo ya es ASCII).

- **Superficie nueva (+245 B), sin herramienta ni acción nueva:** las simulaciones de revisión
  (`forcedColors`, `contrast`, `reducedTransparency`, `visionDeficiency`) y `clear` ya llegaban
  por `act` `emulation` (el objeto pasa entero y se valida con el `Command` del protocolo); lo
  nuevo es declararlas como campos de paso en `run` (sus pasos tienen
  `additionalProperties:false`). `observe` `audit` admite `assert` (booleano; el mismo campo
  sigue siendo el objeto de `expect`, por eso su tipo es `["object","boolean"]` y el mapeo
  rechaza el tipo equivocado de cada acción). `run` añade el paso `audit` y los campos `rules`,
  `includePasses`, `crossOriginFrames`, `pseudo`, `state`, `properties` y `expect`, para que el
  `check` de un hallazgo y el de una lectura `canopy style` se ejecuten tal como los devuelve el
  daemon. `canopy style` con `expect` es una lectura: va por `inspect` (por `act`, `-32602`).
  Las opciones de `report` de `evidence` (`sections` con `replay`/`case` incluidas) se validan
  ya en el servidor MCP con `parse_report_export_options`, así que una sección desconocida o que
  no se puede ocultar es un error de argumentos en las dos eras.
- **Compactación (12 B):** `commands.md#canopy`/`#group` en lugar de `commands.md § …` (cuatro
  apariciones; el `§` además ocupa seis bytes cuando un cliente escapa lo que no es ASCII).
- **Fuera de MCP a propósito:** `nautaz gherkin promote`. No es un comando del daemon (cada
  llamada MCP se traduce a uno solo), lee una línea de tiempo desde una ruta y escribe
  `case.feature`/`case.plan.json` en una carpeta; exponerlo exigiría un comando nuevo con
  escritura de archivos. El agente ya recibe el caso promovido dentro del informe exportado
  (sección `case`, que `sections` puede ocultar) y convertir un caso en una ejecución es una
  decisión del usuario.
- **Anotaciones:** sin cambios (`audit` con `assert` sigue siendo una lectura de `observe`).
  Iguales en las dos eras.

## Catálogo tras la spec 049 (2026-12-08)

Medido igual que las tablas anteriores. El tope sube de 14 750 a **14 850 B**.

| Herramienta | Con 043/044-B | Con 049 |
| --- | --- | --- |
| `workspace` | 1 473 | 1 473 |
| `observe` | 4 363 | 4 363 |
| `act` | 3 990 | 4 034 |
| `run` | 2 435 | 2 435 |
| `inspect` | 2 428 | 2 482 |
| **`tools/list`** | **14 705** | **14 803** |

- **Superficie nueva (+98 B):** cinco acciones de Canopy (`diagnose`, `spacing`, `cascade`,
  `annotate`, `reference`) en la lista de `inspect` (lecturas) y cuatro en la de `act` (`cascade`
  solo lee). Sin herramienta nueva ni texto de descripción: sus parámetros siguen en
  `commands.md#canopy`.
- **Por qué sube el tope:** tras la compactación de la 043/044-B quedaban 45 B libres y los
  nombres de acción son el mínimo que necesita un cliente para descubrir las lecturas; quitar
  texto de otras herramientas para ganar 53 B habría empeorado descripciones ya ajustadas. El
  tope nuevo es el tamaño medido redondeado a los 50 B siguientes.
- **Reparto lectura/cambio:** como `inspect`/`find`/`measure`, las acciones que dibujan solo con
  un parámetro (`diagnose highlight`, `spacing draw`, `reference overlay|draw`, `annotate add`)
  están en las dos listas y el mapeo las rechaza en `inspect` (`-32602`) cuando cambian la
  superposición.

