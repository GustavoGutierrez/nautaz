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

Vocabulario cerrado y tipado (spec 025, Cucumber Expressions) en español e inglés; la lista
completa, con ids, tipos de parámetro y argumentos, la da `nautaz gherkin --list-steps` y está
documentada en `skills/nautaz-browser/references/gherkin.md`. Los 14 pasos originales de F32
siguen igual (`completo el campo "..." con "..."`, `pulso el botón "..."`, `aparece "..."`…).

```bash
./target/debug/nautaz gherkin examples/features/s025_vocabulary.feature --dry-run   # sin daemon
./target/debug/nautaz gherkin --list-steps
./target/debug/nautaz gherkin suggest 'pulso el boton "Entrar"'
```

- `login.feature`: muestra de F32 (Outline, Background, secreto, consola).
- `s025_vocabulary.feature` / `s025_vocabulario.feature`: todo el vocabulario nuevo (pasos
  tipados, tabla de formulario, DocString, plan JSON, ratón, adjuntos, filas). Su fixture vive
  en `examples/e2e_s3_gherkin025.py`.

Los pasos de elemento buscan con `find` por rol y nombre accesible exacto, reintentando hasta
5 s (un elemento que aparece tarde se espera) y usan refs por identidad (las mutaciones del DOM
no las invalidan). Ausente → `ELEMENT_NOT_FOUND` con candidatos cercanos; varios →
`AMBIGUOUS_ELEMENT` con los candidatos. Las comprobaciones son aserciones `expect`
(`EXPECT_FAILED` con `expected`/`actual`). `--allow-console-error` acepta substrings para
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
duración, tags, definición casada y errores (`code`/`details`). `--messages` escribe
Cucumber Messages NDJSON (esquemas 35.0.0). Los valores de secretos se redactan y no se
escriben en stdout, JSON, JUnit, NDJSON ni logs. El parser acepta Gherkin completo, pero el
runner solo ejecuta el vocabulario cerrado; un paso desconocido falla con `UNKNOWN_STEP` y
sugerencias, nunca se inventan pasos ni resultados.
