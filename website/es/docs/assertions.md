---
title: Aserciones y comparación visual
description: Comprueba resultados con expect — texto, URL, título, recuento, estado, valor, atributo y capturas frente a una referencia — en llamadas sueltas o como pasos de un plan.
---

# Aserciones y comparación visual

`expect` hace una aserción y la reintenta hasta que se cumple o se agota `timeoutMs` (5 s por
defecto, 30 s como mucho). El aprobado o el fallo se decide fuera de la página, y un fallo explica
por qué.

```bash
nautaz cli expect '{"space":"SP","assert":{"kind":"text","text":"Pedido confirmado"}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"url","url":"/checkout/done","match":"contains"},"timeoutMs":10000}'
nautaz cli expect '{"space":"SP","assert":{"kind":"value","locator":{"role":"textbox","name":"Ciudad"},"value":"Madrid"}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"count","locator":{"selector":"li.item"},"equals":3}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"state","locator":{"selector":"#spinner"},"state":"visible"},"not":true}'
```

## Tipos

| `kind` | Se cumple cuando |
| --- | --- |
| `text` | El texto visible de la página (o el de un elemento localizado) contiene el texto; `match:"exact"` para la cadena entera. |
| `url` | La URL actual coincide (`contains`, `exact`, `regex`). |
| `title` | El título del documento coincide. |
| `count` | El número de coincidencias visibles encaja en `equals`, `min` o `max`. |
| `state` | El elemento está `visible`, `hidden`, `enabled`, `disabled`, `checked`, `unchecked`, `focused` o `editable`. |
| `value` | El valor de un campo de formulario coincide. |
| `attribute` | Un atributo está presente y, si se indica, coincide con `value`. |
| `screenshot` | La captura coincide con una referencia guardada (abajo). |

`not:true` invierte cualquier tipo salvo `screenshot`. Los localizadores son los mismos que en
[`find`](/es/docs/pages#encontrar-un-elemento). Añade `crossOriginFrames:true` para buscar
también dentro de iframes de otro origen.

## Cuando falla

```jsonc
{"code":"EXPECT_FAILED","message":"expected value of {role:textbox,name:Ciudad} to equal \"Madrid\"; actual \"Madri\"",
 "reason":"mismatch","expected":{…},"actual":{"value":"Madri"},"attempts":42,"elapsedMs":5003}
```

| `reason` | Qué hacer |
| --- | --- |
| `mismatch` | Compara `expected` con `actual`. |
| `noMatch` | El localizador no encontró nada; se listan hasta 5 `candidates` del mismo rol. |
| `ambiguous` | El localizador encontró varios elementos; afínalo con los `candidates`. |
| `sizeMismatch`, `environmentMismatch` | Una captura visual de otro tamaño o de otra densidad de píxeles. |

`actual` va redactado en los campos sensibles y en los secretos escritos.

## Comparación visual con una referencia

La primera ejecución guarda la referencia; las siguientes comparan con ella:

```bash
nautaz cli expect '{"space":"SP","assert":{"kind":"screenshot","baseline":"home-hero","updateBaseline":true}}'
nautaz cli expect '{"space":"SP","assert":{"kind":"screenshot","baseline":"home-hero","maxDiffRatio":0.001,"mask":[{"x":0,"y":0,"width":300,"height":40}]}}'
```

- Los píxeles se comparan por distancia perceptual (YIQ) con un `threshold` (0,1 por defecto);
  `maxDiffPixels` o `maxDiffRatio` fijan cuántos pueden diferir.
- `mask` oculta relojes, contadores y animaciones, por ref o por rectángulo (hasta 16).
- Los píxeles de borde suavizados se ignoran por defecto (`ignoreAntialiasing:false` los cuenta).
- Si falla, Nautaz escribe `<capturas>/diffs/<id>-actual.png` y `-diff.png` (rojo = distinto,
  amarillo = suavizado e ignorado, azul = enmascarado) y devuelve sus rutas.
- Sin referencia responde `EXPECT_BASELINE_MISSING`. Actualizar una referencia necesita el
  *lease* si el espacio está reservado.
- Las referencias viven por defecto en `<capturas>/baselines`. Llévalas a tu repositorio con
  `--baselines-dir`, `NAUTAZ_BASELINES_DIR` o `artifacts setDirs`; `artifacts prune` nunca las
  borra.

## Aserciones dentro de un plan

Un plan con pasos `expect` es el cuerpo compacto y determinista de una prueba:

```bash
nautaz cli plan '{"space":"SP","steps":[{"op":"click","ref":"r6"},{"op":"expect","assert":{"kind":"url","url":"/welcome"}},{"op":"expect","assert":{"kind":"text","text":"Welcome"}}]}'
```

Un paso fallido conserva sus `details`, y `planError.code` es `EXPECT_FAILED`. Por MCP, `observe`
con `action:"expect"` comprueba una cosa y `run` acepta los mismos pasos.

## Esperas frente a aserciones

`wait` espera una condición y responde `WAIT_TIMEOUT`; `expect` comprueba un resultado y explica
el fallo. Usa `wait` para sincronizar (tras `navigate`, tras una acción que carga datos) y
`expect` para verificar lo que la prueba quiere demostrar.

## Siguientes pasos

- [Pruebas Gherkin](/es/docs/gherkin): las mismas aserciones como pasos legibles.
- [Hallazgos como comprobaciones](/es/docs/review#convertir-un-hallazgo-en-una-comprobacion):
  auditorías y estilos que fallan hasta que se corrige un defecto.
