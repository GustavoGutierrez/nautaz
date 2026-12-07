---
title: "Agentes: MCP y skill"
description: Conecta Nautaz Browser a un agente como servidor MCP con nautaz mcp, conoce sus cinco herramientas y dale a tus agentes la skill nautaz-browser.
---

# Agentes: MCP y skill

## Servidor MCP

`nautaz mcp` es un servidor MCP por stdio. Reenvía cada llamada a la ventana o al daemon que
tenga el socket, así que arranca antes uno de los dos (`nautaz`, o `nautaz serve --headless`).
Nunca arranca Chromium por sí mismo ni necesita pantalla. Habla MCP 2025-11-25 y 2026-07-28 en el
mismo proceso.

### Añádelo a Claude Code

```bash
claude mcp add nautaz -- nautaz mcp
claude mcp list
```

Con `-s project`, Claude Code guarda el servidor en el `.mcp.json` del proyecto.

### Cualquier cliente que use `mcpServers`

```json
{
  "mcpServers": {
    "nautaz": {
      "command": "nautaz",
      "args": ["mcp"]
    }
  }
}
```

Añade `"--socket", "/ruta/a/nautaz.sock"` a `args` si la ventana o el daemon usan un socket
distinto del de por defecto.

### Las cinco herramientas

| Herramienta | Qué hace |
| --- | --- |
| `workspace` | Crea, lista y cierra espacios; lee el estado de un espacio; `claim`/`release` de un lease; maximiza un panel en la ventana. |
| `observe` | Lee la página: `snapshot`, `find`, `wait`, `status`, `text`, `html`, `meta`, `expect`, `screenshot` (con `inline:true` la imagen vuelve en el resultado), `pdf`. Solo lectura. |
| `act` | Cambia la página: navegar, clic, escribir, rellenar, teclas, seleccionar, pasar el ratón, arrastrar, desplazar, táctil, subir archivos, diálogos, emulación, rutas, almacenamiento. |
| `run` | Ejecuta varios pasos en una llamada (un plan), con pasos `expect` para comprobar. |
| `inspect` | Diagnostica: consola, recursos de red, métricas, actividad, memoria, evidencia, grabaciones, HAR y trazas. |

Los resultados son compactos por defecto: los snapshots dan `ref`, `role` y `name` por nodo, y
`detail:"full"` devuelve el JSON completo. Cada llamada tiene un límite de 20 segundos en el
cliente; para parar una llamada larga, ejecuta `nautaz cli cancel '{"space":"SP"}'` desde otra
terminal.

## La skill para agentes

El repositorio incluye una skill que enseña a un agente a usar bien Nautaz:
[`skills/nautaz-browser`](https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser)
(en inglés). Explica cuándo elegir MCP, la CLI o Gherkin, el ciclo observar → actuar →
comprobar, cómo navegar sin capturas, cómo recuperarse de errores, una receta de diagnóstico y
las reglas de seguridad. Sus referencias documentan cada orden, las herramientas MCP, la CLI y el
daemon, Gherkin, las pruebas, los códigos de error y recetas.

Para usarla, copia o enlaza la carpeta `skills/nautaz-browser` en la carpeta de skills que lee tu
agente (en Claude Code, `.claude/skills/` dentro de un proyecto o `~/.claude/skills/` para todos
los proyectos).

## Observa a tu agente

Con la ventana abierta, MCP y la CLI la manejan: cada espacio que crea tu agente aparece como un
panel, y el inspector muestra su consola, sus peticiones de red y las órdenes que ejecutó. La
pestaña **Actividad** es el mismo registro que devuelve `inspect` con `action:"activity"`.
