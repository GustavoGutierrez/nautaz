---
title: Introducción
description: Qué es Nautaz Browser, cómo encajan la ventana y el daemon, para quién es y en qué plataformas funciona hoy.
---

# Introducción

Nautaz Browser es un navegador que controlan los agentes de programación. Integra Chromium real
mediante [CEF](https://bitbucket.org/chromiumembedded/cef) (CEF 154) en un host escrito en Rust.
No usa Electron, Node, Playwright ni un Chrome instalado aparte: un solo binario, `nautaz`, es la
ventana de escritorio, el daemon sin pantalla, el cliente de línea de órdenes, el servidor MCP y
el ejecutor de Gherkin.

## Espacios

Un agente trabaja en **espacios**: contextos de navegación aislados, cada uno con sus cookies,
su almacenamiento, su proceso de renderizado y su viewport. Un proceso admite hasta 8 espacios.
Los agentes leen la página con órdenes estructuradas (`snapshot`, `find`, `text`, `status`,
`console`…) y actúan sobre los elementos por **ref**, un identificador estable que vale mientras
el elemento exista, en lugar de hacer clic en coordenadas sacadas de una captura.

## La ventana y el daemon

Los dos sirven el mismo socket local, así que las mismas órdenes funcionan con cualquiera:

| Ejecutas | Obtienes |
| --- | --- |
| `nautaz` | La ventana de escritorio: cada espacio es un panel, con un inspector (consola, red, actividad, SEO, rendimiento). Los agentes manejan la ventana que estás mirando. |
| `nautaz serve` | Un daemon sin ventana, para servidores, CI y contenedores. En Linux funciona sin pantalla de forma nativa, sin `DISPLAY`, Wayland ni Xvfb. |

Los clientes hablan con quien tenga el socket: `nautaz cli` (una orden por llamada),
`nautaz mcp` (un servidor MCP para los agentes) y `nautaz gherkin` (archivos `.feature`). No hay
ningún puerto TCP.

## Para quién es

- Agentes de programación que necesitan un navegador real para revisar, probar o manejar
  aplicaciones web.
- Personas que quieren ver en directo lo que hacen sus agentes y guardar la evidencia:
  capturas, PDF, grabaciones, archivos HAR y líneas de tiempo.
- Equipos que escriben pruebas de extremo a extremo deterministas en Gherkin o como planes JSON.

## Plataformas

| Plataforma | Estado |
| --- | --- |
| Linux x86_64 | Compatible. Verificado con Chromium real: ventana, modo sin pantalla y paquetes. Compilado para Ubuntu 20.04 o posterior. |
| Windows x86_64 | Compatible desde la 0.5.0: ventana, `serve`, `--service`, `cli` y `mcp` con Chromium real. Instalador y zip sin firmar. |
| macOS Apple Silicon | Vista previa: el motor funciona como servicio (`serve`, `--service`) para `cli` y `mcp`; la ventana todavía no está activada. Firma ad hoc, sin notarizar. |

La ventana en macOS, la firma de código y la notarización son trabajo planificado (spec 034).

## Siguientes pasos

- [Instala Nautaz](/es/docs/installation) en Linux.
- [Primeros pasos](/es/docs/quick-start): abre un espacio y maneja una página desde la CLI.
- [Conecta un agente](/es/docs/agents) por MCP.
