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
| `workspace` | `create`→`space.create`, `list`→`space.list`, `close`→`space.close`, `status`→`status`, `maximize`/`restore`/`layout`→`layout` | crea y destruye espacios (máx. 8); `close` pierde la página y sus buffers; `maximize` con `fitViewport` cambia el viewport (lease) | objeto; `list` es un array | ninguno: `space` explícito |
| `observe` | `snapshot`, `wait`, `status`, `screenshot`, `text`, `html`, `meta`, `pdf` | ninguno sobre la página salvo `pdf` (dispara `beforeprint`/`afterprint`, lease); `screenshot` y `pdf` escriben un archivo en la carpeta de artefactos | objeto; `screenshot`/`pdf` devuelven la **ruta** del archivo, nunca base64 | refs con `revision` opcional (spec 007) |
| `act` | 22 acciones: entrada (`click`…`scrollBy`, `touch`), navegación, `dialog`, `upload`, `canopy` (cambios), `cookies` (`import`/`clear`/`setDefault`) | cambia la página y puede cambiar estado remoto (enviar formularios, compras); importa o borra cookies; lease si está reclamado | objeto con `target`, foco, `accepted`… | `space`, `lease`, `ref` |
| `run` | `plan` (1–64 pasos, `deadlineMs`, `stopOnError`, variables) | los de cada paso; sin rollback | objeto con resultado por paso, `completed`, `variables` | `space`, `lease` |
| `inspect` | `capabilities`, `status`/`navigation`, `resources` (solo resumen), `console`, `assets`, `frames`, `metrics`, `memory`, `activity`, `evidence`, `canopy` (lecturas), `cookies` (lecturas), `artifacts` | `console` con `clear:true` vacía el buffer; `evidence` `start`/`stop`/`export` cambia el estado de la línea de tiempo y escribe archivos | objeto | `space` |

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
