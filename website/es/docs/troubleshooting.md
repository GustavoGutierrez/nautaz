---
title: Solución de problemas
description: Qué significan los códigos de error más comunes de Nautaz y qué hacer — errores de conexión y del socket, refs caducadas, elementos tapados, tiempos agotados, leases, clientes en pausa, evaluate y archivos de estado.
---

# Solución de problemas

Cada fallo es `{"ok":false,"error":{"code":"…","message":"…"}}`. El `code` es estable; el mensaje
es para personas. No reintentes a ciegas, y trata un cambio cancelado o con tiempo agotado como
posiblemente aplicado: mira antes la página.

## Primeras comprobaciones

```bash
nautaz doctor                            # ejecutable, endpoint, MCP, espacio de prueba
nautaz cli capabilities                  # motor, pantalla, ventana, carpetas, cuotas
NAUTAZ_LOG=info nautaz serve --headless  # registros por stderr; stdout sigue siendo JSON
```

## Conexión y arranque

| Código | Significa | Qué hacer |
| --- | --- | --- |
| `SOCKET_CONNECT` | No hay ventana ni daemon en ese socket tras 10 s. | Abre la ventana o ejecuta `nautaz serve`; revisa `--socket`; sube `--connect-timeout`. Si solo falla tu agente, ejecuta `nautaz doctor`: `ENDPOINT_ENV_DEPENDENT` significa que el host arranca los servidores MCP con el entorno vacío; vuelve a ejecutar `nautaz connect`, que entonces escribe `--socket`. |
| Codex pide aprobar cada herramienta | `codex exec` pide aprobación para las llamadas a herramientas MCP. | Apruébalas, o configura `default_tools_approval_mode` para el servidor `nautaz` en tu configuración de Codex. |
| `SOCKET_IO` | La llamada superó los 20 segundos del cliente. | Divide el trabajo; puede que el daemon aún lo esté haciendo. |
| `SOCKET_BUSY` | Otro proceso vivo tiene el socket. | Usa ese proceso o elige otro `--socket`. |
| `SOCKET_STALE` | Un archivo de socket sin nadie escuchando (un proceso terminado a la fuerza). | Borra el archivo tú y vuelve a arrancar. |
| `SOCKET_INSECURE_DIR`, `SOCKET_PATH_TOO_LONG` | La carpeta del socket no es privada, o la ruta es demasiado larga. | Usa una carpeta 0700 con una ruta corta. |
| `DISPLAY_REQUIRED` | Modo con pantalla sin `DISPLAY`. | Usa `--headless` o `serve`. |
| `PROFILE_BUSY` | Un perfil persistente o un perfil de QA ya está abierto en otro sitio. | Cierra ese espacio o proceso, o usa otro perfil. |
| `UNSUPPORTED_PLATFORM` | La ventana en macOS. | Usa `serve` y la CLI o MCP. |
| `ENGINE_NOT_INSTALLED` | El `.deb` y el `tar.gz` ligero no llevan navegador dentro. | Ejecuta la orden que da el error, `nautaz engines install chromium`, sin `sudo`. |
| `ENGINE_SANDBOX_UNAVAILABLE` | El sistema no deja que Chromium cree su sandbox. | En Ubuntu 24.04 o posterior, usa el `.deb`. |
| `ENGINE_UNAVAILABLE` | Una compilación sin el motor del navegador. | Instala un paquete publicado, o compila con `--features cef-engine`. |

## Encontrar elementos y actuar

| Código | Significa | Qué hacer |
| --- | --- | --- |
| `STALE_REFERENCE` | El elemento ya no está, se sustituyó o la página navegó. No se envió nada. | Toma un snapshot nuevo y usa sus refs. |
| `TARGET_OBSCURED` | Algo tapa el elemento (`obscuredBy`). No se envió nada. | Cierra la capa o el diálogo, o rechaza el banner de cookies, y reintenta. |
| `OUT_OF_VIEWPORT`, `NO_TARGET` | Un punto fuera del viewport, o sobre nada accionable. | Actúa por ref (desplaza hasta la vista) o usa antes `scrollTo`. |
| `NO_FOCUS` | `type` o `fill` sin un campo editable con el foco. | Pasa la `ref` del campo. |
| `ELEMENT_NOT_FOUND`, `AMBIGUOUS_ELEMENT` | Un localizador no encontró nada, o encontró varios elementos. | Usa un nombre de `near` o la ref de un candidato; afina el localizador. |
| `DIALOG_OPEN` | Un diálogo de JavaScript bloquea la página. | Lee `status.dialog` y luego `dialog` accept o dismiss. |
| `USE_PRESS` | Un carácter de control en el texto de `type`/`fill`. | Envía `press` `Enter` o `Tab`. |
| `RENDERER_CRASHED` | El renderizador de la página murió. | `navigate` o `reload` para recuperarlo. |

## Esperas, aserciones y planes

| Código | Significa | Qué hacer |
| --- | --- | --- |
| `WAIT_TIMEOUT` | La condición no se cumplió a tiempo. | Mira el estado real (`status`, un snapshot) antes de subir el tiempo. |
| `EXPECT_FAILED` | Falló una aserción (`reason`, `expected`, `actual`, `candidates`). | `ambiguous`: afina el localizador. `noMatch`: elige un candidato. |
| `EXPECT_BASELINE_MISSING` | No hay referencia para una comparación visual. | Créala una vez con `updateBaseline:true`. |
| `PLAN_TIMEOUT`, `PLAN_CANCELLED` | Al plan se le acabó el tiempo o se canceló. | Lee `steps` y `stoppedAt`; puede que haya efectos aplicados. |
| `PLAN_VARIABLE_MISSING` | Un `${nombre}` sin valor. | Añádelo a `variables`. |
| `CANCELLED` | Alguien envió `cancel`. | Mira la página antes de seguir. |

## Leases y supervisión

| Código | Significa | Qué hacer |
| --- | --- | --- |
| `LEASE_REQUIRED`, `LEASE_MISMATCH` | El espacio está reservado; sin token o con otro. | Envía tu propio token de *lease*. |
| `LEASE_BUSY` | Otro dueño tiene el *lease*. | Usa otro espacio o espera a que caduque. |
| `CONNECTION_PAUSED` | Pausaste este cliente: no se aplicó nada. | Reanúdalo desde Ajustes › Agentes o con `connections resume`. |
| `CONNECTION_REVOKED` | Revocaste este cliente. | Vuelve a conectar el agente (una sesión MCP nueva). |
| `SPACE_LIMIT` | Un grupo superaría los 8 espacios (`fits`, `closeToFit`). | Cierra espacios o usa menos preajustes. |

## Políticas, sesiones y scripts

| Código | Significa | Qué hacer |
| --- | --- | --- |
| `POLICY_DENY` | Las rutas, descargas, el estado o `evaluate` están apagados en este espacio. | Permítelos con `policy`, si los quieres. |
| `EVALUATE_DISABLED` | Nautaz no se arrancó con `--allow-evaluate`. | Usa `find`, `text`, `html` o `storage`, o reinicia con la opción. |
| `STATE_SPACE_NOT_FRESH`, `STORAGE_SPACE_NOT_FRESH` | El espacio ya navegó. | Crea un espacio nuevo y carga o importa antes de navegar. |
| `STATE_KEY_UNAVAILABLE` | Un archivo de estado cifrado sin su clave (sin Secret Service, otra máquina). | Usa allí un archivo de estado en claro. |
| `COOKIE_UNSUPPORTED_PLATFORM` | Importar cookies en Windows o macOS. | Usa un perfil de QA. |
| `COOKIE_KEYRING_UNAVAILABLE` | El Secret Service está bloqueado o no existe. | Desbloquea tu llavero y reintenta. |
| `UPLOAD_TOO_LARGE`, `PATH_NOT_ALLOWED` | Un archivo por encima del límite, o fuera de la carpeta de subidas. | Revisa `artifacts uploadLimits` y la carpeta de subidas. |
| `QUOTA_EXCEEDED` | Una carpeta de salida supera su cuota. | `nautaz artifacts prune`, o sube la cuota. |
| `RECORDING_CODEC_UNAVAILABLE` | H.264 sin un `ffmpeg` utilizable. | Instala `ffmpeg`, o graba en WebM o MP4 VP9. |

## Gherkin

| Salida | Mira |
| --- | --- |
| 1 | La línea y el código del paso que falla; `UNKNOWN_STEP` trae sugerencias (`nautaz gherkin suggest`). |
| 2 | El archivo, una opción o `PROJECT_INVALID`, que nombra el campo. |
| 3 | El daemon: ¿está en marcha en ese `--socket`? |
| 4 | Una página lenta: sube `--step-timeout`, o espera una condición mejor. |

Cada código, con sus detalles, está en
[`references/errors.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/errors.md)
(en inglés).
