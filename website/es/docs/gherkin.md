---
title: Pruebas Gherkin
description: Escribe pruebas de extremo a extremo como archivos Gherkin en español o inglés, con tablas, planes incrustados, alias del proyecto y espacios compartidos, ejecútalas con Chromium real y convierte una sesión grabada en una prueba.
---

# Pruebas Gherkin

`nautaz gherkin` ejecuta un archivo `.feature` contra la ventana o el daemon que tenga el socket.
Los pasos son un vocabulario cerrado de frases tipadas en español e inglés (Cucumber
Expressions): cada paso coincide exactamente con una definición o falla con un error preciso. No
interviene ningún modelo durante la ejecución, así que es determinista.

Los archivos son Gherkin estándar, leídos con el parser oficial de Cucumber: palabras clave en
cualquier idioma de Gherkin, `Background`, `Scenario Outline`, `Rule`, tablas y DocStrings. Lo
que es fijo es el vocabulario de pasos: no hay definiciones de paso en código, así que una
característica escrita para otro proyecto de Cucumber solo se ejecuta si sus pasos coinciden con
las frases de Nautaz o con los [alias del proyecto](#frases-del-proyecto-alias) que definas.

## Una característica pequeña

Esta característica prueba la página de acceso de la [guía rápida](/es/docs/quick-start#_0-una-pagina-para-probar):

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
los ven las personas y los lectores de pantalla, y los pasos esperan hasta 5 segundos a un
elemento que tarda en aparecer. Sin la primera línea, el archivo se lee en inglés (`Given`,
`When`, `Then`).

## Ejecútala

```bash
nautaz gherkin acceso.feature --dry-run                                  # resuelve cada paso, sin navegador
nautaz gherkin acceso.feature --base-url http://127.0.0.1:8765           # contra la ventana o el daemon
nautaz gherkin acceso.feature --base-url http://127.0.0.1:8765 --json-report report.json --junit report.xml
```

```text
Feature: Acceso
  PASS Una persona entra con su email (893 ms)
    PASS Dado un espacio limpio de 1280 por 800 (5 ms)
    PASS Y navego a "/" (341 ms)
    …
Summary: 1 scenarios, 1 passed, 0 failed, 0 skipped, 893 ms
```

Cada escenario (y cada fila de Ejemplos) se ejecuta en un espacio nuevo que se cierra al terminar.
Todos los pasos se resuelven antes de crear el espacio, así que una errata hace fallar el
escenario sin tocar el navegador.

| Código de salida | Significado |
| --- | --- |
| 0 | Todos los escenarios pasaron (también los inestables; con `--dry-run`: todos los pasos se resolvieron). |
| 1 | Falló una aserción: elemento no encontrado, `EXPECT_FAILED`, paso desconocido… |
| 2 | No se pudo empezar: archivo, opción o característica incorrectos. |
| 3 | Infraestructura: no hay daemon, motor no disponible, el renderizador se cayó. |
| 4 | Tiempo agotado: `WAIT_TIMEOUT`, `PLAN_TIMEOUT`… |
| 5 | Cancelado: `cancel`, o el ejecutor recibió SIGINT/SIGTERM. |

## El vocabulario

| Tipo | Ejemplos |
| --- | --- |
| Preparación | `un espacio limpio de {int} por {int}`, `navego a {string}`, `la aplicación de fixture en {string}` |
| Entrada | `completo el campo {string} con {string}`, `completo el campo {string} con el secreto {secret}`, `pulso el botón {string}`, `pulso el {role} {string}`, `hago clic en {string}`, `escribo {string}`, `pulso {key}`, `selecciono {string} en {string}`, `marco {string}`, `paso el ratón por {string}`, `arrastro {string} hasta {string}`, `adjunto {string} en {string}` |
| Aserciones | `aparece {string}`, `no aparece {string}`, `veo el {role} {string}`, `el {role} {string} está {state}`, `el campo {string} tiene el valor {string}`, `veo {int} elementos con rol {role}`, `la URL es {string}`, `la URL contiene {string}`, `el título es {string}`, `no hay errores JavaScript no permitidos` |
| Tablas y texto | `completo el formulario:`, `veo las filas:`, `escribo:`, `ejecuto el plan:` |
| Evidencia | `capturo evidencia`, `espero {duration}` |

```bash
nautaz gherkin --list-steps                            # todo el vocabulario en JSON
nautaz gherkin suggest 'pulso el boton "Entrar"'       # los pasos más parecidos a un texto
```

Un paso desconocido falla con `UNKNOWN_STEP` y hasta tres sugerencias. Un parámetro que no encaja
(rol `boton`, `99999 ms`) falla con `INVALID_STEP_PARAMETER`. Las frases en los dos idiomas se
aceptan en cualquier archivo.

## Tablas y planes incrustados

```gherkin
Cuando completo el formulario:
  | campo    | valor          |
  | Email    | a@example.test |
Y completo el formulario:
  | campo      | secreto  |
  | Contraseña | PASSWORD |
Y ejecuto el plan:
  """json
  {"steps": [{"op": "press", "key": "Tab"}, {"op": "type", "text": "${secret_PIN}"}]}
  """
```

`ejecuto el plan:` acepta un [plan](/es/docs/pages#varios-pasos-en-una-llamada-plan) en JSON;
dentro, `${secret_NOMBRE}` se resuelve con tus secretos justo antes de enviarlo.

## Secretos y URL base

```bash
export NAUTAZ_SECRET_PASSWORD=...       # en tu propia terminal o en los secretos de tu CI
nautaz gherkin acceso.feature --base-url http://127.0.0.1:8080
nautaz gherkin acceso.feature --base-url http://127.0.0.1:8080 --secret PASSWORD="$PASSWORD"
```

`--base-url` resuelve las rutas relativas como `"/login"`. Un paso como
`completo el campo "Contraseña" con el secreto PASSWORD` escribe el valor de
`NAUTAZ_SECRET_PASSWORD` (o de `--secret PASSWORD=…`), y ese valor se redacta en todos los
informes y registros. Las características llevan **nombres** de secretos, nunca valores.

## Frases del proyecto: alias

Un proyecto puede definir sus propias frases como composiciones de pasos existentes, en un
archivo JSON que se carga con `--steps`. Sin código y sin shell:

```json
{
  "schema": "nautaz.steps/v1",
  "steps": [
    {
      "id": "acceso.como",
      "lang": "es",
      "expression": "entro como {string} con el secreto {secret}",
      "steps": [
        "la aplicación de fixture en \"/login\"",
        "completo el campo \"Email\" con {1}",
        "completo el campo \"Contraseña\" con el secreto {2}",
        "pulso el botón \"Entrar\""
      ]
    }
  ]
}
```

```bash
nautaz gherkin features/acceso.feature --steps steps.nautaz.json --step-timeout 9000
```

`{N}` es el texto del parámetro N. `--steps` también funciona con `--dry-run`, `--list-steps` y
`suggest`.

## Un espacio para varios escenarios

Marca una `Rule` con `@shared-space` y sus escenarios se ejecutan en un solo espacio, en el orden
del archivo, así que el inicio de sesión hecho en el `Background` se mantiene. El `Background` se
ejecuta entonces una sola vez. `--step-timeout MS` (1000–60000, 5000 por defecto) da más tiempo a
las páginas lentas en las búsquedas y aserciones.

## Etiquetas e informes

```bash
nautaz gherkin suite.feature --tags @smoke --tags '~@wip'             # Y entre opciones, ~ excluye
nautaz gherkin suite.feature --json-report r.json --junit r.xml --ctrf ctrf.json --messages run.ndjson
```

Los informes se escriben aunque fallen escenarios. `--messages` escribe Cucumber Messages en
NDJSON (esquema 35.0.0), que entiende cualquier herramienta de Cucumber. Para reintentos,
evidencia por escenario y CI, consulta [CI y proyectos de QA](/es/docs/ci).

## Convertir una sesión grabada en una prueba

Después de grabar y exportar una sesión como [evidencia](/es/docs/evidence), `promote` escribe un
caso repetible, sin red:

```bash
nautaz gherkin promote artifacts/evidence/SESION --base-url http://127.0.0.1:8765 --until 12 --out-dir caso --locale es
nautaz gherkin caso/case.feature --dry-run
nautaz gherkin caso/case.feature --base-url http://127.0.0.1:8765
```

Escribe `case.feature` y `case.plan.json` y valida los dos; nunca los ejecuta. Por defecto el caso
termina en el primer fallo, así que reproduce el error; `--until` con el último paso correcto da
una prueba de regresión que pasa ahora. El texto escrito siempre se convierte en un marcador de
secreto, y los pasos que hay que revisar se marcan `# REVISAR`, `# SIN PASO` u `# OMITIDO`.

### Exportar a Playwright

Si tu equipo ya trabaja con `@playwright/test`, promueve la misma sesión a una prueba en
TypeScript (o usa `--format all` para tener las dos):

```bash
nautaz gherkin promote artifacts/evidence/SESION --base-url http://127.0.0.1:8765 --until 12 --format playwright --name "Flujo de pago" --out-dir tests
NAUTAZ_SECRET_EMAIL=… NAUTAZ_SECRET_PASSWORD=… npx playwright test tests/flujo-de-pago.spec.ts
```

Escribe un único `flujo-de-pago.spec.ts` que solo importa `@playwright/test`: los localizadores
pasan a `getByRole`, `getByText` o `locator`, las aserciones a *matchers* de `expect(…)` y los
secretos se leen de las mismas variables `NAUTAZ_SECRET_*`, listadas al principio del archivo.
Un paso que Playwright no puede expresar queda como comentario `// nautaz:`, con `test.fixme`
cuando saltárselo cambiaría lo que comprueba la prueba; el resumen los lista. No se escribe
`playwright.config.ts`.

El vocabulario completo, los tipos de parámetro y los detalles están en
[`references/gherkin.md`](https://github.com/GustavoGutierrez/nautaz/blob/main/skills/nautaz-browser/references/gherkin.md)
(en inglés).
