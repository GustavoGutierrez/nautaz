# 025 — Gherkin determinista con Cucumber Expressions

> **Estado:** done — 2026-12-06 — implementada y verificada en Linux con evidencia automática
> (R1–R14; ver «Implementación»): `e2e_s3_gherkin025.py` 23/23, `e2e_s2_gherkin.py` 14/14,
> regresiones en verde, 619 tests. R14 cerrado tras actualizar `curve25519-dalek`, `url` y
> `pin-project-lite` (`840aebe`): `scripts/audit.sh` limpio. Lo pendiente (P2–P5, `suggest`
> con `{role}` literal, `contenteditable` sin rol) pasa a la spec 031
> ([`backlog/031-gherkin-seguimiento.md`](../backlog/031-gherkin-seguimiento.md)).

## Problema

El runner F32 (`crates/nautaz-interfaces/src/gherkin_runner.rs`, referencia en
`skills/nautaz-browser/references/gherkin.md`) funciona, pero su vocabulario y su forma de
reconocer pasos no escalan:

1. **Vocabulario cerrado y escrito a mano.** `parse_step` reconoce 14 acciones
   (`StepAction`) con prefijos y comillas (`quoted_after`, `take_quoted`, `press_after`,
   `wait_after`, `parse_clean_space`). Cada frase nueva es código ad hoc; no hay forma de
   listar el vocabulario ni de comprobar un `.feature` sin navegador.
2. **Sin select, casillas, hover, arrastre ni subida de archivos** (lo dice la referencia:
   «There is no select/checkbox/hover/drag step»), y sin aserciones más allá de `I see` (texto,
   `wait text`), `the URL contains` (`wait url`) y la consola.
3. **Tablas y DocStrings se ignoran en silencio.** `execute_step` recibe el `Step` como
   `_step` y no mira `docstring` ni `table`; un paso con tabla se ejecuta como si no la tuviera,
   en contra de la regla de la propia referencia («Nothing is skipped silently»). Los
   marcadores `<col>` de un Outline solo se sustituyen en el texto del paso
   (`substitute_step`), no en tablas ni DocStrings.
4. **Resolución de elementos frágil.** Los pasos de elemento hacen un `snapshot` con
   `limit:500` y comparan `name` exacto (`find_field`, `find_clickable`); pasan la `revision`
   del snapshot al `click`/`fill`, es decir, **modo estricto** de la spec 007: cualquier
   mutación entre el snapshot y la acción da `STALE_REFERENCE`. No esperan al elemento («put a
   `I see` step before acting on content that appears late»). `AMBIGUOUS_ELEMENT` solo da el
   número de coincidencias, no cuáles.
5. **Parámetros sin tipo.** `I press X` acepta cualquier resto (`press_after`) y el error
   (`INVALID_KEY`) llega del daemon en tiempo de ejecución; `espero N ms` solo admite `ms`.

## Objetivo

- Un **registro estático** de definiciones de paso en Cucumber Expressions (sintaxis estándar
  de Cucumber), con parámetros tipados y validados antes de ejecutar.
- Compatibilidad total con las 14 frases actuales (ES/EN).
- Pasos nuevos para select, casillas, hover, arrastre, subida, espera de un elemento y
  aserciones sobre `expect` (spec 023).
- Tablas y DocStrings con significado definido; nada ignorado en silencio.
- `--list-steps`, `--dry-run`, sugerencias para pasos desconocidos e informe Cucumber Messages
  (NDJSON) además de JSON y JUnit.
- **Sin LLM en ejecución, nunca.** Mismo `.feature` + misma página = mismos pasos y mismas
  llamadas al daemon.

## Alcance / no alcance

Dentro: registro y *matcher*, parámetros personalizados, pasos nuevos, tablas/DocStrings,
resolución de elementos, CLI (`--list-steps`, `--dry-run`, `suggest`, `--messages`), informes,
documentación (`gherkin.md`, `SKILL.md`), E2E.

Fuera:

- Adoptar el *runner* `cucumber` 0.23 (cucumber-rs): Nautaz mantiene su runner síncrono por
  socket, sin `async` ni *hooks* arbitrarios.
- Definiciones de paso del usuario (código o configuración): el vocabulario sigue siendo finito
  y del binario. Se puede reabrir en otra spec.
- Frases en idiomas distintos de ES/EN (las palabras clave del parser sí cubren 70+ idiomas).
- Ejecución en paralelo de escenarios.
- Generar pasos con IA o resolver pasos ambiguos por similitud en ejecución.

## Estado actual verificado

| Pieza | Dónde | Hecho |
| --- | --- | --- |
| Parser | `gherkin` 0.16.0 (`crates/nautaz-interfaces/Cargo.toml`, feature `gherkin`) | es la última versión publicada (cucumber-rs, MIT OR Apache-2.0); expone `Step::docstring` y `Step::table` |
| Ambigüedad | `unique_action` | ya exige exactamente una coincidencia (`UNKNOWN_STEP`/`AMBIGUOUS_STEP`) |
| Tags | `TagFilter`, `expand_scenario` | AND entre flags, OR con comas, `~@tag`; los tags de `Examples` **ya** se heredan (`examples.tags`) |
| Secretos | `SecretStore`, `canonical_secret_name` | nombres en mayúsculas; cualquier carácter no alfanumérico pasa a `_` (los dígitos se conservan); redacción por valor en salida e informes |
| Teclas | `nautaz-protocol/src/input.rs`, `KeyChord::parse` | `Enter`, `Tab`, `Ctrl+A`, `F12`, `A-Z/0-9`… |
| Viewport | `Viewport::validate` (`command.rs`) | 240..=3840 × 200..=2160 |
| Espera | `STEP_TIMEOUT_MS` 5 000, `MAX_WAIT_MS` 60 000 | |
| Informes | `json_report`, `junit_report`, `human_summary` | códigos de salida 0/1/2 documentados |
| Dependencias | `Cargo.lock`: `nom` 7.1.3; sin `nom_locate` ni `derive_more`; `regex` 1.13.1 transitiva | `deny.toml`: `multiple-versions = "allow"`, licencias MIT y Apache-2.0 permitidas |

## Diseño

### D1. Registro de pasos

```rust
// crates/nautaz-interfaces/src/gherkin/steps.rs (TDD)
pub struct StepDef {
    pub id: &'static str,          // estable: "navigate", "fill.secret", "expect.value"…
    pub lang: Lang,                // Es | En
    pub expr: &'static str,        // Cucumber Expression
    pub argument: StepArgument,    // None | Table | DocString
    pub build: fn(&Args, Option<&StepArg>) -> Result<StepAction, CommandError>,
}
```

- Tabla estática; se compila una vez a expresiones regulares **ancladas** (`^…$`).
- Para cada paso: probar todas las definiciones; exactamente una → `StepAction` tipada;
  ninguna → `UNKNOWN_STEP` (con sugerencias, D7); varias → `AMBIGUOUS_STEP` con los `id`.
- Comprobación de solapes en carga **y** en test: un corpus canónico (cada `expr` instanciada
  con valores de ejemplo de sus parámetros, más las frases de `gherkin.md`) debe dar
  exactamente una coincidencia por frase.
- Dos frases (ES y EN) de una misma acción comparten `id` y `build`.

### D2. Parámetros

| Parámetro | Regex | Conversión |
| --- | --- | --- |
| `{string}` (integrado) | comillas dobles o simples con escapes | texto sin comillas; hoy solo había dobles |
| `{int}`, `{float}`, `{word}` (integrados) | estándar | |
| `{role}` | `[a-z]+` | conjunto cerrado de roles ARIA (lista de `nautaz-protocol`, compartida con la spec 024); fuera de la lista → error de carga |
| `{key}` | `"[^"]+"` \| `[A-Za-z0-9+]+` | validado con `KeyChord::parse` en carga |
| `{secret}` | `[A-Za-z0-9_]+` | `canonical_secret_name`; el valor se resuelve solo al ejecutar |
| `{duration}` | `\d+ ?(?:ms\|s)` | milisegundos, 0..=60 000 (`MAX_WAIT_MS`) |
| `{state}` | palabras ES/EN | `visible`/`visible`, `oculto`/`hidden`, `habilitado`/`enabled`, `deshabilitado`/`disabled`, `marcado`/`checked`, `desmarcado`/`unchecked`, `enfocado`/`focused`, `editable`/`editable` → estados de la 023 |

### D3. Implementación del *matcher*: dos opciones

| | A. crate `cucumber-expressions` 0.5.0 | B. *matcher* propio |
| --- | --- | --- |
| Gramática | estándar (opcionales `(s)`, alternativas `a/b`, escapes); su README la declara superconjunto de la oficial | subconjunto: literales + `{param}`; sin opcionales ni alternativas salvo que se escriban |
| API | feature `into-regex`, `Expression::regex_with_parameters(expr, &HashMap)` para parámetros propios | `fn compile(expr) -> Regex` de ~150 líneas |
| Licencia/MSRV | MIT OR Apache-2.0; MSRV 1.85 (toolchain local 1.93.1, edición 2024) | — |
| Coste | arrastra `nom` 8, `nom_locate` 5 y `derive_more` 2; `nom` queda duplicado (7.1.3 ya está). `cargo deny` no lo bloquea (`multiple-versions = "allow"`) pero crece el binario y el SBOM | sin dependencias nuevas salvo `regex` directa (ya en el árbol) |
| Riesgo | versión 0.x, pocos mantenedores | divergir de la sintaxis estándar sin darse cuenta |

Propuesta: **A detrás de un módulo propio** (`gherkin/expr.rs` con una función `compile`), de
modo que cambiar a B no toque el registro. Condición para adoptarla: `scripts/audit.sh` limpio
y el aumento de tamaño del binario medido y aceptado. Decisión final en P1.

### D4. Vocabulario

Se conservan las 14 frases actuales con el mismo comportamiento (cambio: D6), ahora como
expresiones. Ejemplos (EN; cada una tiene su par ES):

| id | Expresión EN | Expresión ES | Acción |
| --- | --- | --- | --- |
| `space.clean` | `a clean space of {int} by {int}` | `un espacio limpio de {int} por {int}` | igual que hoy |
| `fixture` | `the fixture app at {string}` | `la aplicación de fixture en {string}` | igual |
| `navigate` | `I navigate to {string}` | `navego a {string}` | igual |
| `fill` | `I fill {string} with {string}` | `completo el campo {string} con {string}` | igual |
| `fill.secret` | `I fill {string} with secret {secret}` (y `{string}`) | `completo el campo {string} con el secreto {secret}` | igual |
| `click.role` | `I click the {role} {string}` | `pulso el {role} {string}` | generaliza «the button»; `button` conserva el respaldo por etiqueta `<button>` |
| `click` | `I click {string}` | `hago clic en {string}` | igual |
| `type` | `I type {string}` | `escribo {string}` | igual |
| `press` | `I press {key}` | `pulso {key}` | tecla validada en carga |
| `see` | `I see {string}` | `aparece {string}` | `expect text` |
| `url.contains` | `the URL contains {string}` | `la URL contiene {string}` | `expect url contains` |
| `wait` | `I wait {duration}` | `espero {duration}` | acepta `ms` y `s` |
| `capture` | `I capture evidence` | `capturo evidencia` | igual |
| `console.clean` | `there are no unexpected JavaScript errors` | `no hay errores JavaScript no permitidos` | igual |

`pulso el botón {string}` sigue funcionando: con `{role}`, «botón» no es un rol, así que el par
ES de `click.role` se escribe `pulso el botón {string}` (rol fijo `button`) más
`pulso el {role} {string}` para el resto; el corpus de solapes lo verifica frente a
`pulso {key}` (un `{key}` no admite espacios).

Pasos nuevos:

| id | EN | ES | Llamadas |
| --- | --- | --- | --- |
| `select` | `I select {string} in {string}` | `selecciono {string} en {string}` | localizar combobox/listbox → `select` por `label` |
| `check` / `uncheck` | `I check {string}` / `I uncheck {string}` | `marco {string}` / `desmarco {string}` | localizar checkbox/radio/switch; `click` solo si el estado difiere; después `expect state` (no existe un comando `check`) |
| `hover` | `I hover {string}` | `paso el ratón por {string}` | `hover` por ref |
| `drag` | `I drag {string} to {string}` | `arrastro {string} hasta {string}` | `drag` con `from.ref`/`to.ref` (`DragPoint` ya admite `ref`) |
| `upload` | `I upload {string} to {string}` | `adjunto {string} en {string}` | `upload` (rutas bajo `<uploads>`, reglas F35) + `click` en el `<input type=file>` |
| `wait.element` | `I wait for the {role} {string}` | `espero al {role} {string}` | `expect state visible` |
| `expect.visible` | `I see the {role} {string}` | `veo el {role} {string}` | `expect state visible` |
| `expect.not_text` | `I do not see {string}` | `no aparece {string}` | `expect text` con `not` |
| `expect.state` | `the {role} {string} is {state}` | `el {role} {string} está {state}` | `expect state` |
| `expect.value` | `the field {string} has value {string}` | `el campo {string} tiene el valor {string}` | `expect value exact` (redactado si es sensible) |
| `expect.count` | `I see {int} elements with role {role}` | `veo {int} elementos con rol {role}` | `expect count equals` |
| `expect.url` | `the URL is {string}` | `la URL es {string}` | `expect url equals` |
| `expect.title` | `the title is {string}` | `el título es {string}` | `expect title equals` |
| `form.fill` | `I fill the form:` + tabla | `completo el formulario:` + tabla | un `fill` por fila |
| `rows.see` | `I see the rows:` + tabla | `veo las filas:` + tabla | por fila: existe un elemento `row` visible cuyo texto contiene cada celda en orden |
| `type.doc` | `I type:` + DocString | `escribo:` + DocString | `type` multilínea |
| `plan.run` | `I run the plan:` + DocString JSON | `ejecuto el plan:` + DocString JSON | `plan` en el espacio del escenario; validado con `PlanStep` + `validate` en carga |

### D5. Tablas y DocStrings

- Cada `StepDef` declara su argumento: `None`, `Table` o `DocString`. Paso con argumento no
  declarado → `UNEXPECTED_STEP_ARGUMENT`; argumento declarado y ausente →
  `MISSING_STEP_ARGUMENT`. Ambos en carga (fallan también en `--dry-run`).
- `form.fill`: dos columnas; cabecera opcional `| field | value |` / `| campo | valor |`; con
  cabecera `| field | secret |` / `| campo | secreto |` la segunda columna son nombres de secreto.
  Máximo 64 filas (como `MAX_PLAN_STEPS`).
- `plan.run`: el DocString es JSON con `steps` (y opcionales `variables`, `deadlineMs`,
  `stopOnError`); se valida con el contrato de plan existente; `space`/`lease` los pone el
  runner. Si `gherkin` 0.16 expone el tipo de contenido del DocString (` ```json `), se exige
  `json`; si no, se intenta parsear como JSON (a verificar).
- Los marcadores `<col>` del Outline se sustituyen también en celdas y DocStrings.

### D6. Resolución de elementos

- Un único camino para todos los pasos de elemento: localizador `{role, name, exact:true}` o
  `{name}` (cualquier rol) → `find` (spec 024) si el daemon lo anuncia en `capabilities`, si no
  el snapshot DOM actual.
- **Espera automática**: la resolución se reintenta hasta `STEP_TIMEOUT_MS` con `expect state
  visible` (spec 023) antes de actuar, en vez de fallar al instante.
- Refs en **modo identidad** (sin `revision`), según la spec 007: no hay `STALE_REFERENCE` por
  mutaciones ajenas entre localizar y actuar.
- `ELEMENT_NOT_FOUND` y `AMBIGUOUS_ELEMENT` incluyen hasta 5 candidatos (`ref`, `role`,
  `name`) tomados de `details` de `expect`/`find`.
- Cambio de comportamiento: escenarios que fallaban por contenido tardío pueden pasar ahora.
  Documentado en `gherkin.md`.

### D7. CLI

```bash
nautaz gherkin --list-steps                 # JSON: [{id, lang, expression, params:[…], argument}]
nautaz gherkin FEATURE --dry-run            # sin daemon: por paso {line, text, id, args}; exit 0/1/2
nautaz gherkin suggest "I clik the button \"Entrar\""   # top-3 por distancia de edición + plantilla
nautaz gherkin FEATURE --messages run.ndjson   # Cucumber Messages además de --json-report/--junit
```

- `--dry-run` no conecta al socket ni resuelve secretos (solo valida sus nombres); los textos
  de salida pasan por la misma redacción. Códigos: 0 todo resuelto; 1 algún paso desconocido,
  ambiguo o con parámetros inválidos; 2 error de lectura/parse/tags.
- `suggest` y los `UNKNOWN_STEP` dan las 3 definiciones más cercanas (Levenshtein sobre la
  expresión con los parámetros como marcadores, desempate por `id`) y una plantilla con los
  valores entrecomillados del paso. Puro y determinista; nunca se ejecuta la sugerencia.

### D8. Informe Cucumber Messages

NDJSON con un subconjunto de sobres: `meta`, `source`, `gherkinDocument`, `pickle`,
`stepDefinition`, `testRunStarted`, `testCase`, `testCaseStarted`, `testStepStarted`,
`testStepFinished`, `testCaseFinished`, `testRunFinished`. Nombres y campos **a verificar**
contra los JSON Schema de <https://github.com/cucumber/messages> (versión fijada en la spec al
empezar). Secretos redactados igual que en JSON/JUnit. Se valida en test con los esquemas
copiados como *fixtures* (sin red).

## Unificación de localizadores (U1, hecha 2026-12-06)

Antes de tocar el *runner*: `FindLocator`/`LocatorKind` (024, `find.rs`) desaparecen y `find` usa
el `Locator` de la 023 (`locator.rs`). Un solo tipo, una normalización (`normalize_text`) y una
regla de coincidencia (`name_matches`; en las sondas JS, `nameMatches` de `PROBE_TEMPLATE`,
compartida por `find` y `expect`):

| Aspecto | Antes | Ahora |
| --- | --- | --- |
| `ref` en `find` | rechazado por serde (campo desconocido) | rechazado por `validate` con `INVALID_ARGUMENT` («not ref») |
| `exact` en `text` | `find` sí (por defecto `false`); `expect` lo rechazaba | ambos; por defecto `false` |
| `text` de `expect` | subcadena **sensible** a mayúsculas | subcadena **insensible** a mayúsculas (regla común); `exact:true` = texto completo |
| Límite | `find` 2000 **bytes**; `expect` 2000 caracteres | 2000 **caracteres** en ambos (todo lo aceptado antes se sigue aceptando) |
| Normalización | `normalize_name` (024) y `normalize_text` (023) duplicadas | solo `normalize_text` |

Ampliación (U2, D6): `{name, exact?}` sin `role` = cualquier elemento con rol no vacío y ese
nombre accesible, en `find` (DOM y AX) y en `expect`; antes era `INVALID_ARGUMENT`. Lo usan los
pasos de Gherkin «cualquier rol».

Diferencia intencionada documentada: un localizador `{text}` de `expect` ahora también coincide
con otra capitalización. Los contratos JSON de ambos comandos se mantienen (todo lo válido
antes sigue siéndolo). Evidencia: `cargo test --locked` (protocolo 260), `e2e_s3_expect.py`
77/0/0 y `e2e_s3_snapshot_ax.py` 84/0/0 con el binario `cef-engine,recording`.

## Implementación (2026-12-06)

Decisión P1: **opción A** (`cucumber-expressions` 0.5.0, feature `into-regex`) detrás de
`gherkin/expr.rs` (una función `compile`); el resto del código no ve el crate. Dependencias
nuevas en `Cargo.lock`: `cucumber-expressions` 0.5.0 (MIT OR Apache-2.0), `nom` 8.0.0 (MIT;
queda junto a `nom` 7.1.3), `nom_locate` 5.0.0 (MIT), `derive_more` 2.1.1 (MIT), `convert_case`
0.10.0, `bytecount` 0.6.9, `unicode-xid` 0.2.6. `regex` ya estaba en el árbol. Binario release
sin CEF: 8 489 304 → 10 426 200 bytes (+1,94 MB, +23 %; incluye todo el código nuevo de la
spec, no solo el crate). `scripts/audit.sh`: licencias, *bans* y fuentes OK; 194 crates con
metadatos de licencia; `advisories FAILED` por tres avisos que no toca esta spec.

Módulos (`crates/nautaz-interfaces/src/gherkin/`): `expr.rs`, `params.rs`, `args.rs`,
`steps.rs` (65 definiciones ES/EN con id estable; detector de solapes por corpus de ejemplos al
arrancar → `GHERKIN_REGISTRY`), `suggest.rs`, `messages.rs`; `gherkin_runner.rs` reescrito
sobre ellos. Cucumber Messages: **35.0.0** (commit `1c414f7b` de `cucumber/messages`, solo
cambios de Dart después); esquemas copiados sin cambios con su licencia MIT en
`crates/nautaz-interfaces/tests/fixtures/cucumber-messages-35.0.0/`. El test los valida con un
validador mínimo (subconjunto de JSON Schema que usan) y el E2E con `jsonschema` 4.22 de
Python. Arreglo de paso: `client::daemon_call` conserva los detalles que el daemon aplana junto
a `code`/`message` (antes se perdían y `EXPECT_FAILED` llegaba sin `expected`/`actual`); y el
test `s021_r2_modern_tools_list_is_cacheable_and_typed` fijaba la versión de un `OnceLock`
compartido después de usarlo (carrera entre tests en paralelo), corregido.

| R | Estado | Evidencia |
| --- | --- | --- |
| R1 | hecho | `f32_step_registry_parses_spanish_and_english` intacto, `s025_r1_*`; `e2e_s2_gherkin.py` 14/14; `assets/demo.feature` 4/4, `demo_es.feature` 2/2 con CEF |
| R2 | hecho | `s025_r2_corpus_has_exactly_one_match_per_phrase`, `s025_r2_overlap_detector_flags_a_conflicting_definition` |
| R3 | hecho | `s025_r3_*`, `s025_state_param_maps_es_en_words`; E2E `INVALID_STEP_PARAMETER` en `--dry-run` |
| R4 | hecho | E2E: select, check/uncheck idempotente, hover, drag, upload y aserciones en EN y ES; fallo con `EXPECT_FAILED` y `expected`/`actual` en el informe |
| R5 | hecho | `s025_r5_*`, `s025_form_table_with_value_and_secret_headers`; E2E `form.fill`, `rows.see`, `type.doc`, `plan.run` |
| R6 | hecho | `s025_r6_plan_docstring_is_validated_by_plan_contract` (65 pasos, `op` desconocido, `space`/`lease`) |
| R7 | hecho | E2E: botón a los 800 ms con un contador que muta el DOM cada 50 ms; `AMBIGUOUS_ELEMENT` con 2 candidatos; `ELEMENT_NOT_FOUND` con candidatos |
| R8 | hecho | `s025_r8_list_steps_shape_and_order` + E2E |
| R9 | hecho | E2E sin `serve`: exit 0 (EN, ES), 1 (errores de argumento/parámetro) |
| R10 | hecho | `s025_r10_*` + E2E `suggest` determinista |
| R11 | hecho | `s025_r11_messages_envelopes_validate_against_schemas` + E2E (`jsonschema`, 0 errores; también con fallos: `FAILED`/`UNDEFINED`/`suggestion`) |
| R12 | hecho | `s025_r12_dry_run_and_messages_redact_secrets`; E2E: secreto ausente de NDJSON, JSON, JUnit, stdout/stderr y logs del daemon |
| R13 | hecho | el runner solo habla con el socket; las dependencias nuevas no hacen red ni E/S |
| R14 | hecho | tamaño medido (arriba); `audit.sh` limpio tras `840aebe` (advisories, bans, licencias y fuentes) |

Desviaciones respecto al diseño:

- `--list-steps` devuelve un objeto `{steps, parameterTypes, roles}`, no un array: los tipos y
  los roles válidos hacen falta para escribir pasos sin leer código.
- D6: sin *fallback* a `snapshot` cuando el daemon no tiene `find` (todos los daemons de esta
  versión lo tienen).
- Los pasos de campo solo casan `textbox`/`searchbox`/`combobox`/`spinbutton`: un
  `contenteditable` sin rol no se encuentra (se documenta: clic + `I type`).
- `rows.see` busca una fila cuyo nombre contenga las celdas unidas por espacios: exige celdas
  contiguas y en orden.
- `type.doc` envía cada salto de línea como `Enter` (`type` rechaza caracteres de control).
- `I see "text"` pasa a ser `expect` de texto (contiene, sin distinguir mayúsculas), no `wait`.
- `--messages`/`--json-report`/`--junit` se rechazan con `--dry-run`/`--list-steps`.
- El rechazo de solapes no se puede provocar desde un `.feature` (el registro es estático): se
  cubre con el test del detector, no con el E2E.

Evidencia (Linux, CEF 154, headless, binario `cef-engine,recording`):
`e2e_s3_gherkin025.py` 23/23, `e2e_s2_gherkin.py` 14/14 (ahora también sin display),
`e2e_s3_expect.py` 77/0/0, `e2e_s3_snapshot_ax.py` 84/0/0, `e2e_s2.py --headless` 171/171;
demos de la skill con `demo_fixture.py`: `demo_typed.feature` 2/2, `demo.feature` 4/4,
`demo_es.feature` 2/2. `cargo test --locked` 619 (69 interfaces, 261 protocolo),
`-p nautaz-desktop` 146, `cargo fmt --check`, clippy de `nautaz-interfaces` sin avisos,
`cargo check --features cef-check,desktop`, `check_examples.py` 340 ejemplos / 0 fallos.

Pendiente / candidatos a spec de seguimiento: alias declarativos por proyecto (P2), reutilizar
el espacio dentro de un `Rule` (P3), `--step-timeout` (P4), secretos en `plan.run` (P5),
rellenar `{role}` en las plantillas de `suggest` (hoy queda `{role}` literal), y localizar
campos `contenteditable` sin rol.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R1 | Las 14 frases actuales siguen funcionando igual (salvo D6) | TDD: tabla de `f32_step_registry_parses_spanish_and_english` intacta; E2E `e2e_s2_gherkin.py` en verde; `assets/demo*.feature` pasan |
| R2 | Registro con exactamente una coincidencia por frase del corpus | TDD de solapes (falla si se añade una expresión que pisa otra) |
| R3 | Parámetros tipados validados en carga (`{role}`, `{key}`, `{secret}`, `{duration}`, `{state}`) | TDD: rol fuera de la lista, `I press the Enter key`, `espero 2 h` → error con línea |
| R4 | Pasos nuevos de D4 | E2E sobre fixture: select, check/uncheck idempotente, hover, drag, upload, aserciones (pasa y falla con `EXPECT_FAILED` y `expected`/`actual` en el informe) |
| R5 | Tablas y DocStrings con significado; nada ignorado | TDD: `UNEXPECTED_STEP_ARGUMENT`/`MISSING_STEP_ARGUMENT`; Outline sustituye en celdas y DocString; E2E `form.fill`, `rows.see`, `type.doc`, `plan.run` |
| R6 | `plan.run` valida el JSON con el contrato de plan | TDD: plan con 65 pasos u `op` desconocido falla en carga |
| R7 | Resolución con espera, modo identidad y candidatos | E2E: botón que aparece a los 800 ms; mutación ajena entre localizar y pulsar no da `STALE_REFERENCE`; ambigüedad lista candidatos |
| R8 | `--list-steps` | TDD (forma, orden estable) + E2E |
| R9 | `--dry-run` sin daemon | E2E sin `serve` arrancado: exit 0/1/2 según el caso |
| R10 | `suggest` y sugerencias en `UNKNOWN_STEP` | TDD (top-3 deterministas, desempate) |
| R11 | `--messages` NDJSON válido contra los esquemas | TDD con los esquemas como *fixtures* + E2E |
| R12 | Redacción de secretos en todos los informes y salidas nuevas | TDD + E2E con `--secret` |
| R13 | Sin LLM ni red externa en ejecución | revisión de dependencias; ninguna llamada fuera del socket |
| R14 | Auditoría de dependencias | `scripts/audit.sh` limpio; tamaño del binario antes/después anotado |

## TDD

Casos que deben fallar primero (`nautaz-interfaces`, `s025_*`):

1. `s025_r1_legacy_phrases_resolve_to_same_actions` (las 14 ES/EN, con y sin comillas en
   `press`).
2. `s025_r2_corpus_has_exactly_one_match_per_phrase`.
3. `s025_r2_overlap_detector_flags_a_conflicting_definition`.
4. `s025_r3_role_param_rejects_unknown_roles`.
5. `s025_r3_key_param_uses_key_chord_parse`.
6. `s025_r3_duration_accepts_ms_and_s_bounded`.
7. `s025_r3_secret_param_canonicalizes_like_secret_store`.
8. `s025_state_param_maps_es_en_words`.
9. `s025_r5_unexpected_and_missing_step_arguments`.
10. `s025_r5_outline_substitutes_in_tables_and_docstrings`.
11. `s025_form_table_with_value_and_secret_headers`.
12. `s025_r6_plan_docstring_is_validated_by_plan_contract`.
13. `s025_r8_list_steps_shape_and_order`.
14. `s025_r10_suggestions_top3_deterministic`.
15. `s025_r11_messages_envelopes_validate_against_schemas`.
16. `s025_r12_dry_run_and_messages_redact_secrets`.

## Pruebas E2E

`examples/e2e_s3_gherkin025.py` (nuevo, headless con `serve`): fixture con formulario,
select, casillas, lista arrastrable, `<input type=file>`, contenido tardío y tabla; features de
prueba en `examples/features/` (EN y ES). Cubre R1, R4–R7, R9, R11, R12. Regresiones:
`e2e_s2_gherkin.py`, demos de `skills/nautaz-browser/assets/`.

## Evidencia esperada

- `cargo test --locked` con los `s025_*` y los `f32_*` intactos.
- `e2e_s3_gherkin025.py` N/0 y `e2e_s2_gherkin.py` en verde.
- `scripts/audit.sh` limpio; tamaño del binario antes/después.
- `gherkin.md` y `SKILL.md` actualizados con el vocabulario generado desde `--list-steps`.

## Riesgos

- **Solapes al crecer el vocabulario** (p. ej. `pulso el botón {string}` frente a
  `pulso {key}` y `pulso el {role} {string}`): mitigado por R2, que convierte cada solape en un
  test rojo.
- **`{string}` con comillas simples** pasa a aceptarse: un paso que antes era `UNKNOWN_STEP`
  puede resolverse ahora. Aceptable; documentarlo.
- **Dependencia 0.x y `nom` duplicado** (opción A). Mitigación: módulo de una función, opción B
  disponible.
- **Espera automática** cambia el tiempo de los escenarios que fallan (esperan hasta 5 s antes
  de fallar). Documentar; `--step-timeout` queda como pregunta (P4).
- **Cucumber Messages** evoluciona por versiones: fijar la versión del esquema y validar con
  *fixtures*.

## Dependencias

- **023 (obligatoria):** aserciones, estados y `EXPECT_FAILED` con `expected`/`actual`.
- **024 (opcional):** `find` para `{role} {string}`; sin ella, snapshot DOM.
  Antes, unificar `FindLocator` (024, `find.rs`) con `Locator` (023, `locator.rs`): `exact` en
  `text`, sin `ref` en `find`, límite en bytes/caracteres y `normalize_name`/`normalize_text`.
- 007 (hecha): refs en modo identidad.

## Preguntas abiertas

- P1. ~~Opción A (crate) u opción B (*matcher* propio)~~ — resuelta: A (ver «Implementación»).
- P2. ¿Permitir definiciones de paso del usuario como alias declarativos (`alias "frase" =>
  id`) en un fichero junto al `.feature`? Fuera de esta spec; abre la puerta a vocabulario por
  proyecto sin código.
- P3. ¿Un espacio por escenario sigue siendo obligatorio o se permite reutilizar el espacio en
  un `Rule`?
- P4. ¿`--step-timeout` global? Hoy 5 s fijos (`STEP_TIMEOUT_MS`).
- P5. ¿El DocString de `plan.run` puede referirse a secretos (`${secret_NAME}` como
  `valueFromSecret` de la evidencia F38)?
