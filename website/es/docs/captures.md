---
title: Capturas, PDF y vídeo
description: Captura un espacio como PNG (viewport, página completa, elemento o recorte), imprime el documento entero a PDF con sus estilos de impresión y graba un vídeo con el cursor y las acciones del agente.
---

# Capturas, PDF y vídeo

Las capturas van a las carpetas que elijas (`artifacts setDirs`, Ajustes › Grabaciones y
capturas), por defecto dentro de `~/.local/share/nautaz/artifacts`. Los agentes deberían
orientarse con snapshots y `find`; las capturas responden preguntas visuales y dejan constancia.

## Capturas de pantalla

```bash
nautaz cli screenshot '{"space":"SP"}'                                   # el viewport
nautaz cli screenshot '{"space":"SP","mode":"fullPage"}'
nautaz cli screenshot '{"space":"SP","mode":"element","ref":"r12"}'
nautaz cli screenshot '{"space":"SP","mode":"clip","clip":{"x":0,"y":0,"width":320,"height":200},"cursor":true}'
```

El resultado trae la ruta (`path`) del PNG. `fullPage` une franjas desplazadas, así que las
cabeceras fijas pueden repetirse y el contenido diferido puede faltar. `cursor:true` dibuja el
cursor del agente; `hideOverlays` oculta las marcas de Canopy. Las capturas son solo PNG, de hasta
8192 px por lado.

Para capturar el resultado de una acción, lee `status.frameGeneration` antes de actuar y pasa
`minGeneration` (ese valor + 1): un fotograma más antiguo responde `STALE_FRAME`. Por MCP,
`observe screenshot` con `inline:true` devuelve además la propia imagen.

## PDF

```bash
nautaz cli pdf '{"space":"SP"}'                                                  # A4, estilos de impresión
nautaz cli pdf '{"space":"SP","paper":"Letter","landscape":true,"margins":"none"}'
nautaz cli pdf '{"space":"SP","media":"screen","pageRanges":"1-2","headerFooter":true}'
```

`pdf` imprime el documento entero con el sistema de impresión de Chromium, así que se aplican las
reglas `@media print` y `@page` de la página; `media:"screen"` lo imprime como se ve en pantalla.
El resultado trae `path`, `pages`, `bytes` y `sha256`. Imprimir dispara los manejadores
`beforeprint`/`afterprint` de la página, así que necesita el *lease* si el espacio está
reservado.

## Vídeo

```bash
nautaz cli record '{"space":"SP","action":"start"}'
# … el agente trabaja …
nautaz cli record '{"space":"SP","action":"stop"}'
nautaz cli record '{"space":"SP","action":"start","format":"mp4"}'
nautaz cli record '{"space":"SP","action":"start","codec":"h264"}'          # necesita el ffmpeg de tu sistema
```

- El vídeo muestra el **cursor** del agente deslizándose hasta cada objetivo, ondas en los clics,
  trazos de arrastre, flechas de desplazamiento, marcas táctiles y un rótulo para teclas y
  escritura. El texto escrito en un campo sensible o que contiene un secreto aparece como `•••`.
  `cursor:false` y `actions:false` los quitan.
- Formatos: WebM (VP8 por defecto, o VP9) y MP4 (VP9 integrado, o H.264 con el `ffmpeg` de tu
  sistema; sin él, `RECORDING_CODEC_UNAVAILABLE`).
- Las grabaciones duran 30 minutos por defecto y hasta 2 horas (tiempo real), 1 GiB por defecto.
  Las pausas sin actividad se recortan (`idle:"keep"` las conserva), y `stop` graba 2 segundos más
  para que se vea la última acción (`tailMs`).
- `stop` devuelve `path`, la duración, los contadores y el `sha256`. Hasta 2 grabaciones a la
  vez, de hasta 1920 × 1080.
- Los paquetes de Linux incluyen la grabación; la compilación de Windows todavía no
  (`RECORDING_UNAVAILABLE`).

Combina `record` con los [resaltados y notas](/es/docs/canopy#cuadriculas-reglas-y-anotaciones) de
Canopy para un recorrido guiado. Por MCP, grabar es `inspect` con `action:"record"`.

## Uso de disco

```bash
nautaz artifacts usage
nautaz artifacts prune --max-age-hours 24 --dry-run
```

Cada tipo de salida tiene una cuota (`QUOTA_EXCEEDED` cuando se llena). Nada se borra
automáticamente, y `prune` nunca borra tus referencias visuales ni tus propios archivos.
