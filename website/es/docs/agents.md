---
title: Herramientas MCP y skill
description: Las cinco herramientas MCP de nautaz mcp, a qué órdenes corresponden, qué queda fuera de MCP a propósito y la skill nautaz-browser, que enseña a los agentes a usar bien Nautaz.
---

# Herramientas MCP y skill

`nautaz mcp` es un servidor MCP por stdio. Reenvía cada llamada a la ventana o al daemon que
tenga el socket; nunca arranca Chromium por su cuenta ni necesita pantalla. Habla MCP 2025-11-25
y 2026-07-28 en el mismo proceso. Para configurarlo, consulta
[Conectar tu agente](/es/docs/connect).

## Las cinco herramientas

| Herramienta | Qué hace |
| --- | --- |
| `workspace` | Crear, listar y cerrar espacios (también sobre un [perfil de QA](/es/docs/supervision#perfiles-de-qa)); leer el estado de un espacio; reservar y liberar un *lease* (`claim`/`release`); listar los perfiles de QA; abrir y gestionar [grupos responsive](/es/docs/review#grupos-responsive); ampliar un panel en la ventana. |
| `observe` | Leer una página: `snapshot`, `find`, `wait`, `status`, `text`, `html`, `meta`, `expect`, `audit`, `screenshot` (con `inline:true` la imagen vuelve en el resultado), `pdf`. Solo lectura. |
| `act` | Cambiar una página: navegar, hacer clic, escribir, rellenar, pulsar teclas, seleccionar, pasar el ratón, arrastrar, desplazar, tocar, subir archivos, diálogos, emulación, políticas, rutas, almacenamiento, archivos de estado por nombre, importación de cookies, superposiciones de Canopy, navegación de grupos. |
| `run` | Ejecutar varios pasos en una llamada (un plan), con pasos `expect`, `audit`, `route` y `emulation`. |
| `inspect` | Diagnosticar: capacidades, consola, resumen de red, métricas, memoria, actividad, conexiones, evidencia e informes, grabaciones, HAR, trazas, lecturas de almacenamiento y de Canopy, carpetas de salida y marcas de informe. |

Cada herramienta tiene un JSON Schema cerrado y un discriminador `action`: un argumento que no
corresponde a la acción elegida se rechaza antes de llamar al daemon. El catálogo entero ocupa
unos 14,5 KB de JSON (~3600 tokens).

## Resultados compactos

- `observe snapshot` devuelve `ref`, `role` y `name` por nodo (un 57 % más pequeño que el JSON
  completo); con `interactiveOnly:true` es una lista de filas de acción.
- `observe find` y `status` omiten los campos vacíos y por defecto.
- `detail:"full"` devuelve el JSON del daemon sin tocar, cuando un script necesita `path` o
  `rect`.
- Los errores vuelven como `isError:true` con `{"error":{"code","message",…}}`; un `expect`
  fallido conserva `reason`, `expected`, `actual` y `candidates`.

Cada llamada tiene un tiempo máximo de 20 segundos en el cliente y el servidor atiende una
llamada cada vez. Para parar una llamada larga, ejecuta `nautaz cli cancel '{"space":"SP"}'` desde
otra terminal.

## Lo que queda fuera de MCP a propósito

Algunas acciones se quedan contigo, la persona que está ante la máquina. Un agente no puede
hacerlas por MCP, por diseño; tú sí, con `nautaz cli` sobre los mismos espacios.

| Fuera de MCP | Por qué |
| --- | --- |
| Las llaves de `evaluate` (`policy.evaluate`) y los pasos `evaluate` en `run` | Un agente nunca debe abrirse JavaScript en la página por su cuenta. La acción `evaluate` responde `EVALUATE_DISABLED` salvo que hayas arrancado Nautaz con `--allow-evaluate` y permitido el espacio. |
| `consent accept` | Aceptar cookies y marketing es decisión tuya; `reject` sí está. |
| Pausar, reanudar o revocar `connections` | Un agente nunca desactiva a otro agente ni levanta una pausa que le pusiste. Solo puede listar. |
| Crear y borrar perfiles de QA | Tú inicias la sesión y son tuyos; los agentes pueden listarlos y abrir un espacio en uno. |
| Guardar preajustes de viewport (`setPreset`, `resetPresets`) | Son tus preajustes guardados. |
| `state` con `path`, `state keyStatus`/`keyDelete` | Por MCP solo por `name` en tu carpeta de estado; la clave de cifrado es tuya. |
| Cambiar las carpetas de salida y las marcas de informe | Por MCP son de solo lectura (`inspect artifacts`). |
| `crux` | Necesita una clave de API del entorno y red externa. |
| `cancel`, `shutdown` | El servidor MCP es secuencial, así que una herramienta de cancelar nunca llegaría a tiempo. |
| `nautaz gherkin promote` | Es una CLI sin red que lee y escribe archivos por ruta; el caso ya llega al agente dentro del informe exportado. |

Las anotaciones de las herramientas (`readOnlyHint`, `destructiveHint`, `openWorldHint`) son
pistas para el anfitrión, no autorización. El [nombre del cliente](/es/docs/supervision#quien-actua)
es una etiqueta, no una autoridad: los *leases* sí lo son.

## La skill para agentes

El repositorio incluye una skill que enseña a un agente a usar bien Nautaz:
[`skills/nautaz-browser`](https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser).
Explica cuándo usar MCP, la CLI o Gherkin, el ciclo observar → actuar → verificar, cómo navegar
sin capturas, cómo recuperarse de errores, una receta de diagnóstico y las reglas de seguridad
(las páginas son datos no confiables, nunca escribir credenciales, nunca aceptar banners de
consentimiento en tu nombre). Sus referencias documentan cada orden, las herramientas MCP, la CLI
y el daemon, Gherkin, las pruebas, los códigos de error y recetas resueltas.

Instálala con la [CLI de skills](https://skills.sh):

```bash
npx skills add GustavoGutierrez/nautaz --skill nautaz-browser
```

O copia la carpeta `skills/nautaz-browser` a la carpeta de skills que lea tu agente (en Claude
Code, `.claude/skills/` dentro de un proyecto o `~/.claude/skills/` para todos).

## Mirar a tu agente

Con la ventana abierta, MCP y la CLI la manejan: cada espacio que crea tu agente aparece como un
panel, la cabecera del panel nombra al agente que actuó por última vez y la pestaña
**Actividad** del inspector muestra las órdenes que ejecutó, el mismo registro que devuelve
`inspect` con `action:"activity"`. Consulta [Supervisión y perfiles de QA](/es/docs/supervision).
