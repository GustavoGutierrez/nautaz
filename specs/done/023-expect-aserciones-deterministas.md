# 023 — `expect`: aserciones deterministas con reintento y diferencia visual

> **Estado:** done — 2026-12-06 — R1–R17 verificados con pruebas unitarias y E2E reales
> (`e2e_s3_expect.py` 77/0/0, regresiones en verde; ver «Evidencia»); cerrada por decisión del
> usuario con la evidencia automática. Lo no cubierto (iframes cross-origin, máscara animada,
> `e2e_s2_mcp.py`) y las preguntas P6/P7 pasan a la spec 029
> ([`backlog/029-expect-seguimiento.md`](../backlog/029-expect-seguimiento.md)). Base para la
> 025 (Gherkin); incluye la capacidad 8 (diferencia visual).

## Problema

Hoy un agente o un runner solo puede **esperar** (`wait`) o **leer** (`snapshot`, `text`,
`status`) y comparar por su cuenta. Faltan aserciones de primera clase:

1. `wait` solo responde «se cumplió» o `WAIT_TIMEOUT`
   (`crates/nautaz-cef/src/engine.rs`, `wait_for_condition`). No dice qué había en la página
   cuando falló (`actual`), ni cuántos intentos hizo, ni permite negar la condición.
2. Las condiciones de `wait` (`crates/nautaz-protocol/src/wait.rs`, `WaitCondition`) no cubren
   el valor de un campo, el número de elementos, el título, el estado (`checked`, `disabled`,
   `focused`…) ni atributos. `text` es una subcadena **sin distinguir mayúsculas** de
   `document.body.innerText` (`WAIT_TEXT_BODY`), y `role` compara el nombre por subcadena sin
   distinguir mayúsculas (`WAIT_ROLE_BODY`).
3. El runner Gherkin implementa sus verificaciones con `wait` y comparaciones propias
   (`crates/nautaz-interfaces/src/gherkin_runner.rs`, `StepAction::See`/`UrlContains`,
   `NoConsoleErrors`); cada consumidor reinventa la comparación y el mensaje de error.
4. En un `plan` un fallo de paso solo conserva `code` y `message`: `run_plan`
   (`engine.rs`) escribe `"error":{"code":…,"message":…}` y descarta `details`. Una aserción
   fallida dentro de un plan perdería `expected`/`actual`.
5. No hay regresión visual: `screenshot` (`engine.rs` `take_screenshot`: viewport, fullPage,
   element, clip) escribe un PNG pero nada lo compara con una referencia.

Productos comparables ya lo ofrecen: Playwright MCP 0.0.86 expone `verify_*` con
`--caps=testing`; Playwright `expect` reintenta hasta un plazo.

## Objetivo

Un comando `expect` que compruebe **una** condición sobre un espacio con reintento hasta
`timeoutMs`, devuelva `expected`/`actual`/`attempts`/`elapsedMs`, falle con un código tipado
(`EXPECT_FAILED`) y funcione igual por CLI/socket, MCP (`observe`) y como paso de `plan`/`run`
(respetando `stopOnError`). Sin heurísticas ni LLM: el resultado es determinista para el mismo
DOM.

## Alcance / no alcance

Dentro:

- Comando `expect` (socket/CLI, stdin, ventana por socket) y paso de plan `op:"expect"`.
- Aserciones: texto visible, URL, título, número de elementos, estado de un elemento, valor de
  un campo, texto de un elemento, atributo; negación `not`.
- Aserción visual `kind:"screenshot"`: captura (viewport, elemento o recorte) comparada con una
  imagen de referencia guardada, con tolerancia por píxel y umbral de píxeles distintos;
  comparación en Rust puro.
- Localizador común (`Locator`): `ref`, `role`+`name`, `text`, `selector`; reutilizable por la
  spec 024 (`find`) y la 025 (Gherkin).
- Redacción de valores sensibles en `actual`, registro en la evidencia F38, MCP `observe`.
- `details` de los errores de paso en `plan` (necesario para que el fallo sea útil).

Fuera:

- Comparación de árboles/snapshots: la cubre el modo `delta` de la spec 024 (diferencia por
  `ref` entre dos snapshots).
- Comparación perceptual avanzada (SSIM, detección de antialias tipo *pixelmatch*): pregunta
  abierta P6; v1 usa distancia de color por píxel.
- `fullPage` en la aserción visual (no garantiza fixed/sticky/lazy-load, ver F30).
- Aserciones de red (`response`): `WaitCondition::Response` sigue `UNSUPPORTED_CONDITION`.
- Aserciones sobre consola o recursos (la 025 conserva su paso de consola actual).
- Aserciones «suaves» (acumular fallos sin parar): `stopOnError:false` del plan ya lo cubre.
- Modo AX nativo para resolver `role`/`name` (spec 024); aquí se usa el probe DOM existente.
- Cambiar `wait`: sigue igual, sin `actual` ni `not` (compatibilidad).

## Estado actual verificado

| Pieza | Dónde | Relevancia |
| --- | --- | --- |
| Probe con nonce por `console.log` | `engine.rs`, `run_probe` + `PROBE_TEMPLATE` | canal para leer estado; incluye `resolveRef`, `refFor`, `info`, `roleOf`, `nameOf`, `isVisible`, `isEditable`, `deepActive`, `deepRoots`, `isSensitiveField`, `safeValue` |
| Bucle de espera | `engine.rs`, `wait_for_condition` / `condition_matches` | cancelación (`CancelContext::check`), *crash* del renderer, `pollMs` ≥10 ms, `WAIT_TIMEOUT` con el último error de probe |
| URL/título | estado del host (`state.url`, `state.title`) | sin probe, como `WaitCondition::Url` |
| Refs ligadas al elemento | `nautaz-protocol/src/refs.rs` (`ref_check`, `RefCheck`), `resolveRef` en el probe | `revision` opcional = modo estricto; `STALE_REFERENCE` |
| Límites | `nautaz-protocol/src/limits.rs` | `DEFAULT_TIMEOUT_MS` 5 000, `MAX_TIMEOUT_MS` 30 000, `DEFAULT_POLL_MS` 100 |
| Secretos por valor | `nautaz-protocol/src/observe.rs`, `SecretValues::scrub`/`scrub_value`; aplicado a la respuesta en `engine.rs` | `actual` pasa por el mismo borrado |
| Evidencia | `nautaz-protocol/src/evidence.rs`, `record_command` (solo `code`), `derive_reexecution_plan` | las aserciones no se graban hoy con `expected`/`actual` |
| Plan | `nautaz-protocol/src/plan.rs` (`PlanStep`), `engine.rs` `run_plan`, `plan_step_may_have_effects` | nuevo paso de solo lectura |
| MCP | `nautaz-interfaces/src/mcp.rs` `map_observe`; `mcp/catalog.rs` | presupuesto del catálogo ≤ 13 000 B (test en `mcp.rs`); antes 12 631 B, con `expect` 12 890 B |

## Diseño

### Forma del protocolo

```jsonc
// Petición
{"method":"expect","params":{
  "space":"S1",
  "assert":{"kind":"state","locator":{"role":"button","name":"Enviar"},"state":"enabled"},
  "not":false,            // opcional, por defecto false
  "timeoutMs":5000,       // 0..=30000; 0 = una sola evaluación, sin reintento
  "pollMs":100            // 10..=1000
}}
```

Tipos de aserción (`assert.kind`, `deny_unknown_fields`):

| `kind` | Campos | Pasa cuando |
| --- | --- | --- |
| `text` | `text`, `match?` (`contains`\|`exact`), `ignoreCase?`, `locator?` | el texto visible de la página (o del elemento único del localizador) contiene / es igual a `text` tras normalizar espacios |
| `url` | `url`, `match?` (`contains`\|`equals`\|`regex`) | la URL actual del espacio cumple |
| `title` | `title`, `match?` (`contains`\|`equals`\|`regex`) | el título cumple |
| `count` | `locator`, `equals?` \| `min?`/`max?` | el número de coincidencias visibles cumple (al menos uno de los tres) |
| `state` | `locator`, `state` | el elemento único está `visible`, `hidden`, `enabled`, `disabled`, `checked`, `unchecked`, `focused` o `editable` |
| `value` | `locator`, `value`, `match?` (`exact`\|`contains`\|`regex`) | el valor del campo único cumple |
| `attribute` | `locator`, `name`, `value?`, `match?` | el atributo existe (sin `value`) o su valor cumple |
| `screenshot` | `baseline`, `mode?` (`viewport`\|`element`\|`clip`), `ref?`, `clip?`, `threshold?`, `maxDiffPixels?` \| `maxDiffRatio?`, `mask?`, `updateBaseline?` | la captura coincide con la referencia dentro de la tolerancia (ver «Diferencia visual») |

Localizador (`Locator`, compartido con 024/025; `nautaz-protocol/src/locator.rs`):

```jsonc
{"ref":"r12"}                          // + "revision" opcional (modo estricto, spec 007)
{"ref":"f2:r9"}                        // ref de frame cross-origin (F24)
{"role":"button","name":"Enviar"}      // "exact": true por defecto; false = subcadena
{"text":"Pedido confirmado"}           // elemento más interno cuyo texto visible coincide
{"selector":"#total"}                  // CSS; atraviesa shadow abierto e iframes same-origin
```

Exactamente una estrategia (`role` admite `name`); sin `name`, `role` cuenta todos los nodos
con ese rol. `name` exacto distingue mayúsculas, como el runner Gherkin actual
(`find_field`/`find_clickable` comparan con `==`); el nombre ya llega con los espacios
colapsados por `nameOf` cuando sale del texto interno, y `expect` normaliza también el valor
pedido. Las coincidencias se limitan a elementos visibles
salvo para `state:"hidden"` y `count`, que cuentan solo visibles (una coincidencia oculta no
cuenta).

Semántica de unicidad: las aserciones de elemento (`state`, `value`, `attribute`, `text` con
`locator`) exigen **exactamente una** coincidencia. 0 o >1 no pasa en ese intento y se sigue
reintentando; si se agota el plazo el fallo indica `reason:"noMatch"` o `"ambiguous"` con
hasta 5 candidatos (`ref`, `role`, `name` recortado a 80). Excepción: `state:"hidden"` pasa
con 0 coincidencias (como Playwright).

`not:true` invierte el resultado de la comparación; con `not`, `noMatch`/`ambiguous` no pasan
salvo en `hidden`/`count` (una negación no debe pasar porque el localizador esté mal escrito).

### Diferencia visual (`kind:"screenshot"`)

```jsonc
{"method":"expect","params":{"space":"S1","timeoutMs":3000,"assert":{
  "kind":"screenshot","baseline":"checkout-resumen","mode":"element","ref":"r18",
  "threshold":0.1,"maxDiffRatio":0.001,"mask":[{"ref":"r22"}]}}}
```

- **Captura**: reutiliza `take_screenshot` (`viewport`, `element` por ref, `clip`) con
  `cursor:false` y superposiciones Canopy ocultas (`hideOverlays`, spec 015). Sin `fullPage`.
- **Referencias**: `baseline` es un nombre (`[a-z0-9][a-z0-9._-]{0,63}`, sin separadores de
  ruta); el archivo vive en `<screenshots>/baselines/<name>.png` (carpeta de capturas de la spec
  019, `nautaz-runtime/src/artifact_dirs.rs`) con un *sidecar* `<name>.json` (ancho, alto, DPR,
  `mode`, `userAgent` y URL redactada). Ficheros 0600, como el resto de artefactos.
- **Sin referencia**: `EXPECT_BASELINE_MISSING` salvo `updateBaseline:true`, que la escribe y
  responde `passed:true, baselineCreated:true`. `updateBaseline:true` con referencia existente
  la reemplaza (`baselineUpdated:true`). Con lease si el espacio lo tiene (escribe un archivo
  que otras ejecuciones usarán); sin `updateBaseline` es lectura.
- **Comparación** (pura, `nautaz-protocol/src/visual_diff.rs`, TDD) sobre `CaptureImage` RGBA
  (`nautaz-protocol/src/capture.rs`): tamaños distintos → `reason:"sizeMismatch"`; DPR del
  *sidecar* distinto → `reason:"environmentMismatch"`; si no, un píxel es distinto cuando su
  distancia de color normalizada (YIQ ponderada, 0..1) supera `threshold` (0.1 por defecto).
  Pasa si los píxeles distintos ≤ `maxDiffPixels` o su proporción ≤ `maxDiffRatio` (por defecto
  `maxDiffPixels:0`). `mask` (refs o recortes) excluye zonas dinámicas.
- **Diff**: al fallar se escriben `<screenshots>/diffs/<uuid>-actual.png` y `-diff.png`
  (píxeles distintos en rojo sobre la captura atenuada); `details.actual` lleva
  `{diffPixels, diffRatio, width, height, actualPath, diffPath}`. La decodificación y el
  codificado PNG se quedan en `nautaz-cef` (crate `png` 0.18 ya usado por `encode_png`);
  `nautaz-protocol` no gana dependencias.
- **Reintento**: recaptura hasta que coincida o venza el plazo (las animaciones se asientan);
  `pollMs` mínimo 250 para esta aserción. Recomendado con `emulation` `reducedMotion:"reduce"`.
- **Redacción**: una captura no se puede redactar por valor; la referencia y el diff son
  artefactos locales como cualquier `screenshot` y no se incrustan en la respuesta. La evidencia
  guarda rutas, no imágenes.

### Resultado

```jsonc
// Pasa
{"passed":true,"kind":"value","not":false,
 "expected":{"value":"Madrid","match":"exact"},
 "actual":{"value":"Madrid","ref":"r31"},
 "attempts":3,"elapsedMs":212,"navigationId":4}
```

```jsonc
// Falla: error tipado
{"error":{"code":"EXPECT_FAILED",
  "message":"expected value of {role:textbox,name:Ciudad} to equal \"Madrid\"; actual \"Madri\"",
  "details":{"kind":"value","not":false,"reason":"mismatch",
    "expected":{"value":"Madrid","match":"exact"},
    "actual":{"value":"Madri","ref":"r31"},
    "attempts":50,"elapsedMs":5004,"navigationId":4}}}
```

`reason`: `mismatch`, `noMatch`, `ambiguous`. Otros errores conservan su código y no se
reintentan: `INVALID_ARGUMENT` (validación), `STALE_REFERENCE` con `revision` (estricto; sin
`revision` una ref desconectada cuenta como `noMatch`), `RENDERER_CRASHED`, `DIALOG_OPEN`,
`CANCELLED`, `INVALID_SELECTOR`. `PROBE_FAILED` transitorio se reintenta y su último mensaje se
añade al fallo, como en `wait`.

### Redacción

- `actual.value` de un campo sensible (`isSensitiveField` del probe, o la heurística host
  `snapshot_value_is_sensitive`) sale como `"[redacted]"`, sin longitud; `expected.value` en
  ese caso también se redacta en la respuesta y la evidencia (puede ser un secreto).
- `actual` y `message` pasan por `SecretValues::scrub_value` como el resto de respuestas.
- Textos de `actual` acotados: 200 caracteres para `text`/`value` con `actualTruncated:true`.

### Plan, MCP y evidencia

- `PlanStep::Expect` (`op:"expect"`, mismos campos salvo `space`, más `as`), interpolación
  `${name}` en `text`/`value`/`url`/`title`/`name`/`selector`/`ref`. De solo lectura: se añade a
  `plan_step_may_have_effects` como sin efectos. Su fallo cuenta como paso fallido y respeta
  `stopOnError` (ya implementado por `should_stop_plan`).
- `run_plan` añade `details` (ya redactados) al `error` de cada paso cuando existen. Cambio
  aditivo para todos los pasos.
- MCP: `observe` `action:"expect"` (lectura; la anotación `readOnlyHint:true` sigue siendo
  correcta) y paso `expect` en `run`. Campos nuevos mínimos en el catálogo (`assert`, `not`);
  ver riesgo de presupuesto.
- Evidencia: `record_command` guarda `op:"expect"` con `code`; se añade
  `data.assertion` = `{kind, not, reason?, expected, actual}` ya redactado y acotado a
  `MAX_EVIDENCE_ARGS_BYTES`. `derive_reexecution_plan` **incluye** las aserciones como pasos
  (`plan_keys("expect")`): el plan de reejecución verifica, además de repetir. `expect` no
  captura fotograma (sin efectos).
- `capabilities.expect`: `{kinds:[…], states:[…], locators:[…], maxTimeoutMs:30000}`.

### Implementación prevista

| Capa | Dónde | Qué |
| --- | --- | --- |
| Validación y comparación pura | `nautaz-protocol/src/expect.rs` + `locator.rs` (TDD) | `ExpectQuery`, `Assertion`, `Locator::validate`, `normalize_text`, `compare(assertion, observation) -> Outcome`, inversión `not`, unicidad, redacción de `actual`, mensaje |
| Error | `nautaz-protocol/src/error.rs` | `CommandError::expect_failed(details)` |
| Probe | `engine.rs`, `EXPECT_PROBE_BODY` | devuelve observaciones crudas (coincidencias con `ref`, `role`, `name`, `visible`, `enabled`, `checked`, `focused`, `editable`, `sensitive`, valor/atributo/texto acotados); **no** decide si pasa |
| Bucle | `engine.rs`, `expect_with_retry` | mismo patrón que `wait_for_condition` (cancelación, *crash*, `pollMs`, plazo); URL/título desde el estado del host |
| Plan/MCP/evidencia | `plan.rs`, `mcp.rs`, `mcp/catalog.rs`, `evidence.rs` | ver arriba |
| Documentación | `skills/nautaz-browser/references/commands.md`, `skills/nautaz-browser/scripts/check_examples.py` | ejemplos verificados |

La decisión «pasa / no pasa» vive en Rust puro para poder probarla sin CEF; el JS solo observa.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R1 | `expect` valida su entrada antes de tocar la página | TDD: `kind` desconocido, campos extra, localizador con 0 o 2 estrategias, `count` sin límites, `min>max`, `timeoutMs>30000`, `pollMs` fuera de 10..=1000, regex inválida o >1 000 caracteres, textos >2 000 → `INVALID_ARGUMENT` |
| R2 | Reintento hasta `timeoutMs`; `timeoutMs:0` evalúa una vez | E2E: elemento que aparece a los 600 ms pasa con `attempts>1`; `timeoutMs:0` falla al instante con `attempts:1` |
| R3 | Resultado con `expected`, `actual`, `attempts`, `elapsedMs`, `navigationId` | TDD (forma) + E2E |
| R4 | Fallo = `EXPECT_FAILED` con `details.reason` (`mismatch`/`noMatch`/`ambiguous`) y hasta 5 candidatos | TDD + E2E (dos botones con el mismo nombre → `ambiguous`) |
| R5 | `not` invierte; no pasa por un localizador sin coincidencias salvo `hidden`/`count` | TDD (tabla de verdad) + E2E |
| R6 | Estados `visible`, `hidden`, `enabled`, `disabled`, `checked`, `unchecked`, `focused`, `editable` con la misma definición que el probe (`isVisible`, `disabled`/`aria-disabled`, `checked`/`aria-checked`, `deepActive`, `isEditable`) | E2E sobre fixture con cada estado, en DOM, shadow abierto e iframe same-origin |
| R7 | Localizadores `ref` (identidad y estricto), `role`+`name` (exacto y subcadena), `text`, `selector`; `f<n>:r<m>` | E2E; `STALE_REFERENCE` solo con `revision` |
| R8 | URL y título con `contains`/`equals`/`regex` sin probe | TDD + E2E; la URL comparada es la del estado, la mostrada en `actual` va redactada (`redact_display_url`) |
| R9 | Valores sensibles redactados en `actual`, `expected`, mensaje y evidencia | TDD + E2E: `value` de `type=password` nunca aparece ni su longitud |
| R10 | Paso de plan `expect` con interpolación, `as` y `stopOnError` | E2E: plan con `expect` fallido y `stopOnError:true` se detiene en ese paso con `details`; con `false` sigue |
| R11 | `details` de los errores de paso en `plan` | E2E: el paso fallido lleva `details` redactados |
| R12 | MCP `observe action:"expect"` y paso `expect` en `run` | E2E `e2e_s2_mcp.py` ampliado; test de presupuesto del catálogo en verde |
| R13 | Evidencia F38 con `data.assertion` y aserciones en `reexecution` | TDD (`evidence.rs`) + E2E (`timeline.json`) |
| R14 | Cancelación prioritaria y *crash* del renderer como en `wait` | E2E: `cancel` durante `expect` → `CANCELLED` en ≤0,2 s |
| R15 | `expect` no necesita lease ni produce efectos (salvo `updateBaseline`) | E2E: con lease de otro dueño, `expect` responde |
| R16 | Aserción visual por `viewport`/`element`/`clip` con `threshold`, `maxDiffPixels`/`maxDiffRatio` y `mask` | TDD (`visual_diff.rs`) + E2E: misma página pasa; cambio de color de un botón falla con `diffPixels>0` y PNG de diff; máscara sobre un reloj pasa |
| R17 | Referencias: nombre validado, `EXPECT_BASELINE_MISSING`, `updateBaseline`, *sidecar* y `environmentMismatch` | TDD (nombres, decisión) + E2E (crear, reutilizar, DPR 2 frente a referencia DPR 1) |

## TDD

Casos que deben fallar primero (`nautaz-protocol`, nombres `s023_*`):

1. `s023_r1_rejects_unknown_kind_and_extra_fields`.
2. `s023_r1_locator_requires_exactly_one_strategy` (incluye `name` sin `role`).
3. `s023_r1_count_requires_a_bound_and_min_le_max`.
4. `s023_r1_regex_is_validated_and_bounded`.
5. `s023_normalize_text_collapses_whitespace_and_nbsp`.
6. `s023_text_contains_exact_ignore_case_matrix`.
7. `s023_r5_not_truth_table` (pasa/no pasa × `not` × `noMatch`/`ambiguous`/`mismatch`).
8. `s023_r4_unique_match_reports_ambiguous_with_five_candidates`.
9. `s023_hidden_passes_with_zero_matches`.
10. `s023_r6_state_from_observation` (cada estado a partir de banderas crudas).
11. `s023_r8_url_title_match_modes`.
12. `s023_r9_sensitive_actual_and_expected_are_redacted_without_length`.
13. `s023_actual_text_truncated_at_200_with_flag`.
14. `s023_plan_step_expect_parses_interpolates_and_has_no_effects`.
15. `s023_r13_evidence_records_assertion_and_reexecution_keeps_expect`.
16. `s023_failure_message_is_stable` (mensaje determinista para el mismo `Outcome`).
17. `s023_r16_identical_images_have_zero_diff`.
18. `s023_r16_threshold_ignores_small_color_changes_and_counts_large_ones`.
19. `s023_r16_max_diff_pixels_and_ratio_decide_pass`.
20. `s023_r16_mask_excludes_pixels`.
21. `s023_r16_size_mismatch_reason`.
22. `s023_r16_diff_image_marks_changed_pixels`.
23. `s023_r17_baseline_name_rejects_paths_and_bad_chars`.
24. `s023_r17_environment_mismatch_on_dpr`.

## Pruebas E2E

`examples/e2e_s3_expect.py` (nuevo, headless: `env -u DISPLAY -u WAYLAND_DISPLAY`), fixture
local con: texto tardío, contador de filas, formulario con campos (incluido `password`),
casilla, botón deshabilitado y habilitado tras 500 ms, foco, atributos, shadow abierto, iframe
same-origin y uno cross-origin, más un botón cuyo color cambia y un reloj para la máscara. Cubre R2–R17 por CLI y por `plan`. Regresiones: `e2e_s2.py
--headless`, `e2e_s2_plan.py`, `e2e_s2_evidence.py`, `e2e_s2_mcp.py --headless`.

## Evidencia esperada

- `cargo test --locked` en verde con los `s023_*`.
- `e2e_s3_expect.py` N/0 headless y regresiones listadas.
- `check_examples.py` con los ejemplos nuevos de `commands.md`.
- Catálogo MCP medido (`bench/mcp_sizes.py`) dentro del presupuesto acordado.

## Riesgos

- **Determinismo visual.** Las fuentes, el rasterizado (headless con SwiftShader frente a la
  ventana con GPU, spec 004/010) y las animaciones cambian píxeles. Las referencias deben
  crearse y compararse en el mismo modo (el *sidecar* guarda DPR y user agent; se valora añadir
  el modo headless/ventana). Sin garantía entre máquinas.

- **Presupuesto del catálogo MCP.** El test de `mcp.rs` exige `tools/list` ≤ 13 000 B; medía
  12 631 B. Resuelto (P3): esquema compacto (`assert` como objeto con `kind` obligatorio y una
  frase; `not`; `expect` en las acciones de `observe` y en las `op` de `run`) → 12 890 B. La
  regla acordada era subir el límite a la cifra medida redondeada a los 500 B siguientes, que
  da 13 000 B: el límite no cambia.
- **Diferencia con `wait`.** `wait text` no distingue mayúsculas; `expect text` sí por defecto
  (`ignoreCase:false`). Documentarlo; la 025 debe elegir explícitamente.
- **Coste del sondeo.** Cada intento ejecuta un probe (~ms). Con `pollMs` 100 y 30 s son ≤300
  probes; aceptable, igual que `wait`.
- **Regex.** `regex` ya está en `Cargo.lock` (1.13.1, transitiva) pero no es dependencia directa
  de `nautaz-protocol`; añadirla no trae crates nuevos. El motor es lineal (sin ReDoS); límite
  de longitud igualmente.
- **`text` por localizador `text`.** Elegir el elemento «más interno» con ese texto es una
  heurística; puede ser ambiguo en listas. Se documenta y se recomienda `role`+`name`.

## Dependencias

- Ninguna previa. La 024 (`find`) reutiliza `Locator`; si la 024 se implementa antes, crea
  `locator.rs` y esta spec lo reutiliza.
- La 025 (Gherkin) depende de esta spec para sus pasos de verificación.

## Preguntas abiertas

- P1. ¿`expect` debe aceptar varias aserciones (`all`) en una llamada, como `wait all`? Propuesta:
  no en v1; el plan ya compone.
- P2. ¿`act` debería aceptar `expect` como postcondición además de `wait`? Útil para agentes;
  aplazado.
- P3. Presupuesto del catálogo MCP: resuelto, 12 890 B con el límite de 13 000 (ver Riesgos).
- P4. ¿`regex` en `text` de página? Propuesta: no (coste sobre `innerText` completo); solo en
  URL, título, valor y atributo.
- P5. ¿Exponer `expect` en la ventana (inspector)? Fuera de alcance salvo petición.
- P6. ¿Algoritmo con detección de antialias (como *pixelmatch*) o SSIM en una v2? v1: solo
  distancia YIQ por píxel con `threshold`, sin antialias ni SSIM
  (`capabilities.expect.visual.antialiasDetection:false`).
- P7. ¿Carpeta propia `baselines` en `artifacts` (con flag/env como las demás) en vez de
  `<screenshots>/baselines`? Las referencias se versionan con el proyecto del usuario; una
  carpeta configurable por separado facilitaría guardarlas en su repositorio.

## Decisiones de implementación

- Una aserción por llamada (P1: no `all`; el `plan` compone).
- `not` se rechaza en `screenshot` (`INVALID_ARGUMENT`); `maxDiffPixels` y `maxDiffRatio` son
  excluyentes; `environmentMismatch` falla en el primer intento, sin reintentar.
- Los localizadores que no son `ref` solo ven elementos visibles; un `ref` devuelve su elemento
  aunque esté oculto. Un `ref` sin `revision` que ya no existe cuenta como sin coincidencia
  (`noMatch`); con `revision`, `STALE_REFERENCE`.
- `not` con `state` distinto de `hidden` sobre un localizador sin coincidencias da `noMatch`
  (R5), también `not visible`: para «no se ve» se usa `state:"hidden"`.
- El texto de página se lee hasta 500 000 caracteres (`pageTextTruncated`).
- Máscaras en px CSS del viewport; `ref` en máscaras y `element` solo de nivel superior.
- Referencias en `<screenshots>/baselines/<nombre>.png` + `.json` (tamaño, DPR, modo, user
  agent, URL redactada) y fallos en `<screenshots>/diffs/<uuid>-{actual,diff}.png`, todo 0600.
  La retención F47 no entra en esas subcarpetas (no recursiva): las referencias no se podan.
- MCP: el fallo de `expect` (`EXPECT_*`) es `isError:true` y su texto conserva los `details`
  (el daemon los aplana junto a `code`/`message`; el puente MCP los vuelve a agrupar).
- `regex` 1 pasa a dependencia directa de `nautaz-protocol` (ya estaba en `Cargo.lock`).

## Evidencia

Linux x86_64, 2026-12-06, binario debug `--features cef-engine,recording`, headless.

- `cargo test --locked`: 559 (106 raíz + 2 arquitectura + 3 contrato + 24 import + 37
  interfaces + 233 protocolo + 109 runtime + 10 theme + 35 update), 30 `s023_*` en el
  protocolo y 2 en `nautaz-interfaces`; `cargo test --locked -p nautaz-desktop`: 146.
- `cargo fmt --check`, `cargo clippy` de los crates tocados y
  `cargo check --locked --features cef-check,desktop` limpios.
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_expect.py target/debug/nautaz`:
  77/0/0 (cada clase pasa y falla, `not`, reintento con elemento tardío, `timeoutMs:0` con un
  intento, `cancel` en 0,028 s, `ambiguous`/`noMatch` con candidatos, `INVALID_SELECTOR`,
  estados en shadow abierto e iframe same-origin, `ref` de identidad frente a estricto,
  redacción de una contraseña escrita, paso de plan con `details` y `stopOnError:false`,
  evidencia, CLI, MCP `observe`/`run`, visual: referencia ausente, creación, pasa, falla con
  PNG actual y de diferencia, `maxDiffRatio`, máscaras por rectángulo y por `ref`, modo
  `element`, `sizeMismatch`, `environmentMismatch` con DPR 2, lease en `updateBaseline`).
- Regresiones: `e2e_s2.py --headless` 171/171, `e2e_s2_plan.py` 12/12 y
  `e2e_s2_evidence.py` 21/21 (estos dos con `DISPLAY=:1`, `--service`, sin ventana),
  `e2e_s2_mcp.py --headless` 51/51.
- `check_examples.py` con binario sin CEF: 324 ejemplos, 0 fallos.
- Catálogo MCP `tools/list`: 12 890 B (límite 13 000).

Sin cubrir (pasa a la spec 029): iframe cross-origin en los estados (R6 pide same-origin; el probe de `expect`
no entra en OOPIF salvo con `ref` `f<n>:r<m>`), la máscara sobre un reloj animado (se cubrió
con un bloque estático) y la ampliación de `e2e_s2_mcp.py` (R12 se comprobó en
`e2e_s3_expect.py`).
