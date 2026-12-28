---
title: CLI, daemon y espacios
description: Cómo hablan nautaz serve, la ventana y nautaz cli por el socket local, cómo crear, listar y cerrar espacios, cancelar una orden en marcha y qué opciones y variables de entorno importan.
---

# CLI, daemon y espacios

Cada cliente —`nautaz cli`, `nautaz mcp`, `nautaz gherkin`— envía órdenes JSON a un proceso que
tiene el socket local: la ventana o el daemon. Esta página cubre esa fontanería. Para leer y
actuar en las páginas, consulta [Leer y actuar en una página](/es/docs/pages).

## Arrancar el daemon

```bash
nautaz serve --headless &          # o abre la ventana: `nautaz`
nautaz cli capabilities            # "engine":"cef"; window.present:true si la ventana tiene el socket
```

Los clientes reintentan la conexión hasta 10 segundos mientras arranca el daemon, así que no hace
falta ningún `sleep` (`--connect-timeout SEG` o `NAUTAZ_CONNECT_TIMEOUT` lo cambian; `0` lo
desactiva).

| Invocación | Para qué |
| --- | --- |
| `nautaz` | La ventana. También sirve el socket; `--no-socket` la deja para ella sola. |
| `nautaz serve` | El daemon: los espacios sobreviven entre llamadas de los clientes. `--headless` fuerza el modo sin pantalla. |
| `nautaz cli MÉTODO ['PARAMS_JSON']` | Una petición por proceso; imprime una línea JSON. |
| `nautaz mcp` | Servidor MCP por stdio ([Herramientas MCP](/es/docs/agents)). |
| `nautaz gherkin FEATURE` | Ejecutor de Gherkin ([Gherkin](/es/docs/gherkin)). |
| `nautaz connect`, `nautaz doctor` | Configurar y comprobar agentes ([Conectar tu agente](/es/docs/connect)). |
| `nautaz artifacts usage\|prune` | Uso de disco y retención de capturas, grabaciones y evidencia. |
| `nautaz update …` | Versiones nuevas, que solo se instalan cuando las apruebas ([actualizaciones](/es/docs/installation#actualizaciones)). |
| `nautaz engines …` | Instala, comprueba o borra Chromium en el [paquete ligero](/es/docs/installation#paquete-ligero). |

`cli`, `mcp` y `gherkin` nunca arrancan Chromium ni necesitan pantalla.

## Una orden, una línea JSON

```bash
nautaz cli navigate '{"space":"SP","url":"https://example.com/"}'
```

```jsonc
{"id":"…","ok":true,"result":{"accepted":true,"requestedUrl":"https://example.com/"},"duration_ms":1.2}
{"id":"…","ok":false,"error":{"code":"STALE_REFERENCE","message":"…"},"duration_ms":0.4}
```

Códigos de salida de `nautaz cli`: **0** con `ok:true`, **1** con `ok:false`, **2** con errores
de uso o de transporte (`SOCKET_CONNECT`, `SOCKET_IO`). El cliente espera la respuesta 20
segundos; el daemon sigue trabajando aunque el cliente se rinda, así que mantén cada llamada corta
y agrupa los pasos en un [plan](/es/docs/pages#varios-pasos-en-una-llamada-plan).

## Espacios

Un espacio es un contexto de navegación aislado con sus cookies, su almacenamiento, su proceso de
renderizado y su viewport. Un proceso admite hasta 8.

```bash
nautaz cli space.create '{}'                                          # 1280×800
nautaz cli space.create '{"viewport":{"width":390,"height":844}}'     # un espacio del tamaño de un móvil
nautaz cli space.list
nautaz cli status '{"space":"SP"}'
nautaz cli viewport '{"space":"SP","viewport":{"width":1024,"height":700}}'
nautaz cli space.close '{"space":"SP"}'
nautaz cli shutdown                                                    # para el daemon (o cierra la ventana)
```

`status` dice dónde está el espacio: `phase` (`loading`, `loaded`, `failed`, `crashed`), `url`,
`title`, `navigationId`, los eventos de navegación, un `dialog` pendiente, las descargas, la
grabación y la memoria. Las URL van redactadas (parámetros `token`, `pin`, `otp`, `pass…` y más).

## Cancelar

`cancel` para un `wait`, `act`, `expect` o `plan` en marcha en unos 0,1 s, desde cualquier
proceso. Se atiende aunque la ventana o el daemon estén ocupados:

```bash
nautaz cli cancel '{"space":"SP","reason":"parada manual"}'   # un espacio
nautaz cli cancel '{}'                                         # todos los espacios
```

La orden interrumpida devuelve `CANCELLED` o `PLAN_CANCELLED` con `effectsMayHaveApplied`: mira la
página antes de seguir. Cancelar no libera un *lease*.

## El socket

| Plataforma | Ruta por defecto |
| --- | --- |
| Linux | `$XDG_RUNTIME_DIR/nautaz/nautaz.sock` (carpeta 0700, socket 0600); sin `XDG_RUNTIME_DIR`, `/run/user/<uid>/nautaz/nautaz.sock` si esa carpeta es tuya y 0700 |
| macOS | `$TMPDIR/nautaz-<usuario>/nautaz.sock` |
| Windows | `\\.\pipe\nautaz-<usuario>`, solo tu usuario, clientes remotos rechazados |

`--socket RUTA` elige otra ruta para `serve`, la ventana y cada cliente. Un socket solo tiene un
dueño a la vez: `SOCKET_BUSY` significa que otro proceso ya lo tiene (úsalo o elige otra ruta);
`SOCKET_STALE` significa que el archivo quedó de un proceso terminado a la fuerza: bórralo tú. No
hay ningún puerto TCP.

## Perfiles del daemon

Por defecto cada proceso usa un perfil de navegador temporal que se borra al apagarse
limpiamente. `--profile CARPETA` (o `NAUTAZ_PROFILE`) conserva uno entre ejecuciones; un segundo
proceso sobre la misma carpeta falla con `PROFILE_BUSY`. Para una cuenta de prueba con la sesión
iniciada por espacio, mejor los [perfiles de QA](/es/docs/supervision#perfiles-de-qa).

## Variables de entorno útiles

| Variable | Efecto |
| --- | --- |
| `NAUTAZ_HEADLESS` | `1` fuerza el modo sin pantalla, `0` fuerza una pantalla (automático por defecto: sin pantalla si no hay `DISPLAY`). |
| `NAUTAZ_ARTIFACTS` | Carpeta base de capturas, PDF, evidencia y grabaciones (por defecto `~/.local/share/nautaz/artifacts`). |
| `NAUTAZ_SCREENSHOTS_DIR`, `NAUTAZ_RECORDINGS_DIR`, `NAUTAZ_PDF_DIR`, `NAUTAZ_EVIDENCE_DIR`, `NAUTAZ_BASELINES_DIR` | Una carpeta por tipo de salida (también opciones como `--recordings-dir` o `artifacts setDirs`). |
| `NAUTAZ_DOWNLOADS`, `NAUTAZ_UPLOADS` | Dónde caen las descargas y la única carpeta que `upload` puede leer. |
| `NAUTAZ_QUOTA_ARTIFACTS_BYTES`, `…_RECORDINGS_BYTES`, `…_EVIDENCE_BYTES` | Cuotas de disco (`0` = sin límite); una escritura por encima falla con `QUOTA_EXCEEDED`. |
| `NAUTAZ_LOG` | Filtro de registros por stderr (por defecto `warn`; por ejemplo `info`). stdout lleva solo JSON. |
| `NAUTAZ_CONNECT_TIMEOUT` | Reintento de conexión de los clientes, en segundos. |
| `NAUTAZ_CLIENT_NAME` | El nombre con el que `nautaz cli` aparece en Actividad. |
| `NAUTAZ_SECRET_<NOMBRE>` | Valores secretos para Gherkin. |

## Carpetas de salida y retención

```bash
nautaz cli artifacts '{"action":"dirs"}'
nautaz cli artifacts '{"action":"setDirs","recordings":"/home/yo/Vídeos/nautaz"}'
nautaz artifacts usage
nautaz artifacts prune --max-age-hours 24 --max-bytes 1073741824 --dry-run
```

Las carpetas cambian en caliente, sin reiniciar. Nada se poda automáticamente; `prune` solo borra
archivos propios de Nautaz (nunca los tuyos en una carpeta que elegiste) y nunca las referencias
visuales.
