# 031 — Seguimiento de Gherkin: alias, espacio por `Rule`, tiempos y `suggest`

> **Estado:** done — 2026-12-06 — creada al cerrar la spec 025
> ([`025-gherkin-determinista-cucumber-expressions.md`](025-gherkin-determinista-cucumber-expressions.md))
> con sus preguntas abiertas P2–P5 y dos límites encontrados al implementarla. R1–R6 hechos con
> TDD y E2E real con CEF 154 headless (ver «Evidencia»). Sin spec de seguimiento.

## Problema

La 025 dejó el runner determinista (registro de 65 definiciones ES/EN con parámetros tipados,
DataTables, DocStrings, `--list-steps`, `--dry-run`, `suggest`, NDJSON de Cucumber Messages
35.0.0) y verificado (`e2e_s3_gherkin025.py` 23/23, `e2e_s2_gherkin.py` 14/14). Quedan:

1. **Vocabulario cerrado sin extensión por proyecto (P2).** Un equipo no puede nombrar sus
   propias frases («inicio sesión como administrador») sin tocar el código.
2. **Un espacio nuevo por escenario (P3).** Los escenarios de una misma `Rule` repiten el
   `Background` (por ejemplo, el login) aunque podrían compartir estado.
3. **Tiempo de paso fijo (P4).** `STEP_TIMEOUT_MS` = 5 s; páginas lentas necesitan más.
4. **Secretos en `plan.run` (P5).** El DocString JSON de un plan no puede usar `--secret`.
5. **`suggest` devuelve plantillas con `{role}` literal** en vez de un rol concreto.
6. **Campos `contenteditable` sin rol** no los encuentran los pasos de campo.

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | Alias declarativos (P2): un archivo del proyecto (p. ej. `steps.nautaz.json`, opt-in con `--steps FILE`) define frases nuevas como composición de pasos existentes con parámetros tipados; sin código ni shell | TDD: el alias se compila con las mismas reglas, entra en la detección de solapes y aparece en `--list-steps`; E2E con un alias de login |
| R2 | Espacio compartido por `Rule` (P3), opt-in (etiqueta o flag); por defecto sigue un espacio por escenario | E2E: dos escenarios de una `Rule` comparten cookies; sin la opción, no |
| R3 | `--step-timeout MS` (P4) con límites (p. ej. 1 000–60 000) | TDD de la validación; E2E con un elemento que aparece a los 7 s |
| R4 | Secretos en `plan.run` (P5): `${secret_NAME}` en el DocString se resuelve con `--secret`/`NAUTAZ_SECRET_<NAME>` y se redacta en todas las salidas | TDD + E2E: el valor nunca aparece en stdout, JSON, JUnit ni NDJSON |
| R5 | `suggest` rellena `{role}` (y demás parámetros) con valores plausibles del paso desconocido | TDD del ranking y de la plantilla resultante |
| R6 | Campos `contenteditable` sin rol accesibles para los pasos de campo | E2E: rellenar un `contenteditable` por su nombre accesible |

## Decisiones (2026-12-06)

- **D1 (R1, P2).** Alias declarativos en un archivo JSON opt-in con `--steps FILE`
  (`nautaz.steps/v1`). Cada alias tiene `id`, `lang` (`en`/`es`, por defecto `en`),
  `expression` (Cucumber Expression con los mismos tipos `{string}`, `{int}`, `{role}`, …) y
  `steps`: frases de pasos del registro (no ids) con `{1}`, `{2}`… sustituidos por el texto
  capturado del parámetro N (un `{string}` conserva sus comillas). Cada subpaso puede llevar
  `dataTable` o `docString`. Motivo: la frase es lo que el autor escribe y se valida con el
  mismo registro; un id obligaría a otro formato de argumentos. Sin código ni shell; un alias
  **no** puede llamar a otro alias (un nivel). Los alias entran en el detector de solapes junto
  a los 65 pasos; los errores (`INVALID_STEPS_FILE`) llevan `archivo:línea`. Límites: 1 MiB,
  256 alias, 32 subpasos por alias. Aparecen en `--list-steps` (`"alias": true`) y en
  `suggest`; `--dry-run` muestra los subpasos resueltos.
- **D2 (R2, P3).** Etiqueta `@shared-space` en una `Rule`: sus escenarios (incluidos los de un
  `Scenario Outline`) comparten un espacio y el `Background` (del `Feature` y de la `Rule`) se
  ejecuta una sola vez, en el primer escenario seleccionado. Si ese primero falla antes de
  terminar el `Background`, el resto falla con `SHARED_BACKGROUND_FAILED` sin ejecutarse. En un
  `Feature` o un escenario la etiqueta es un error (`INVALID_FEATURE`). Por defecto sigue un
  espacio limpio por escenario.
- **D3 (R3, P4).** `--step-timeout MS`, rango 1 000–60 000, por defecto 5 000 (sin cambios).
  Afecta a la búsqueda de elementos, a `expect` y a la espera de carga tras navegar; no a
  `I wait {duration}`.
- **D4 (R4, P5).** `${secret_NAME}` dentro del DocString de `plan.run` se resuelve con
  `--secret`/`NAUTAZ_SECRET_<NAME>` justo antes de enviar el plan: el runner añade la variable
  `secret_NAME` a `variables` (nombre sensible: el daemon ya la redacta en su resultado) y
  redacta el valor en stdout, JSON, JUnit y NDJSON. Un `variables.secret_*` escrito a mano en el
  DocString es un error. `--dry-run` lista los nombres, nunca los valores.
- **D5 (R5).** `suggest` rellena cada parámetro con un valor del texto desconocido cuando ese
  valor se convierte sin error con el tipo del parámetro (`{string}` comillas, `{int}`/`{float}`
  números, `{role}` un rol conocido, `{state}` una palabra de estado, `{duration}` `N ms|s`,
  `{key}` un acorde válido con mayúscula o `+`, `{secret}` un nombre en mayúsculas); si no,
  deja `{tipo}`. Determinista; el ranking no cambia.
- **D6 (R6).** Un *editing host* `contenteditable` sin `role` explícito tiene rol `textbox` en
  el probe DOM (como el árbol AX de Chromium) y su nombre accesible sale de
  `aria-label`/`aria-labelledby`/`title`, nunca de su contenido. Cambio localizado en `roleOf`
  y `nameOf` de `PROBE_TEMPLATE` (`crates/nautaz-cef/src/engine.rs`) y en el selector de
  candidatos de `find` (`engine/find.rs`).

## TDD

Casos que deben fallar primero (`crates/nautaz-interfaces`):

1. `s031_r1_*`: el archivo de alias se analiza y compila; errores de JSON, de expresión, de
   subpaso desconocido, de alias que llama a alias, de `{N}` fuera de rango, de id duplicado y de
   solape con un paso existente, todos con `archivo:línea`; el alias aparece en `--list-steps`
   y se resuelve a sus subpasos con los parámetros sustituidos.
2. `s031_r2_*`: `@shared-space` agrupa los escenarios de la `Rule`, el `Background` queda solo en
   el primero seleccionado tras filtrar por etiquetas y la etiqueta fuera de una `Rule` falla.
3. `s031_r3_*`: `--step-timeout` acepta 1 000–60 000 y rechaza el resto.
4. `s031_r4_*`: nombres `${secret_NAME}` del plan, inyección en `variables`, rechazo de
   `variables.secret_*` y redacción en todas las salidas.
5. `s031_r5_*`: plantillas de `suggest` con `{role}`, `{int}`, `{state}`, `{duration}` y
   `{key}` rellenos desde el texto, deterministas.

## No objetivos

- Pasos arbitrarios, hooks de shell o un LLM en tiempo de ejecución (sigue prohibido).
- Cambiar el contrato de la 025 para los pasos existentes.

## Evidencia esperada

`cargo test --locked` en verde, `e2e_s3_gherkin025.py` ampliado, `e2e_s2_gherkin.py` sin
regresiones, skill (`references/gherkin.md`) actualizada y `check_examples.py` sin fallos.

## Evidencia (2026-12-06, rama sobre `develop` 4436902)

| Requisito | TDD (`crates/nautaz-interfaces`) | E2E (`examples/e2e_s3_gherkin031.py`, headless) |
| --- | --- | --- |
| R1 alias | `s031_r1_*` (análisis, errores con `archivo:línea`, solapes, alias que llama a alias, `{N}`, expansión) | `--list-steps`/`--dry-run`/`suggest` con alias sin daemon; sin `--steps` la frase es `UNKNOWN_STEP`; solape con un paso y alias que llama a alias → `INVALID_STEPS_FILE` con `archivo:línea`; NDJSON válido con la definición apuntando al archivo; `assets/demo_aliases.feature` 5/5 sobre `demo_fixture.py` |
| R2 `@shared-space` | `s031_r2_*` (agrupación, `Background` una vez tras filtrar etiquetas, etiqueta fuera de `Rule`, `SHARED_BACKGROUND_FAILED`) | cookie compartida dentro de la `Rule` y espacios limpios en una `Rule` normal; `Background` una sola vez (`/bg` cargada 3 veces: 1 compartida + 2 separadas); `@shared-space` fuera de una `Rule` → `INVALID_FEATURE` |
| R3 `--step-timeout` | `s031_r3_*` (rango 1000–60000, tramos ≤ 30 s), CLI | fuera de rango → exit 2; botón a los 7 s: `ELEMENT_NOT_FOUND` con 5 s, pulsado con 9 s; texto a los 32 s con 40 s (dos tramos de `expect`) |
| R4 secretos en `plan.run` | `s031_r4_*` (nombres, inyección, `variables.secret_*` rechazado, redacción) | valores de `--secret` y `NAUTAZ_SECRET_PIN` ausentes de stdout, stderr, JSON, JUnit, NDJSON y logs del daemon; `--dry-run` solo nombres; plan fallido → `PLAN_FAILED`; secreto sin configurar → `SECRET_NOT_FOUND` |
| R5 `suggest` | `s031_r5_*` (`{role}`, `{int}`, `{state}`, `{duration}`, `{key}`, `{secret}`; determinismo) | `suggest` rellena `{role}` con el rol escrito en el paso, de forma determinista |
| R6 `contenteditable` | — (probe JS; validado por E2E) | relleno por `aria-label` y por `title`, `the field … has value`, eco del `input` |

Comandos y resultados:

- `cargo fmt --check` OK; `cargo test --locked` 680 (106 raíz + 2 arquitectura + 3 contrato +
  24 import + 90 interfaces + 297 protocolo + 113 runtime + 10 theme + 35 update; el conocido
  `ffmpeg::tests::s019_slow_probe_is_transient_and_not_cached` falló una vez con la máquina
  cargada y pasó al repetir); `cargo test --locked -p nautaz-desktop` 148.
- `cargo check --locked --features cef-check,desktop` OK; `cargo +1.100.0 clippy --all-targets
  --locked -- -D warnings` y `-p nautaz-cef -p nautaz-desktop` sin avisos; `scripts/audit.sh`
  limpio (`cargo deny` ok, 194 crates con licencia).
- `check_examples.py --bin target/proto-only/debug/nautaz`: 434 ejemplos, 0 fallos.
- Con `cargo build --locked --features cef-engine,recording`: `e2e_s3_gherkin031.py` 25/25,
  `e2e_s3_gherkin025.py` 23/23, `e2e_s2_gherkin.py` 14/14, `e2e_s3_snapshot_ax.py` 106/0/0,
  `e2e_s2_refs007.py` 78/78 (afectados por el cambio del probe), `e2e_s2.py --headless` 171/171.
  Demos de la skill sobre `demo_fixture.py`: `demo.feature` 4/4, `demo_typed.feature` 2/2,
  `demo_es.feature` 2/2, `demo_aliases.feature` 5/5.
- `e2e_s3_expect.py` se detiene en la comprobación del reloj de la 029 («sin máscara, cada
  captura difiere»: la segunda captura llega 12 ms después y es idéntica), 98/1/0. Se reproduce
  igual con `engine.rs` y `find.rs` de `develop` (binario sin el cambio R6), así que no es de esta
  spec; queda para quien lleve la 029.
- Catálogo MCP: sin cambios (no se toca `mcp/`).

Archivos compartidos con otras specs: `crates/nautaz-cef/src/engine.rs` (`PROBE_TEMPLATE`:
`isEditingHost`, `roleOf`, `nameOf` y la consulta de `WAIT_ROLE_BODY`) y
`crates/nautaz-cef/src/engine/find.rs` (selector de candidatos).
