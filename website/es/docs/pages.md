---
title: Leer y actuar en una página
description: El ciclo observar, actuar y verificar de Nautaz — snapshots y refs, find, text y meta, esperas, entrada por ref o localizador, planes, frames, diálogos, ventanas emergentes, descargas y subidas.
---

# Leer y actuar en una página

Los agentes trabajan en un ciclo: **observar** la página con órdenes estructuradas, **actuar** por
ref y **verificar** con una espera o una aserción. Para orientarse no hacen falta capturas; son
para preguntas visuales. Los ejemplos usan `nautaz cli`; por MCP las mismas órdenes son acciones
de `observe`, `act` y `run`.

## Lo más barato primero

| Pregunta | Pregúntale a Nautaz |
| --- | --- |
| ¿Dónde estoy? ¿Cargó o falló? | `status` (URL, título, `phase`, eventos de navegación, diálogo pendiente) |
| ¿Qué puedo pulsar o rellenar? | `snapshot` con `mode:"ax"` e `interactiveOnly:true` |
| ¿Está el elemento X, cuántos hay, se ve? | `find` con un localizador |
| ¿Qué dice la página? | `text` (texto plano o Markdown, paginado) |
| El marcado exacto de un bloque | `html` con un `selector` y `strip` |
| SEO y metadatos del `head` | `meta` |
| ¿Funcionó mi acción? | `expect` del resultado, o `wait` de una condición |
| ¿Por qué falla? | `console` (`level:"error"`), `resources` (`summaryOnly`), `activity` |
| Varios pasos conocidos | un `plan` |

## Snapshots y refs

```bash
nautaz cli snapshot '{"space":"SP","mode":"ax","interactiveOnly":true}'
```

Cada nodo tiene una **ref** (`r12`, o `f3:r12` dentro de un frame de otro origen), un `role`, un
nombre accesible (`name`) y sus `states`. Una ref está ligada al propio elemento: vale mientras
el elemento exista, cambie lo que cambie en la página. Si el elemento se elimina, se sustituye o
la página navega, usar la ref responde `STALE_REFERENCE` y no se envía nada: toma un snapshot
nuevo. Añade `revision` solo si quieres el modo estricto (cualquier cambio del DOM invalida la
ref).

| Opción | Uso |
| --- | --- |
| `mode` | `dom` (por defecto) o `ax` (el árbol de accesibilidad de Chromium, mismas refs). |
| `interactiveOnly` | Solo lo que se puede accionar. |
| `scopeRef`, `scope`, `role`, `text` | Acota el snapshot a una región o a un tipo de nodo. |
| `delta:true`, `since` | Solo lo que cambió desde un `snapshotId` anterior (un 2–6 % de un snapshot completo). |
| `crossOriginFrames:true` | Lee también los iframes de otro origen. |
| `includeValues`, `valueMaxChars` | Valores de los campos; los sensibles siempre salen `[redacted]`. |

## Encontrar un elemento

`find` cuesta alrededor de un 1 % de un snapshot y no necesita *lease*:

```bash
nautaz cli find '{"space":"SP","locator":{"role":"button","name":"Sign in"}}'
```

Un **localizador** es exactamente uno de `{ref}`, `{role, name?, exact?}`, `{name}`, `{text}` o
`{selector}` (CSS, atraviesa shadow roots abiertos e iframes del mismo origen). Por defecto los
nombres coinciden exactamente tras normalizar los espacios; `exact:false` los convierte en
subcadenas sin distinguir mayúsculas. Los mismos localizadores sirven para `expect`, `audit` y
Gherkin.

## Leer texto, HTML y metadatos

```bash
nautaz cli text '{"space":"SP","format":"markdown"}'
nautaz cli html '{"space":"SP","selector":"main article","strip":true}'
nautaz cli meta '{"space":"SP"}'
```

`text` pagina el contenido largo con un `cursor` y deja fuera los secretos; `html` devuelve un
bloque con los valores sensibles y las URL redactados; `meta` lista título, canónica, robots,
Open Graph, JSON-LD, hreflang y `issues` heurísticos.

## Esperar

`navigate` vuelve en cuanto empieza la navegación. Acompaña cada cambio de una espera:

```bash
nautaz cli wait '{"space":"SP","condition":{"kind":"load"}}'
nautaz cli wait '{"space":"SP","condition":{"kind":"text","text":"Guardado"},"timeoutMs":5000}'
nautaz cli wait '{"space":"SP","condition":{"kind":"role","role":"alert","name":"Contraseña incorrecta"}}'
nautaz cli wait '{"space":"SP","condition":{"kind":"networkQuiet","idleMs":500}}'
```

Condiciones: `load` (el evento load y el primer fotograma pintado), `domReady`, `selector`,
`text`, `role`, `url`, `networkQuiet` y `all` (hasta 8 juntas). Una condición que no se cumple en
`timeoutMs` (hasta 30 s) responde `WAIT_TIMEOUT`. Para comprobar un resultado en lugar de
esperarlo, usa [`expect`](/es/docs/assertions).

## Actuar

```bash
nautaz cli fill '{"space":"SP","ref":"r3","text":"agent@example.test"}'
nautaz cli click '{"space":"SP","ref":"r6"}'
nautaz cli click '{"space":"SP","locator":{"role":"button","name":"Sign in"}}'
nautaz cli press '{"space":"SP","key":"Enter"}'
nautaz cli select '{"space":"SP","ref":"r8","label":"España"}'
nautaz cli scrollTo '{"space":"SP","ref":"r20"}'
```

Actuar por ref desplaza el elemento hasta la vista y comprueba que nada lo tapa: un elemento
tapado responde `TARGET_OBSCURED` con lo que lo cubre, y no se envía nada. `click`, `hover`,
`scrollTo` y `drag` aceptan también un `locator`; debe coincidir con exactamente un elemento
visible (`ELEMENT_NOT_FOUND` lista nombres cercanos, `AMBIGUOUS_ELEMENT` lista candidatos).

| Órdenes | Notas |
| --- | --- |
| `click`, `hover`, `drag`, `mouseMove`, `wheel` | Botones, doble y triple clic, modificadores. |
| `type`, `fill`, `clear`, `press` | `type` inserta en el cursor, `fill` sustituye el valor. Los caracteres de control se rechazan (`USE_PRESS`): envía `press Enter` o `Tab`. |
| `select` | Una opción de un `<select>` por `value` o `label`, sin la ventana nativa. |
| `scrollTo`, `scrollBy` | Hasta una ref, un borde o unas coordenadas; la Y positiva va hacia abajo. |
| `touch` | Eventos táctiles reales: `tap`, `longPress`, `swipe`, `pinch`. |
| `navigate`, `back`, `forward`, `reload` | Solo http y https. |

## Varios pasos en una llamada: plan

Un `plan` ejecuta hasta 64 pasos tipados en un solo viaje, se para en el primer error por defecto
y acepta variables:

```bash
nautaz cli plan '{"space":"SP","steps":[{"op":"navigate","url":"http://127.0.0.1:8765/"},{"op":"wait","condition":{"kind":"load"}},{"op":"find","locator":{"role":"button","name":"Sign in"}},{"op":"expect","assert":{"kind":"title","title":"Demo"}}]}'
```

`ok:true` solo significa que el plan se ejecutó: lee `completed`, `planError` y cada
`steps[].ok`. Las variables se escriben `${nombre}`; los valores cuyo nombre parece secreto
(`password`, `token`, `pin`…) se redactan en toda salida. Hay pasos para cada acción de entrada,
`wait`, `snapshot`, `find`, `text`, `screenshot`, `pdf`, `expect`, `route`, `emulation` y
`audit`. No hay ramas ni bucles: para eso, escribe un script con la CLI o usa el cliente de Python
de la skill.

## Frames, diálogos, ventanas emergentes y archivos

- **Frames**: los iframes del mismo origen y el shadow DOM abierto se leen y se accionan como la
  página principal. Los iframes de otro origen necesitan `crossOriginFrames:true`; sus refs son
  del tipo `f3:r12`. `frames` lista el árbol de frames.
- **Diálogos**: `alert`, `confirm` y `prompt` bloquean la página (`status.dialog`; las lecturas
  responden `DIALOG_OPEN`) hasta que respondas:
  `nautaz cli dialog '{"space":"SP","action":"accept","promptText":"Ada"}'`. `policy` con
  `dialogs:"accept"` o `"dismiss"` los responde solo.
- **Ventanas emergentes**: `window.open` y `target=_blank` abren un espacio hijo por defecto;
  `policy` con `popups:"sameSpace"` o `"block"` lo cambia.
- **Descargas**: denegadas hasta que `policy` ponga `downloads:"allow"`; los archivos caen en
  `<descargas>/<espacio>/` con su SHA-256.
- **Subidas**: `upload` prepara el siguiente selector de archivos con archivos de la carpeta de
  subidas y luego pulsas el campo de archivo. Nunca se abre un diálogo del sistema.
- **Banners de cookies**: nunca se tocan salvo que envíes `consent`; mejor `reject`.

La lista completa de órdenes y parámetros está en
[`references/commands.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/commands.md)
(en inglés).
