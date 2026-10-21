# Features Gherkin (F32)

El runner nativo se ejecuta contra un daemon vivo:

```bash
export LD_LIBRARY_PATH=$PWD/target/debug
./target/debug/nautaz serve --socket /tmp/nautaz.sock --profile /tmp/nautaz-profile &
./target/debug/nautaz gherkin examples/features/login.feature \
  --socket /tmp/nautaz.sock \
  --base-url http://127.0.0.1:8080 \
  --secret PASSWORD=... \
  --allow-console-error expected-console-error \
  --tags @smoke --tags '~@skip' \
  --json-report /tmp/report.json --junit /tmp/report.xml
```

`nautaz gherkin` usa el parser oficial `gherkin` 0.16, no inicializa CEF y no
necesita display. El fixture server es externo; `--base-url` es la base para
`la aplicación de fixture en ...` y las rutas relativas.

## Pasos soportados

- `un espacio limpio de {width} por {height}`
- `la aplicación de fixture en "..."` / `the fixture app at "..."`
- `navego a "..."` / `I navigate to "..."`
- `completo el campo "..." con "..."` / `I fill "..." with "..."`
- `completo el campo "..." con el secreto "..."` (secreto por `--secret` o `NAUTAZ_SECRET_<NAME>`)
- `pulso el botón "..."` / `I click the button "..."`
- `hago clic en "..."` / `I click "..."`
- `escribo "..."` / `I type "..."`
- `pulso {key}` / `I press {key}`
- `aparece "..."` / `I see "..."`
- `la URL contiene "..."` / `the URL contains "..."`
- `espero {int} ms` / `I wait {int} ms`
- `capturo evidencia` / `I capture evidence`
- `no hay errores JavaScript no permitidos` / `there are no unexpected JavaScript errors`

Los pasos de campo y clic resuelven el nombre accesible mediante `snapshot` y
usan `ref`+`revision`; no adivinan coordenadas. Un elemento ausente o ambiguo
falla con un error preciso. `--allow-console-error` acepta substrings para
errores de consola esperados.

## Hooks y tags

`Background` se ejecuta antes de cada escenario. El hook integrado crea un
espacio limpio con el viewport del paso `espacio limpio` (o 1280x800) y lo
cierra al terminar. `Scenario Outline`/`Examples` se expanden por fila. No hay
hooks shell arbitrarios.

`--tags` se puede repetir: cada flag es AND, las comas dentro de un flag son OR
y `~@tag` excluye. Por ejemplo:

```bash
--tags @smoke --tags '~@wip'
```

## Salida y reportes

- `0`: todos los escenarios pasan.
- `1`: falla un escenario o paso.
- `2`: error de parseo o configuración.

`--json-report` y `--junit` incluyen feature, escenario y pasos con estado,
duración, tags y errores. Los valores de secretos se redactan y no se escriben
en stdout, JSON, JUnit ni logs. El parser acepta Gherkin completo, pero el runner
solo ejecuta el vocabulario finito anterior; no se inventan pasos ni resultados.
