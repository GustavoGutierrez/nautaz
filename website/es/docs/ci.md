---
title: CI y proyectos de QA
description: Ejecuta pruebas de navegador de Nautaz en CI — daemon sin pantalla, códigos de salida que separan aserciones de infraestructura, informes JUnit, CTRF y SARIF, reintentos acotados, evidencia por escenario y perfiles nautaz.project/v1.
---

# CI y proyectos de QA

En CI, Nautaz funciona como daemon sin pantalla y `nautaz gherkin` lo maneja. El código de salida
distingue un fallo real de un entorno roto, y todos los informes se escriben aunque fallen las
pruebas.

## Camino rápido

```bash
SOCK="$(mktemp -d)/nautaz.sock"          # una carpeta privada (0700)
env -u DISPLAY -u WAYLAND_DISPLAY nautaz serve --headless --socket "$SOCK" &
nautaz gherkin features/smoke.feature --socket "$SOCK" --base-url "$STAGING_URL" \
  --junit junit.xml --ctrf ctrf-report.json --json-report report.json \
  --retries 1 --evidence
status=$?
nautaz cli shutdown --socket "$SOCK"
exit $status
```

Los secretos llegan del almacén de secretos del CI como `NAUTAZ_SECRET_<NOMBRE>`; nunca los
imprimas.

## Códigos de salida

| Código | Clase | Ejemplos |
| --- | --- | --- |
| 0 | Aprobado | Todos los escenarios pasaron, también los inestables. |
| 1 | Aserción | `EXPECT_FAILED`, elemento no encontrado, paso desconocido. |
| 2 | Uso | Archivo, opción, característica o perfil incorrectos (`PROJECT_INVALID`). |
| 3 | Infraestructura | Sin daemon (`SOCKET_CONNECT`), motor no disponible, el renderizador se cayó, límite de espacios. |
| 4 | Tiempo agotado | `WAIT_TIMEOUT`, `ACT_TIMEOUT`, `PLAN_TIMEOUT`. |
| 5 | Cancelado | `cancel`, o SIGINT/SIGTERM al ejecutor (cancela el espacio en marcha y aun así escribe los informes). |

Con varias clases en una ejecución, el código es el primero de cancelado > infraestructura >
tiempo agotado > aserción. Una cancelación o un fallo de infraestructura paran la ejecución; los
escenarios que quedan se informan como omitidos.

## Informes

| Opción | Salida |
| --- | --- |
| `--junit ARCHIVO` | JUnit XML; los fallos llevan su clase (`<failure type>`, `<error type>`, `<skipped>`). |
| `--ctrf ARCHIVO` | CTRF 0.3.0, una prueba por escenario. |
| `--json-report ARCHIVO` | El JSON propio de Nautaz. |
| `--messages ARCHIVO` | Cucumber Messages en NDJSON. |
| `--evidence` | Un [`report.html`](/es/docs/evidence#el-informe-de-qa-portatil) portátil por escenario, adjunto en el JSON y el CTRF; `--report-locale en\|es`. |

Una sesión de evidencia exportada con hallazgos de [auditoría](/es/docs/review#auditar-accesibilidad-y-maquetacion)
escribe además `report.sarif` (SARIF 2.1.0), que entienden las herramientas de análisis de
código.

## Reintentos y pruebas inestables

`--retries N` (0–3) repite un escenario que falló una aserción o agotó el tiempo, nunca tras una
cancelación o un fallo de infraestructura. Un escenario que pasa después es **inestable**
(*flaky*): la ejecución sale igualmente con 0, y JUnit lo marca con `flakyFailure`/`rerunFailure`
de Maven Surefire para que los paneles de CI lo muestren. Los intentos fallidos quedan en todos
los informes.

## Un ejemplo para copiar: `examples/ci/`

La carpeta [`examples/ci/`](https://github.com/GustavoGutierrez/nautaz/tree/main/examples/ci)
del repositorio tiene una aplicación de prueba con `/healthz`, una batería en verde, otra que
falla a propósito y una inestable, más `run-qa.sh`:

```bash
NAUTAZ_BIN=nautaz STAGING_URL=https://staging.example.com NAUTAZ_SECRET_PASSWORD="$PASSWORD" \
  QA_RETRIES=1 examples/ci/run-qa.sh smoke
```

Arranca la aplicación de prueba (o usa `STAGING_URL`), espera a que `READY_PATH` responda 2xx,
lanza `nautaz serve --headless` desde una carpeta de socket privada, ejecuta la batería con
informes JUnit, CTRF, JSON y de evidencia en `QA_OUT` y siempre apaga el daemon. El flujo
`.github/workflows/qa-example.yml` instala el `.deb` publicado y su
navegador, lo ejecuta y sube `QA_OUT` con
`if: always()`.

## Ejecutar un caso promovido en Playwright

Si el CI ya ejecuta `@playwright/test`, promueve una sesión grabada a una prueba en TypeScript y
guárdala junto a las demás:

```bash
nautaz gherkin promote artifacts/evidence/SESION --base-url "$STAGING_URL" \
  --until 12 --format playwright --name "Checkout flow" --out-dir tests
NAUTAZ_SECRET_EMAIL="$EMAIL" NAUTAZ_SECRET_PASSWORD="$PASSWORD" NAUTAZ_UPLOADS="$PWD/fixtures" \
  npx playwright test tests/checkout-flow.spec.ts
```

- Los secretos salen de las mismas variables `NAUTAZ_SECRET_*` que `nautaz gherkin --secret`;
  el archivo las lista al principio y se detiene al cargar si falta alguna.
- Los archivos subidos y los cuerpos de `route` se leen de `NAUTAZ_UPLOADS`, la carpeta que los
  contiene.
- Un paso que Playwright no puede expresar queda como comentario `// nautaz:` (con `test.fixme`
  si omitirlo cambia la prueba). Consulta [Exportar a Playwright](/es/docs/gherkin#exportar-a-playwright).
- El informe exportado muestra el mismo `.spec.ts` en «Caso repetible», con un botón Copiar.

## Proyectos de QA: baterías × viewports

Un perfil `nautaz.project/v1` guarda toda la configuración en el repositorio, junto a las
características:

```json
{
  "schema": "nautaz.project/v1",
  "name": "shop",
  "baseUrl": "http://127.0.0.1:8765",
  "suites": [
    {"id": "smoke", "features": ["features/smoke.feature"]},
    {"id": "release", "features": ["features/release.feature"], "tags": ["not @wip"]}
  ],
  "viewports": ["mobile", "desktop", {"id": "wide", "width": 1920, "height": 1080}],
  "artifactsDir": "qa-out",
  "stepTimeoutMs": 5000,
  "concurrency": 2,
  "retries": 1,
  "evidence": "onFailure",
  "reportLocale": "es"
}
```

```bash
nautaz gherkin --project qa/nautaz.project.json --dry-run          # sin daemon: perfil + pasos
nautaz gherkin --project qa/nautaz.project.json --socket "$SOCK" \
  --base-url "$STAGING_URL" --artifacts-dir "$OUT"
```

- El perfil se comprueba antes de llamar al daemon; un campo incorrecto sale con 2 y
  `PROJECT_INVALID` lo nombra. Las rutas son relativas al perfil, nunca absolutas ni con `..`.
- Cada batería se ejecuta una vez por viewport, en celdas llamadas `<batería>-<viewport>`; hasta
  `concurrency` (1–4) celdas a la vez, cada característica en sus propios espacios limpios.
- Cada ejecución tiene su propia carpeta `<artifactsDir>/<name>/<runId>/` con `summary.json`, un
  `ctrf-report.json` para toda la ejecución, un `report.html` de la batería que enlaza la
  evidencia de cada escenario y una carpeta por celda.
- `evidence`: `always`, `onFailure` (escenarios fallidos e inestables) o `never`. Un escenario
  repetido conserva el informe de su intento fallido.
- El código de salida es el de la peor celda.

`examples/ci/nautaz.project.json` y `run-qa.sh --project ARCHIVO` son un ejemplo que funciona.
