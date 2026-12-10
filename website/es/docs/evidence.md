---
title: Evidencia e informes de QA
description: Registra lo que pasó en un espacio como una línea de tiempo de evidencia y exporta un informe de QA portátil — una página HTML sin red con reproducción, un caso de prueba repetible, diagnóstico, CTRF y SARIF, redactado para compartir y con tu marca.
---

# Evidencia e informes de QA

La evidencia registra lo que hizo un agente en un espacio. Al exportarla se convierte en un
informe de QA portátil: un solo archivo HTML que cualquiera puede abrir sin red y sin Nautaz.

## Grabar una sesión

```bash
nautaz cli evidence '{"space":"SP","action":"start","captureFrames":true}'
# … el agente o la prueba hacen su trabajo …
nautaz cli evidence '{"space":"SP","action":"stop"}'
nautaz cli evidence '{"space":"SP","action":"export"}'
```

Mientras está activa, la evidencia registra cada orden sobre el espacio (con los argumentos
redactados), los eventos de la página, los errores de consola y, con `captureFrames`, un
fotograma tras cada cambio. Con `captureSnapshots:true` guarda además, tras cada cambio, el
texto visible de la página y sus controles (rol y nombre accesible, nunca valores de
formulario). El texto escrito, las respuestas a `prompt`, las variables de los planes, los
tokens de *lease* y los valores sensibles de las URL nunca se guardan.

`export` escribe `<artifacts>/evidence/<sesión>/`:

| Archivo | Qué es |
| --- | --- |
| `report.html` | El informe de QA portátil (o `report.zip` por encima de 20 MiB). |
| `ctrf-report.json` | Los resultados en CTRF 0.3.0 para los paneles de CI. |
| `report.sarif` | SARIF 2.1.0, si la sesión tiene hallazgos de auditoría. |
| `timeline.json`, `index.html`, `frames/` | La línea de tiempo en bruto, un visor estático y los fotogramas. |

## El informe de QA portátil

`report.html` es autocontenido: se abre con doble clic, no carga nada de la red, tiene una
política de seguridad de contenido estricta y nunca vuelve a ejecutar la sesión. Incluye:

- **Resumen y condiciones**: viewport, emulación, red, los pasos que pasaron y fallaron.
- **Pasos y aserciones**, con las diferencias visuales de las comparaciones de capturas
  fallidas.
- **Hallazgos** de las auditorías, con sus referencias WCAG.
- **Reproducción**: los pasos, los eventos de la página y los errores de consola en sus tiempos
  grabados, con los fotogramas de antes y después de cada momento (anterior/siguiente,
  reproducir a 1–8×, una barra de tiempo) y tres pestañas por paso: **Página** (el texto y los
  controles que guarda `captureSnapshots`), **Red** (las peticiones que empezó el paso) y
  **Consola** (sus errores); una pestaña vacía dice por qué. ← y → pasan de un paso a otro, y
  `report.html#paso-7` abre el informe en el paso 7. Solo muestra la evidencia; nunca toca el
  sitio probado.
- **Caso repetible**: la sesión como característica Gherkin y como plan tipado, hasta el primer
  fallo. El texto escrito siempre es un marcador `${secret_…}`. Escribe los archivos con
  [`nautaz gherkin promote`](/es/docs/gherkin#convertir-una-sesion-grabada-en-una-prueba). El
  mismo caso como `.spec.ts` de Playwright lleva un botón Copiar.
- **Diagnóstico**: una cascada de red en un único eje de tiempo (fases de conexión, espera y
  descarga cuando el navegador las expone), cada petición y error de consola enlazados a su paso,
  y las métricas de laboratorio de la ejecución. `export` con `compare` y el id de una sesión
  anterior añade la diferencia entre las dos ejecuciones.
- **Consola, red y fotogramas**, con filtros por espacio, gravedad, tipo y texto libre, y
  gráficos que también tienen vista de tabla.

Los estados son `pass`, `fail`, `review` (decide una persona), `unsupported` y `skipped`. Los
informes están en inglés o español (`locale`).

## Compártelo con seguridad

El perfil `share`, el de por defecto, redacta los secretos conocidos (valores escritos, variables
sensibles de los planes, tokens de las URL, cabeceras de las rutas; en crudo, codificados en URL y
en base64), los nombres de archivo y las rutas locales. **Los píxeles no se redactan**, así que
revisa los fotogramas antes de enviar un informe:

```bash
nautaz cli evidence '{"space":"SP","action":"exportPreview","format":"html","locale":"es"}'
nautaz cli evidence '{"space":"SP","action":"export","format":"html","locale":"es","expect":"<manifestHash>","exclude":["frame-000004"]}'
```

1. `exportPreview` lista cada fotograma e imagen con un id y un `manifestHash`, y no escribe nada.
2. Exporta con las **mismas opciones**, más `expect` (el hash) y `exclude` para los fotogramas
   que muestran algo privado. Si algo cambió desde la vista previa, la exportación se niega con
   `EXPORT_CHANGED` en lugar de escribir otra cosa.
3. Entrega `report.html` (o `report.zip`) y `ctrf-report.json`.

`sections` oculta partes del informe (`{"network":false}`, `{"replay":false}`…), y
`profile:"full"` conserva los nombres de archivo y las rutas para uso propio.

## Marcas

Los informes llevan la marca de Nautaz en claro y oscuro, o una marca tuya: logos del emisor y
del destinatario, colores, pie e idioma. Los colores sin contraste suficiente se ajustan y se
avisa.

```bash
nautaz cli artifacts '{"action":"setReportBrand","id":"acme","brand":{"name":"Acme QA","issuer":{"name":"Acme Corp","url":"https://acme.example"},"colors":{"primary":"#0055AA"},"footer":"Confidencial","locale":"es"}}'
nautaz cli artifacts '{"action":"reportBrands"}'
nautaz cli evidence '{"space":"SP","action":"export","brand":"acme"}'
```

Gestiona las marcas en Ajustes › **Informes** (añadir, duplicar, borrar, usar por defecto, logos
con el selector de archivos del sistema, un selector de color con cuentagotas que toma un color
de una página del mosaico y la comprobación de contraste en vivo) o con las acciones de
`artifacts` `setReportBrand`, `setDefaultReportBrand` y `deleteReportBrand`. Sin `brand` se aplica
la marca guardada por defecto y, si no hay, la de Nautaz. Por MCP un agente puede listar las
marcas y exportar con una guardada, no cambiarlas.

## Actividad y diagnóstico sin evidencia

Aun sin evidencia, cada espacio conserva un historial corto:

```bash
nautaz cli activity '{"space":"SP","limit":30}'               # órdenes respondidas y eventos de la página
nautaz cli console '{"space":"SP","level":"error"}'
nautaz cli resources '{"space":"SP","summaryOnly":true}'
nautaz cli memory '{}'                                         # RAM de la aplicación y por espacio
```

`activity` nunca lleva parámetros; es el registro que muestra la pestaña Actividad de la ventana.
