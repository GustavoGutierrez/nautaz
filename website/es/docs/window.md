---
title: La ventana
description: Un recorrido por la ventana de escritorio de Nautaz — el mosaico de espacios, las pestañas del inspector, Ajustes, el menú del espacio, los atajos de teclado y cómo abrirla en un monitor concreto.
---

# La ventana

La ventana es donde miras a tus agentes. Cada espacio es un panel de un mosaico, y cada orden que
un agente envía por el socket o por MCP aparece ahí en directo. La ventana nunca cambia el
viewport de una página por su cuenta: lo que ves está escalado para caber.

```bash
nautaz                          # abre la ventana (también sirve el socket por defecto)
nautaz --monitor HDMI-1-0       # ábrela en un monitor (X11), sin robar el foco
nautaz --no-socket              # solo la ventana, sin socket para los agentes
```

La ventana está disponible en Linux y Windows; en macOS, de momento, solo funciona el servicio.

## El espacio de trabajo

| Parte | Qué muestra |
| --- | --- |
| Cabecera | La firma de Nautaz, los controles de vista y el engranaje que abre **Ajustes**. |
| Lista lateral | Cada espacio con su título; se pliega con **Ctrl+B**. |
| Barra del espacio de trabajo | **Vista general** o **Enfocar** (un espacio grande y los demás en una tira), la distribución del mosaico y **Ajustar**. |
| Cabecera del panel | Favicon, título, el estado TLS real de la página, un distintivo con el cliente que actuó por última vez e indicadores como «Red simulada» o el de una sesión. |
| Pie del panel | La RAM del espacio, su viewport `An × Al` y el zoom del panel. |
| Barra de estado | La RAM total de la aplicación. |

Haz doble clic en la cabecera de un panel (o en su botón de ampliar) para enfocar un espacio;
**Esc** vuelve a la vista general. Enfocar es lo mismo que la orden `layout maximize`, así que tú y
los agentes compartís el control.

## El inspector

**Ctrl+J** abre el inspector del espacio seleccionado, acoplado abajo:

| Pestaña | Sirve para |
| --- | --- |
| Consola | Leer los mensajes de consola, filtrados por nivel. |
| Red | Ver las peticiones con su estado, tipo y tiempos (URL redactadas como en `resources`). |
| Actividad | Seguir cada orden respondida y cada evento de la página, filtrados por quién los envió. |
| Detalles | El estado del espacio: URL, fase, viewport, emulación, políticas. |
| SEO | Metadatos del `head`, indexación y problemas heurísticos, bajo demanda. |
| Rendimiento | Core Web Vitals de laboratorio valoradas con los umbrales de web.dev. |
| Accesibilidad | Ejecutar la [auditoría](/es/docs/review#auditar-accesibilidad-y-maquetacion) del espacio, filtrar hallazgos, resaltar un elemento, proponer una comprobación, probar simulaciones. |
| Comparar | Leer un componente en todos los miembros de un [grupo responsive](/es/docs/review#grupos-responsive). |

## El menú del espacio

El botón **…** de cada panel abre el menú del espacio:

- **Sesión**: conectar una sesión importada de tu navegador o desconectarla
  ([Sesiones](/es/docs/sessions)).
- Capas de **Canopy**: cuadrícula, reglas de página, rayos X y anotaciones ([Canopy](/es/docs/canopy)).
- **Control manual**: haz clic y escribe tú en la página, por ejemplo para iniciar sesión en un
  [perfil de QA](/es/docs/supervision#perfiles-de-qa).
- **Cerrar espacio**.

**Grupo responsive**, en la barra del espacio de trabajo, abre la misma página en paneles de
móvil, tableta y escritorio a la vez.

## Ajustes

El engranaje abre **Ajustes**: una lista de secciones con buscador a la izquierda y los ajustes a
la derecha. **Esc** o un clic fuera lo cierran.

| Sección | Qué ajustas |
| --- | --- |
| Apariencia | Tema (sistema, claro, oscuro) e idioma (español, inglés). |
| Ventana | El monitor en el que se abre la ventana y la distribución del mosaico. |
| Viewports | Los preajustes de móvil, tableta y escritorio de los grupos responsive. |
| Agentes | Conectar un agente y pausar, reanudar o revocar los clientes conectados. |
| Perfiles de QA | Crear perfiles con nombre, abrir un espacio en uno, borrarlos. |
| Sesiones | El perfil de navegador por defecto para importar cookies. |
| Grabaciones y capturas | Las carpetas de salida y el formato de grabación por defecto. |
| Datos y archivos | Los límites de los adjuntos (subidas) y las carpetas de archivos de estado, HAR y trazas. |
| Informes | Marcas del informe de QA portátil: logos, colores, cuentagotas, comprobación de contraste. |
| Atajos de teclado, Acerca de | La lista de atajos, la versión y los créditos. |

Los ajustes se guardan en `~/.config/nautaz` (`desktop.json`, `artifacts.json`, `viewports.json`…).
`NAUTAZ_THEME=light|dark` fuerza el tema durante una sesión.

## Conectar mi agente

Sin espacios abiertos, el espacio de trabajo vacío ofrece **Conectar mi agente**, un asistente de
tres pasos (elegir el agente, configurar, verificar). También está en Ajustes › Agentes. Consulta
[Conectar tu agente](/es/docs/connect).

## Atajos de teclado

| Teclas | Acción |
| --- | --- |
| Ctrl+J | Mostrar u ocultar el inspector |
| Ctrl+B | Plegar la lista de espacios |
| Ctrl+Shift+F | Enfocar el espacio seleccionado, o volver |
| Esc | Cerrar Ajustes, o volver a la vista general |
| Ctrl+1 … Ctrl+6 | Pestañas del inspector |
| Alt+↑ / Alt+↓ | Espacio anterior o siguiente |

El teclado nunca llega a las páginas, salvo que actives el **Control manual** de un espacio.

## Monitor de apertura

En X11, `--monitor` acepta el nombre de un conector (`HDMI-1-0`, `DP-1`), `primary` o `cursor`; la
variable `NAUTAZ_MONITOR` y la elección guardada en Ajustes funcionan igual, en ese orden.
`nautaz cli capabilities` lista los monitores en `window.monitors`. En Wayland la opción se
ignora.
