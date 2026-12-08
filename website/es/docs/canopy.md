---
title: Herramientas de diseño Canopy
description: Canopy, las herramientas de QA de diseño integradas en Nautaz — inspeccionar y medir elementos, leer el color y la fuente reales, estilos calculados en estados forzados, alineación, rayos X, cuadrículas, reglas y anotaciones para recorridos guiados.
---

# Herramientas de diseño Canopy

Canopy es un port nativo de la extensión
[Canopy Ruler](https://chromewebstore.google.com/detail/dgohjbfgfkocmjkmmjjbahgfphflidnn) como una
sola orden `canopy`, para los agentes y para la ventana. Las lecturas son baratas, devuelven JSON
compacto y no necesitan *lease*; dibujar superposiciones necesita el *lease* si hay uno activo.

## Superposiciones seguras

Las superposiciones viven en un shadow root cerrado con `pointer-events: none`. Salen en capturas,
grabaciones y evidencia, pero nunca en `snapshot`, `text`, `html`, `meta`, `wait` ni en las refs,
y nunca interceptan un clic. `screenshot` con `hideOverlays:true` captura sin ellas. Funcionan con
CSP estricta y Trusted Types.

## Inspeccionar y medir

```bash
nautaz cli canopy '{"space":"SP","action":"inspect","selector":"#buy","highlight":true}'
nautaz cli canopy '{"space":"SP","action":"measure","from":{"ref":"r4"},"to":{"ref":"r5"},"draw":true}'
nautaz cli canopy '{"space":"SP","action":"color","x":420,"y":230}'
nautaz cli canopy '{"space":"SP","action":"font","selector":"h1"}'
```

| Acción | Responde |
| --- | --- |
| `inspect` | Modelo de caja, estilos calculados, un selector único, colores y contraste WCAG. |
| `measure` | La separación entre dos elementos o puntos, bordes, centros, solapamiento. |
| `color` | El píxel que pintó Chromium de verdad (sin superposiciones), los colores declarados y el contraste. |
| `font` | La pila declarada, la fuente usada de verdad y qué `@font-face` se eligió; si la negrita o la cursiva son sintéticas. |
| `find` | Cada coincidencia de un selector, texto o rol, numerada y resaltada. |
| `xray` | Elementos que desbordan, más anchos que la página, ocultos y de tamaño cero. |
| `cssGrid`, `breakpoints`, `viewport` | Las pistas de la cuadrícula, el rango de media activo, el viewport y el scroll. |
| `page` | Las tecnologías detectadas y la paleta de colores. |

## QA de diseño: estilos, estados y alineación

```bash
nautaz cli canopy '{"space":"SP","action":"style","selector":"input","properties":["border-radius","border"]}'
nautaz cli canopy '{"space":"SP","action":"style","selector":"button.primary","state":"hover","properties":["background-color"]}'
nautaz cli canopy '{"space":"SP","action":"align","from":{"selector":"th span"},"to":{"selector":"td"},"axis":"x"}'
```

- `style` lee el CSS calculado de cada coincidencia de una lista cerrada de propiedades; los lados
  iguales se pliegan (`"border-radius":"4px"`). `pseudo` lee `::before`, `::placeholder` y otros.
  `state` fuerza `:hover`, `:focus` y compañía solo durante la lectura: el ratón no se mueve y nada
  queda forzado.
- `align` compara un elemento con muchos (una cabecera con cada celda) o por parejas según el
  índice y devuelve el `delta` de cada uno; con una `tolerance` se convierte en un hallazgo y una
  comprobación.
- `compare` lee el mismo componente en dos a cuatro espacios a la vez
  ([Revisión responsive](/es/docs/review#comparar-un-componente-entre-espacios)).

## Cuadrículas, reglas y anotaciones

```bash
nautaz cli canopy '{"space":"SP","action":"grid","columns":12,"gutter":24,"maxWidth":1200}'
nautaz cli canopy '{"space":"SP","action":"pageRulers","on":true}'
nautaz cli canopy '{"space":"SP","action":"highlight","selector":"#cta","step":1,"label":"Abre el menú"}'
nautaz cli canopy '{"space":"SP","action":"draw","verb":"clear"}'
nautaz cli canopy '{"space":"SP","action":"reset"}'
```

`draw` añade rectángulos, elipses, flechas, líneas, notas y marcadores; `highlight` numera pasos y
sigue a su elemento; `laser` muestra un puntero pasajero. Junto con
[`record`](/es/docs/captures#video) sirven para recorridos guiados. Las marcas con `persist:true` y
un `selector` sobreviven a la navegación; `status` lista lo que está activo y `reset` lo borra.

En la ventana, cada panel muestra un distintivo con las capas de Canopy activas, y el menú **…**
las enciende y las apaga.
