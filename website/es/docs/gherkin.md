---
title: Pruebas Gherkin
description: Escribe pruebas de extremo a extremo como archivos Gherkin en español o inglés y ejecútalas con Chromium real mediante nautaz gherkin.
---

# Pruebas Gherkin

`nautaz gherkin` ejecuta un archivo `.feature` contra la ventana o el daemon que tenga el socket.
Los pasos son un vocabulario cerrado de frases tipadas en español e inglés (Cucumber
Expressions): cada paso coincide exactamente con una definición o falla con un error preciso. No
interviene ningún modelo durante la ejecución, así que es determinista.

## Una característica pequeña

Esta característica prueba la página de acceso de [primeros pasos](/es/docs/quick-start#_0-una-pagina-para-probar):

```gherkin
# language: es
Característica: Acceso

  Escenario: Una persona entra con su email
    Dado un espacio limpio de 1280 por 800
    Y navego a "/"
    Entonces el título es "Demo"
    Cuando completo el campo "Email" con "agent@example.test"
    Y pulso el botón "Sign in"
    Entonces la URL contiene "/done.html"
    Y aparece "Signed in"
```

Los elementos se buscan por rol y nombre accesible (`el botón "Sign in"`, el campo `"Email"`), como
los ven las personas y los lectores de pantalla. Sin la primera línea, el archivo se lee en
inglés (`Given`, `When`, `Then`).

## Ejecútala

```bash
nautaz gherkin acceso.feature --dry-run                                  # resuelve cada paso, sin navegador
nautaz gherkin acceso.feature --base-url http://127.0.0.1:8765           # contra la ventana o el daemon
nautaz gherkin acceso.feature --base-url http://127.0.0.1:8765 --json-report report.json --junit report.xml
```

| Código de salida | Significado |
| --- | --- |
| 0 | Todos los escenarios pasaron (`--dry-run`: todos los pasos se resolvieron). |
| 1 | Falló un paso o un escenario. |
| 2 | No se pudo ejecutar: archivo u opción incorrectos, o no hay daemon. |

## Encuentra la frase correcta

```bash
nautaz gherkin --list-steps                           # el vocabulario completo en JSON
nautaz gherkin suggest 'pulso el boton "Entrar"'      # los pasos más parecidos a un texto
```

Un paso desconocido falla con `UNKNOWN_STEP` y hasta tres sugerencias. Cada proyecto puede añadir
sus propias frases como alias de pasos existentes con `--steps steps.nautaz.json`.

## Secretos y URL base

```bash
nautaz gherkin login.feature --base-url http://127.0.0.1:8080 --secret PASSWORD=...
```

`--base-url` resuelve rutas relativas como `"/login"`. Un paso como
`completo el campo "Password" con el secreto "PASSWORD"` escribe el valor de
`--secret PASSWORD=…` (o de la variable `NAUTAZ_SECRET_PASSWORD`), y ese valor se redacta en
todos los informes y registros.

El vocabulario completo, las tablas, los DocStrings, las etiquetas y los informes están en
[`references/gherkin.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/gherkin.md)
(en inglés).
