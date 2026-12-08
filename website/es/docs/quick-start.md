---
title: Guía rápida
description: Abre un espacio, navega, lee la página como un snapshot con refs, rellena y haz clic por ref, comprueba el resultado con expect y haz una captura, todo desde la CLI de Nautaz.
---

# Guía rápida

Esta página maneja una pequeña página de acceso desde una terminal con `nautaz cli`. Los agentes
usan las mismas órdenes por [MCP](/es/docs/agents). Arranca antes la ventana (`nautaz`) o el
daemon (`nautaz serve --headless &`); consulta [Instalación](/es/docs/installation).

Cada llamada es `nautaz cli MÉTODO 'PARÁMETROS_JSON'` e imprime una línea JSON con `"ok":true` y
un `result`, o `"ok":false` y un `error` con su `code`.

## 0. Una página para probar

Bastan dos archivos estáticos y el servidor web de Python:

```bash
mkdir demo
echo '<!doctype html><title>Demo</title><form action="/done.html"><label>Email <input name="email" type="email"></label> <button>Sign in</button></form>' > demo/index.html
echo '<!doctype html><title>Done</title><h1>Signed in</h1>' > demo/done.html
python3 -m http.server 8765 -b 127.0.0.1 -d demo &
```

## 1. Abre un espacio

```bash
nautaz cli capabilities          # "engine":"cef"; window.present:true si la ventana tiene el socket
SP=$(nautaz cli space.create '{}' | python3 -c 'import json,sys; print(json.load(sys.stdin)["result"]["space"])')
```

`space.create` devuelve el id de un espacio nuevo y aislado; el resto de la página lo guarda en
`$SP`.

## 2. Navega y espera

```bash
nautaz cli navigate '{"space":"'"$SP"'","url":"http://127.0.0.1:8765/"}'
nautaz cli wait '{"space":"'"$SP"'","condition":{"kind":"load"}}'
```

`navigate` responde en cuanto empieza la navegación; `wait` espera hasta que se cumple la
condición (`load`, `text`, `selector`, `role`, `url`, `networkQuiet`…) o responde `WAIT_TIMEOUT`.

## 3. Lee la página: snapshot y refs

```bash
nautaz cli snapshot '{"space":"'"$SP"'","mode":"ax","interactiveOnly":true}'
```

El resultado lista lo que puedes accionar. Cada nodo tiene una `ref`, su `role` y su nombre
accesible `name` (resumido aquí):

```jsonc
{"nodes":[{"ref":"r1","role":"textbox","name":"Email","editable":true, …},
          {"ref":"r2","role":"button","name":"Sign in", …}],
 "count":2, "snapshotId":"1:1", …}
```

Usa las refs de tu último snapshot. Una ref vale mientras su elemento exista; si desaparece
recibes `STALE_REFERENCE`: haz un snapshot nuevo. Para buscar un solo elemento, `find` cuesta
mucho menos que un snapshot:

```bash
nautaz cli find '{"space":"'"$SP"'","locator":{"role":"button","name":"Sign in"}}'
```

## 4. Actúa por ref

```bash
nautaz cli fill '{"space":"'"$SP"'","ref":"r1","text":"agent@example.test"}'
nautaz cli click '{"space":"'"$SP"'","ref":"r2"}'
```

Usa las refs que devolvió tu snapshot. Al actuar por ref, el elemento se desplaza a la vista y se
comprueba que nada lo tapa (`TARGET_OBSCURED`) antes de enviar la entrada.

## 5. Comprueba el resultado con expect

`expect` hace una aserción y la reintenta hasta que se cumple o se acaba `timeoutMs`:

```bash
nautaz cli expect '{"space":"'"$SP"'","assert":{"kind":"url","url":"/done.html","match":"contains"},"timeoutMs":10000}'
nautaz cli expect '{"space":"'"$SP"'","assert":{"kind":"text","text":"Signed in"}}'
```

Si falla, responde `EXPECT_FAILED` con `expected`, `actual` y, en las aserciones sobre
elementos, los `candidates` más parecidos. Otros tipos: `title`, `count`, `state`, `value`,
`attribute` y `screenshot` (comparación visual con una referencia guardada).

## 6. Captura

```bash
nautaz cli screenshot '{"space":"'"$SP"'","mode":"fullPage"}'
```

El resultado trae la ruta (`path`) del PNG en la carpeta de artefactos. Los agentes deben
navegar con snapshots, `find` y `expect`; las capturas son para preguntas visuales.

## 7. Varios pasos en una llamada

Un `plan` ejecuta hasta 64 pasos en una sola ida y vuelta y, por defecto, se detiene en el
primer error:

```bash
nautaz cli plan '{"space":"'"$SP"'","steps":[{"op":"navigate","url":"http://127.0.0.1:8765/"},{"op":"wait","condition":{"kind":"load"}},{"op":"expect","assert":{"kind":"title","title":"Demo"}}]}'
```

## 8. Limpia

```bash
nautaz cli space.close '{"space":"'"$SP"'"}'
nautaz cli shutdown              # detiene el daemon (o cierra la ventana)
```

La lista completa de órdenes, con cada parámetro y límite, está en
[`references/commands.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/commands.md)
(en inglés).

## Siguientes pasos

- [Conectar tu agente](/es/docs/connect) para que maneje Nautaz por MCP.
- [Leer y actuar en una página](/es/docs/pages): snapshots, localizadores, esperas y planes a fondo.
- [Aserciones y comparación visual](/es/docs/assertions) y [Pruebas Gherkin](/es/docs/gherkin).
