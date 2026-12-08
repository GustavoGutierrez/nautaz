---
title: Revisión responsive y auditorías
description: Revisa una página en móvil, tableta y escritorio a la vez con grupos de revisión, audita accesibilidad y maquetación por viewport, simula preferencias de las personas y convierte los hallazgos en comprobaciones repetibles.
---

# Revisión responsive y auditorías

Abre la misma página en varios dispositivos a la vez, audita cada uno, pruébala con preferencias
simuladas y guarda cada defecto que encuentres como una comprobación que falla hasta que se
corrige.

## Grupos responsive

Un grupo abre de 2 a 4 espacios a la vez con viewports distintos. El primero dirige:

```bash
nautaz cli group '{"action":"create","presets":["mobile","tablet","desktop"],"url":"https://example.com/"}'
nautaz cli group '{"action":"sync","group":"g1","scroll":true,"navigation":true}'
nautaz cli group '{"action":"navigate","group":"g1","url":"https://example.com/precios"}'
nautaz cli group '{"action":"status","group":"g1"}'
nautaz cli group '{"action":"dissolve","group":"g1","close":true}'
```

| Preajuste | Viewport |
| --- | --- |
| `mobile` | 390 × 844, DPR 3, táctil |
| `tablet` | 820 × 1180, DPR 2, táctil |
| `desktop` | 1440 × 900, DPR 1 |

- Los preajustes son tuyos (Ajustes › Viewports, o `group setPreset`); un preajuste también puede
  ser un `{width, height, dpr, touch}` directo.
- **Sincronizar el scroll** (opcional) mantiene a todos los miembros en la misma sección: el
  elemento con un `id` único más cercano a la parte superior y su desplazamiento, o si no la misma
  fracción de scroll. **Sincronizar la URL** repite una navegación en los demás miembros. Nada
  rebota.
- La capacidad se comprueba antes: por encima del límite de 8 espacios, `SPACE_LIMIT` dice
  cuántos caben y no se abre nada. Un miembro con el *lease* de otro agente se salta, nunca se
  mueve.
- En la ventana, **Grupo responsive** abre los tres preajustes con un clic; los miembros quedan
  juntos en el mosaico con una barra para alternar scroll, URL y modo independiente o
  sincronizado.
- Por MCP: `workspace` con `action:"group"` (create, list, status, dissolve, presets) y `act` con
  `action:"group"` (navigate, sync, update).

## Auditar accesibilidad y maquetación

`audit` es de solo lectura y no necesita *lease*:

```bash
nautaz cli audit '{"space":"SP"}'
nautaz cli audit '{"space":"SP","rules":["contrast.text","img.alt"],"includePasses":true}'
nautaz cli audit '{"space":"SP","scope":{"selector":"form#checkout"},"crossOriginFrames":true}'
```

| Regla | WCAG | Comprueba |
| --- | --- | --- |
| `name.interactive` | 4.1.2 | Botones, enlaces y widgets tienen nombre accesible. |
| `img.alt` | 1.1.1 | Las imágenes informativas tienen texto alternativo. |
| `form.label` | 1.3.1, 3.3.2, 4.1.2 | Los campos de formulario tienen etiqueta (solo un placeholder falla). |
| `overflow.document` | 1.4.10 | El documento no es más ancho que el viewport. |
| `overflow.element` | 1.4.10 | Elementos que sobresalen de los bordes del viewport. |
| `contrast.text` | 1.4.3 | El texto sobre colores sólidos llega a 4,5:1 (3:1 en texto grande). |

Cada hallazgo es `pass`, `fail`, `review` (aplica pero no se puede decidir de forma automática,
como un texto sobre un degradado) o `unsupported`, con la regla, un localizador estable, el
motivo, lo observado y lo esperado, y una **huella** (*fingerprint*) que no cambia entre
ejecuciones. El mismo defecto en otro viewport es otro hallazgo, así que audita cada viewport en
su propio espacio (un grupo lo hace por ti). `coverage` lista lo que no se auditó, como los
iframes de otro origen sin `crossOriginFrames:true`.

::: warning Comprobaciones automáticas parciales
Una auditoría detecta defectos comunes y calculables. No es una declaración de conformidad con
WCAG: los hallazgos `review` y todo lo que una comprobación automática no ve siguen necesitando a
una persona.
:::

En la ventana, la pestaña **Accesibilidad** del inspector audita el espacio seleccionado, filtra
por estado, regla y texto, muestra la cobertura, resalta el elemento de un hallazgo, propone una
comprobación y abre la evidencia. **Comparar** lee un componente en todo el grupo.

## Simulaciones

Revisa la página como la ven personas con otros ajustes:

```bash
nautaz cli emulation '{"space":"SP","colorScheme":"dark","reducedMotion":"reduce"}'
nautaz cli emulation '{"space":"SP","forcedColors":"active","visionDeficiency":"deuteranopia"}'
nautaz cli emulation '{"space":"SP","clear":["visionDeficiency"]}'
```

| Campo | Tipo |
| --- | --- |
| `colorScheme`, `reducedMotion`, `contrast`, `reducedTransparency` | Preferencia del sitio: solo cambia lo que el sitio declara con `@media`. |
| `forcedColors` | Pintado: Chromium vuelve a pintar con la paleta del sistema. |
| `visionDeficiency` (`blurredVision`, `reducedContrast`, `achromatopsia`, `deuteranopia`, `protanopia`, `tritanopia`) | Pintado: un filtro sobre toda la página. |

`clear` quita una simulación y conserva las demás; `reset:true` lo quita todo.
`capabilities.emulation.simulations` dice de qué tipo es cada una.

## Comparar un componente entre espacios

```bash
nautaz cli canopy '{"space":"MOVIL","action":"compare","spaces":["ESCRITORIO"],"read":"style","selector":".cta","properties":["font-size"]}'
```

El resultado trae el valor por espacio, las diferencias (`differences`) y qué espacios no
encontraron nada o encontraron varias coincidencias. Consulta [Canopy](/es/docs/canopy).

## Convertir un hallazgo en una comprobación

Cada hallazgo con una ubicación persistente trae `check`, un paso de plan que falla con
`EXPECT_FAILED` mientras el defecto siga ahí y pasa cuando se corrige:

```bash
nautaz cli plan '{"space":"SP","steps":[{"op":"navigate","url":"http://127.0.0.1:8765/shop"},{"op":"audit","rules":["img.alt"],"scope":{"selector":"img.hero"},"assert":true}]}'
```

`canopy style` y `canopy align` proponen comprobaciones del mismo modo (`proposedCheck`), para un
color, un tamaño de letra o una alineación. Un elemento eliminado falla con `ELEMENT_NOT_FOUND` o
`NO_MATCH`, nunca como aprobado. Por MCP, `observe` `audit` acepta `assert:true` y `run` acepta
los pasos tal como llegan.
