---
title: Introducción
description: Qué es Nautaz Browser, cómo encajan la ventana y el daemon, en qué plataformas funciona hoy y dónde se documenta cada tarea.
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
| `nautaz` | La ventana de escritorio: cada espacio es un panel, con un inspector (consola, red, actividad, SEO, rendimiento, accesibilidad). Los agentes manejan la ventana que estás mirando. |
| `nautaz serve` | Un daemon sin ventana, para servidores, CI y contenedores. En Linux funciona sin pantalla de forma nativa, sin `DISPLAY`, Wayland ni Xvfb. |

Los clientes hablan con el que tenga el socket: `nautaz cli` (una orden por llamada),
`nautaz mcp` (un servidor MCP para los anfitriones de agentes) y `nautaz gherkin` (archivos de
características). No hay ningún puerto TCP.

## Para quién es

- Agentes de programación que necesitan un navegador real para revisar, probar u operar
  aplicaciones web.
- Personas que quieren ver en directo lo que hacen sus agentes, pausarlos cuando haga falta y
  guardar la evidencia: capturas, PDF, grabaciones, archivos HAR, líneas de tiempo e informes de
  QA para compartir.
- Equipos que escriben pruebas de extremo a extremo deterministas en Gherkin o como planes JSON,
  en local y en CI.

## Estado por plataforma

| Plataforma | Estado |
| --- | --- |
| Linux x86_64 | Soporte completo, verificado con Chromium real: ventana, daemon sin pantalla y paquetes. Compilado para Ubuntu 20.04 y posteriores. |
| Windows x86_64 | El motor funciona desde la 0.5.0: ventana, `serve`, `--service`, `cli` y `mcp`. Instalador y zip sin firmar. |
| macOS Apple Silicon | Vista previa: el motor funciona como servicio (`serve`, `--service`) para `cli` y `mcp`; la ventana de escritorio responde `UNSUPPORTED_PLATFORM`. Firma ad hoc, sin notarizar. |

Importar cookies de un navegador instalado solo está verificado en Linux; en Windows y macOS usa
un [perfil de QA](/es/docs/supervision#perfiles-de-qa). La ventana en macOS, la firma de código y
la notarización son trabajo planificado.

## Encuentra tu tarea

| Quiero… | Lee |
| --- | --- |
| Instalar Nautaz y probarlo una vez | [Instalación](/es/docs/installation), [Guía rápida](/es/docs/quick-start) |
| Conectar Claude Code, Codex o Cursor | [Conectar tu agente](/es/docs/connect) |
| Saber qué puede y qué no puede hacer mi agente por MCP | [Herramientas MCP y skill](/es/docs/agents) |
| Ver quién actúa, pausar a un agente, conservar un acceso de prueba | [Supervisión y perfiles de QA](/es/docs/supervision) |
| Manejar el navegador desde una terminal | [CLI, daemon y espacios](/es/docs/cli), [Leer y actuar en una página](/es/docs/pages) |
| Reutilizar una sesión iniciada | [Sesiones e inicio de sesión](/es/docs/sessions) |
| Simular una API, frenar la red, leer el almacenamiento | [Red, almacenamiento y scripts](/es/docs/network) |
| Escribir pruebas y ejecutarlas en CI | [Aserciones](/es/docs/assertions), [Gherkin](/es/docs/gherkin), [CI y proyectos de QA](/es/docs/ci) |
| Revisar una página en varios dispositivos y auditarla | [Revisión responsive y auditorías](/es/docs/review), [Canopy](/es/docs/canopy) |
| Compartir lo que pasó | [Evidencia e informes de QA](/es/docs/evidence), [Capturas, PDF y vídeo](/es/docs/captures) |
| Entender qué queda en privado | [Privacidad y seguridad](/es/docs/safety) |
| Resolver un código de error | [Solución de problemas](/es/docs/troubleshooting) |

## La referencia completa

Estas páginas explican cada tarea con las órdenes que necesitas. Cada parámetro, límite y código
de error está en la skill para agentes
[`skills/nautaz-browser`](https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser),
cuyas referencias (`commands.md`, `mcp.md`, `gherkin.md`, `testing.md`, `recipes.md`,
`errors.md`, en inglés) se comprueban contra un daemon real.
