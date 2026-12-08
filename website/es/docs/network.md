---
title: Red, almacenamiento y scripts
description: Simula o rompe peticiones con route, frena la red o la CPU, finge una ubicación y permisos, exporta HAR y trazas de rendimiento, lee localStorage y conoce la doble llave que mantiene evaluate apagado por defecto.
---

# Red, almacenamiento y scripts

Todo lo de esta página es por espacio y en memoria: los demás espacios y tu perfil nunca se ven
afectados, y `emulation` con `reset:true` lo deshace.

## Simular o romper peticiones: `route`

Las rutas están apagadas hasta que el espacio las permite:

```bash
nautaz cli policy '{"space":"SP","routes":"allow"}'
nautaz cli route '{"space":"SP","action":"add","rule":{"url":"*/api/cart","method":"GET","fulfill":{"status":200,"contentType":"application/json","body":"{\"items\":[]}"}}}'
nautaz cli route '{"space":"SP","action":"add","rule":{"url":"*/api/orders*","times":1,"fulfill":{"status":500,"contentType":"application/json","body":"{\"error\":\"boom\"}"}}}'
nautaz cli route '{"space":"SP","action":"add","rule":{"urlRegex":"\\.(png|jpg)$","abort":"blockedbyclient"}}'
nautaz cli route '{"space":"SP","action":"list"}'
nautaz cli route '{"space":"SP","action":"clear"}'
```

| Acción | Qué ve la página |
| --- | --- |
| `fulfill` | Tu estado, tus cabeceras y tu cuerpo, sin tocar la red. `bodyFile` lee un archivo simulado (≤ 1 MiB) de la carpeta de subidas. |
| `abort` | La petición falla con un error de red (`failed`, `timedout`, `namenotresolved`…). |
| `continue` | La petición real, con las cabeceras que añadas; `{}` la deja pasar tal cual. |

Las reglas se comprueban en orden y gana la primera que coincide; `url` es un patrón glob (`*`
coincide con cualquier cosa) y `urlRegex` una expresión regular; `times` limita cuántas veces se
aplica una regla. Hasta 32 reglas. Se enrutan el `fetch` y el XHR de la página, los subrecursos,
las navegaciones y los `fetch` de los *service workers*; los saludos de WebSocket no. Las
peticiones interceptadas se marcan en `resources`, y la ventana muestra **Red simulada** en el
panel.

## Red lenta, sin conexión, CPU lenta

```bash
nautaz cli emulation '{"space":"SP","network":"slow3g"}'
nautaz cli emulation '{"space":"SP","network":{"latencyMs":300,"downloadKbps":1000,"uploadKbps":500}}'
nautaz cli emulation '{"space":"SP","network":"offline"}'
nautaz cli emulation '{"space":"SP","network":"none","cpuThrottling":4}'
```

Mientras dura la limitación, `metrics` y `trace` dicen `throttled:true`: nunca presentes esos
tiempos como reales.

## Ubicación, idioma, permisos, dispositivo

```bash
nautaz cli emulation '{"space":"SP","geolocation":{"latitude":35.6762,"longitude":139.6503,"accuracy":30},"permissions":{"geolocation":"grant"},"timezone":"Asia/Tokyo","acceptLanguage":"ja-JP,ja;q=0.9"}'
nautaz cli emulation '{"space":"SP","permissions":{"notifications":"grant","camera":"deny"}}'
nautaz cli emulation '{"space":"SP","dpr":2.0,"userAgent":"Mozilla/5.0 (Linux; Android 14) Mobile","touch":true}'
nautaz cli emulation '{"space":"SP","reset":true}'
```

Una página solo recibe las coordenadas que fijes, nunca tu ubicación real: las coordenadas
necesitan el permiso de geolocalización y el permiso necesita coordenadas. Los permisos
(geolocalización, notificaciones, cámara, micrófono, portapapeles) están denegados por defecto.
Para las simulaciones de accesibilidad (colores forzados, contraste, daltonismo…), consulta
[Revisión responsive](/es/docs/review#simulaciones).

## Exportar la red y perfilar el rendimiento

```bash
nautaz cli har '{"space":"SP","urlContains":"/api/","resourceType":"xhr"}'   # archivo HAR 1.2, sin cuerpos
nautaz cli trace '{"space":"SP","action":"start"}'
# … haz lo que quieras medir …
nautaz cli trace '{"space":"SP","action":"stop"}'                             # tareas largas, tiempo de bloqueo
nautaz cli metrics '{"space":"SP","scope":"page"}'                            # LCP, CLS, FCP, TTFB de laboratorio
```

El HAR se construye con lo que registró `resources`: URL redactadas, sin cuerpos, sin cookies. Una
traza abarca todo el navegador, así que solo hay una por proceso (`TRACE_BUSY`); abre su archivo
en Chrome DevTools › Performance o en Perfetto. Las `metrics` son números locales de laboratorio;
INP sigue sin estar disponible hasta una interacción real.

## Almacenamiento de la página

```bash
nautaz cli storage '{"space":"SP","action":"list"}'
nautaz cli storage '{"space":"SP","action":"get","keys":["theme","auth_token"]}'
nautaz cli storage '{"space":"SP","action":"set","area":"session","items":{"step":"2"}}'
nautaz cli storage '{"space":"SP","action":"indexedDb"}'
```

`localStorage` (por defecto) o `sessionStorage` (`area:"session"`) de los orígenes cargados en el
espacio. Las claves que nombran una credencial (`token`, `auth`, `session`, `password`…) y los
valores con forma de JWT salen siempre `[redacted]`, sin su longitud. IndexedDB lista bases de
datos, almacenes y recuentos, nunca valores.

## JavaScript en la página: `evaluate`

Prefiere `find`, `text`, `html`, `storage` y `expect`: cubren casi todo. `evaluate` está
**apagado por defecto** y necesita dos llaves que solo tú puedes girar:

1. Arrancar Nautaz con `--allow-evaluate` (o `NAUTAZ_ALLOW_EVALUATE=1`). Ninguna petición por el
   socket, la CLI o MCP puede activarlo.
2. Permitir el espacio: `nautaz cli policy '{"space":"SP","evaluate":"allow"}'`. MCP no puede.

```bash
nautaz serve --headless --allow-evaluate &
nautaz cli policy '{"space":"SP","evaluate":"allow"}'
nautaz cli evaluate '{"space":"SP","expression":"document.querySelectorAll(\"li\").length"}'
```

El script se ejecuta en un **mundo aislado**: comparte el DOM pero no las variables globales de la
página. Ejecutarlo en el mundo de la propia página necesita una tercera llave,
`--allow-evaluate-main-world` más `policy evaluate:"main"`. Los resultados están acotados (16 KiB
por defecto) y redactados; los scripts caducan a los 2 s por defecto (10 s como mucho). Sin las
llaves recibes `EVALUATE_DISABLED` o `POLICY_DENY`. Para que un script no llegue a terceros,
permite tu origen con una ruta `continue` y aborta todo lo demás.
