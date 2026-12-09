# 050 — Exportar casos a Playwright y visor de la ejecución paso a paso

> **Estado:** in-progress — 2026-12-09 — Fase A (P01–P09, exportar a Playwright) implementada y verificada (ver «Evidencia de la fase A»). Fase B (V01–V05, visor paso a paso) pendiente. D1–D3 decididas.

## Problema

Un equipo que ya prueba con Playwright no puede llevarse lo que Nautaz descubre:

1. **Los casos solo corren en Nautaz.** `nautaz gherkin promote` (044-B) convierte una sesión
   grabada en un caso repetible: Gherkin y plan validados. Los `.feature` son Gherkin estándar,
   leídos con el parser oficial (`gherkin` 0.16), pero el vocabulario de pasos es fijo y del
   binario (spec 025, «Fuera de alcance»). Un equipo con su suite en `@playwright/test` tiene que
   adoptar el runner de Nautaz o reescribir el caso a mano.
2. **La revisión de una ejecución es más pobre que un visor de trazas.** La sección «Reproducción»
   del informe portátil (044-B, E03) recorre los pasos con el último fotograma de cada uno. No
   muestra cómo estaba la página antes del paso, ni su contenido en ese momento, ni qué
   peticiones o mensajes de consola produjo ese paso. Playwright ofrece todo eso en su Trace Viewer.

## Objetivo

- **Exportar** un caso promovido a un archivo `@playwright/test` que se ejecute con
  `npx playwright test` sin editarlo, conservando la regla de la 044-B: nunca un secreto
  literal, y todo paso sin equivalente visible con su motivo.
- **Ver** una ejecución paso a paso en el informe portátil: fotograma antes y después, contenido
  de la página y la red y la consola de ese paso. Sin red, sin servidor y con la misma CSP que hoy.

## Alcance / no alcance

Dentro:

- Generador puro `nautaz-protocol/src/report/playwright.rs` desde el plan del caso (TDD).
- `nautaz gherkin promote --format playwright` (y `--format all`) en la CLI.
- Opción de evidencia para guardar el contenido de la página por paso, acotada y redactada.
- Vista «Paso a paso» en la sección «Reproducción» del informe.
- Documentación: skill (`references/gherkin.md`, `references/recipes.md`), web
  (`docs/gherkin.md`, `docs/ci.md` EN/ES) y README.

Fuera:

- **Escribir el formato `trace.zip` de Playwright.** Antes de considerarlo hay que comprobar si
  Playwright lo documenta como formato estable (decisión D1). Sin esa garantía, el visor es el del
  informe de Nautaz.
- Ejecutar el archivo generado desde Nautaz: el `.spec.ts` es del usuario y lo corre su Playwright.
- Importar pruebas de Playwright a Nautaz.
- *Step definitions* de usuario en Gherkin (reabre la 025). Se evaluará aparte, si hay demanda,
  como generador de definiciones para un runner BDD sobre Playwright.
- Otros lenguajes de Playwright (Python, Java, .NET). Solo TypeScript en esta spec.

## Estado actual verificado

| Pieza | Dónde | Hecho |
| --- | --- | --- |
| Caso repetible | `crates/nautaz-protocol/src/report/promote.rs` (`promote_case`) | Línea de tiempo → plan tipado + Gherkin ES/EN; pasos `review`/`unsupported`/`omitted` con motivo (`notInVocabulary`, `selectorOnly`, `refOnly`, `coordinatesOnly`); secretos como `${secret_…}` |
| CLI | `crates/nautaz-interfaces/src/gherkin_promote.rs` | `nautaz gherkin promote` escribe `.feature` y plan; nunca ejecuta |
| Localizadores | `crates/nautaz-protocol/src/locator.rs` | `ref`, `role`+`name`, `text`, `selector` (spec 023) |
| Evidencia | `crates/nautaz-protocol/src/evidence.rs` | Comandos con argumentos redactados, eventos, `captureFrames` (un PNG tras cada comando mutador), límites `maxEntries`/`maxFrames`/`maxFrameBytes` |
| Reproducción | `report/render.rs`, `templates/report_v1.*` | Lista ordenada por `seq` con el último fotograma; un script con hash en la CSP, sin `fetch` |
| Correlación | `report/diagnostics.rs` (044-C) | Petición y consola ↔ paso |

## Requisitos

### Exportar a Playwright

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| P01 | `promote --format playwright` escribe `<nombre>.spec.ts` con un `test()` por caso, importando solo `@playwright/test`. | El archivo compila con `tsc --noEmit` y corre con `npx playwright test` sin cambios. |
| P02 | Localizadores: `role`+`name` → `page.getByRole(role, { name, exact })`, con `exact` igual a la regla de nombre de Nautaz (U1 de la 025); `text` → `page.getByText`; `selector` → `page.locator`. | Cada forma se cubre en TDD y en el E2E. Un caso que en Gherkin era `selectorOnly` se exporta a Playwright. |
| P03 | Acciones: `navigate` → `page.goto` (relativa si hay `base_url`, que pasa a `baseURL`); `click` (botón, doble clic, modificadores); `fill`; `type` → `pressSequentially`; `clear` → `fill('')`; `press` → `keyboard.press`; `select` → `selectOption`; `check`/`uncheck`; `hover`; `drag` → `dragTo`; `upload` → `setInputFiles` con la ruta unida a `NAUTAZ_UPLOADS`. | Tabla de correspondencias en la documentación, generada de la misma lista que usa el generador. |
| P04 | Aserciones `expect`: `text`, `url`, `title`, `count`, `state`, `value`, `attribute` → `toContainText`/`toHaveURL`/`toHaveTitle`/`toHaveCount`/`toBeVisible`… /`toHaveValue`/`toHaveAttribute`, con `not` → `.not`. `screenshot` → `toHaveScreenshot` con un comentario: la referencia se crea con `--update-snapshots`, porque las de Nautaz no son intercambiables. | El caso rojo de la fixture falla en Playwright en la misma aserción que en Nautaz. |
| P05 | Esperas: `wait load`/`url` → `waitForLoadState`/`waitForURL`; `wait text`/`selector`/`role` → `expect(...).toBeVisible()`. `networkQuiet` → `waitForLoadState('networkidle')`, marcado con un comentario porque la semántica difiere. | Ninguna espera se descarta en silencio. |
| P06 | Secretos: `${secret_NAME}` → `process.env.NAUTAZ_SECRET_NAME`, la misma variable que usa `nautaz gherkin`. El archivo empieza con la lista de variables necesarias. | Ningún valor secreto aparece en el `.spec.ts` (crudo, URL-encoded, JSON ni base64), con la batería de la 044-B. |
| P07 | Red y entorno: `route` → `page.route` (`abort`/`fulfill`/`continue`); `emulation` → `test.use({ viewport, deviceScaleFactor, locale, timezoneId, colorScheme, … })` o `page.emulateMedia`; geolocalización y permisos → `context`. | Lo que Playwright no expresa (perfiles de CPU, simulaciones de la 043-C) va como `test.fixme` con el motivo. |
| P08 | Pasos sin equivalente (`canopy`, `audit`, `group`, `evaluate`, `state`, `cookies`, `record`, refs `f<n>:r<m>` de iframes cross-origin, gestos táctiles salvo `tap`) → `// nautaz: <op> no tiene equivalente (<motivo>)` y `test.fixme` si rompe el flujo. | El resumen JSON de `promote` lista cada uno con su motivo, como hoy con Gherkin. |
| P09 | Salida determinista y legible: mismo caso = mismos bytes; formato estable (2 espacios, comillas simples, `;`). | TDD de determinismo; el E2E guarda un golden. |

### Visor paso a paso

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| V01 | `evidence start {captureSnapshots:true}` guarda, tras cada comando mutador, el texto visible y el árbol de accesibilidad compacto (`snapshot mode:"ax"`, `interactiveOnly`), redactados como el resto de la evidencia. Límites `maxSnapshots` (≤ 200) y `maxSnapshotBytes`, con descartes contados. | Valores de campos sensibles y secretos nunca aparecen en la línea de tiempo ni en el informe exportado. |
| V02 | La reproducción muestra, para el paso seleccionado, el fotograma anterior y el posterior uno al lado del otro (apilados por debajo de 600 px). | Captura revisada en claro y oscuro, en/es y a 420 px. |
| V03 | Pestañas del paso: «Página» (texto y árbol de V01), «Red» (peticiones correlacionadas con el paso, 044-C) y «Consola». | Cada pestaña dice por qué está vacía cuando lo está (sin `captureSnapshots`, sin peticiones, sin mensajes). |
| V04 | Navegación por teclado (←/→ entre pasos), enlace `#paso-N` al paso y el mismo script único con hash en la CSP. | Sin `fetch`, navegación ni ejecución de contenido de la página; el ZIP abre desde `file://`. |
| V05 | El perfil `share` del informe aplica también al contenido de V01. | Batería de redacción de la 044-A sobre el informe con instantáneas. |

## Decisiones abiertas

- **D1 (decidida, 2026-12-09): no se escribe `trace.zip`.** La documentación de Playwright explica
  cómo grabar y abrir trazas (`playwright.dev/docs/trace-viewer`, `docs/api/class-tracing`), pero no
  publica el formato del archivo; sus detalles solo aparecen en análisis de terceros del código
  fuente. El visor es el del informe de Nautaz (fase B).
- **D2 (decidida): solo el test.** `test.use` y `baseURL` van en el propio `.spec.ts`; no se genera
  `playwright.config.ts`, para no pisar la configuración del equipo.
- **D3 (decidida): sí, en la fase B.** La sección «Caso repetible» del informe muestra también el
  `.spec.ts` con un botón Copiar, si no supera `maxHtmlBytes`.

## TDD

Casos que deben fallar primero (`crates/nautaz-protocol/src/report/playwright_tests.rs` salvo
que se indique):

1. P02: cada forma de localizador produce exactamente el `getBy…` esperado; nombres con comillas,
   barras y saltos de línea se escapan.
2. P03/P04/P05: cada `op` y cada `expect` del plan produce la llamada esperada; `not` se respeta.
3. P06: ningún secreto conocido aparece en la salida en ninguna codificación; la cabecera lista
   las variables.
4. P07/P08: los pasos sin equivalente salen como comentario y `test.fixme`, nunca omitidos.
5. P09: el mismo caso produce los mismos bytes dos veces.
6. V01 (`evidence.rs`): validación de `captureSnapshots`, `maxSnapshots` y `maxSnapshotBytes`;
   recuento de descartes.
7. V05 (`report/model_tests.rs`): el perfil `share` redacta el contenido de las instantáneas.
8. CLI (`gherkin_promote.rs`): `--format playwright|all`, archivos escritos y errores.

## Evidencia esperada

- `cargo test --locked` en verde con los tests nuevos.
- E2E `examples/e2e_s3_playwright050.py`: sesión en la fixture de CI, `promote --format
  playwright`, `npx playwright test` en verde con el arreglo y en rojo con el defecto, en la misma
  aserción que `nautaz gherkin`; Node y `@playwright/test` solo en el entorno de la prueba, con
  versión fijada.
- E2E del visor: informe con `captureSnapshots`, pasos navegables, pestañas con contenido y con
  motivo de vacío, ZIP abierto desde `file://`; capturas revisadas en claro y oscuro, en/es y a 420 px.
- Documentación actualizada y `scripts/check_examples.py` en verde.

## Evidencia de la fase A (2026-12-09)

Rama `spec-050-playwright`. Binario `--features cef-engine` (debug), Linux, sin `DISPLAY`.

- **Generador** `crates/nautaz-protocol/src/report/playwright.rs` (`case_playwright`,
  `PLAYWRIGHT_MAPPINGS`, `PLAYWRIGHT_GAPS`, `playwright_mapping_table`) con TDD en
  `playwright_tests.rs` (rojo comprobado antes de implementar: 15 de 16 fallaban): 18 tests
  (P01–P09, más uno que recorre las `op` que acepta `PlanStep` —la lista sale del propio error de
  serde— y falla si alguna no tiene correspondencia ni motivo, y otro que compara la tabla de
  `skills/nautaz-browser/references/gherkin.md` con `playwright_mapping_table()`).
- **CLI** `nautaz gherkin promote --format gherkin|playwright|all` (`cli.rs`,
  `gherkin_promote.rs`): por defecto igual que la 044-B; `playwright` escribe solo
  `<nombre>.spec.ts` (`--name` como *slug*, si no `case.spec.ts`; sin `--out-dir`, `specText`);
  el resumen añade `playwright.unsupported` (`seq`, `op`, `reason`, `text`), `playwright.env`,
  `validation.playwright` y `runPlaywright`. Salida 0 = el plan y cada formato pedido son
  válidos. 2 tests nuevos y el de la CLI ampliado.
- `cargo test --locked`: 1089 en verde (106 raíz + 2 arquitectura + 3 contrato + 49 import +
  174 interfaces + 555 protocolo + 153 runtime + 12 theme + 35 update). `cargo fmt --all
  --check` y `cargo clippy --locked -p nautaz-protocol -p nautaz-interfaces --all-targets -- -D
  warnings` limpios.
- **E2E** `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_playwright050.py
  target/debug/nautaz`: **17 PASS / 0 FAIL**, dos ejecuciones seguidas (la primera con
  `--update-golden`, la segunda sin él: el golden `examples/golden/playwright050-checkout.spec.ts`
  coincide con una sesión nueva normalizando puerto, sesión y números de paso). Sesión en la
  fixture de CI (`examples/ci/app.py`); `@playwright/test` **1.65.2** (usa chromium y
  headless-shell 1255), `typescript` 5.9.3 y `@types/node` 24.19.4 fijados e instalados en una
  carpeta temporal fuera del repositorio; Node 24.16.0. Comprueba: un `test()` que solo importa
  `@playwright/test`; secretos como `NAUTAZ_SECRET_*` en la cabecera; `getByRole` con
  `exact: true`, `getByText` y `page.locator` del paso `selectorOnly` en Gherkin; `tsc --noEmit`
  estricto sin errores (P01); `npx playwright test` en verde con `--until` el último paso
  correcto y en rojo con el caso por defecto, fallando en el `expect` del paso que falló («Order
  confirmed»), el mismo paso en el que falla `nautaz gherkin` sobre el mismo caso; mismos bytes en
  dos `promote` (P09); ni el correo ni la contraseña escritos aparecen en los `.spec.ts` ni en la
  salida de `promote` (crudo, URL, JSON, base64).
- **Regresión** `examples/e2e_s3_replay044b.py`: 27 PASS / 0 FAIL.
- `skills/nautaz-browser/scripts/check_examples.py` con un binario sin CEF: 573 ejemplos, 0 fallos.

Decisiones y diferencias respecto al texto de los requisitos:

- `fill`/`type` promovidos (clic + escritura en el plan) se escriben como una sola llamada sobre
  el campo: `locator.fill(valor)` / `locator.pressSequentially(valor)`. Un `type` sin campo es
  `page.keyboard.type`.
- `select` y `upload` usan el campo del paso promovido (`page.getByLabel(campo, { exact: true })`),
  porque en el plan solo llevan una ref. Un `clear` del plan siempre lleva ref: queda como
  «sin equivalente».
- Archivos (2026-12-09): la ruta de un `upload` y el `fulfill.bodyFile` de `route` son relativas a
  la carpeta de subidas de Nautaz; el archivo generado las une a `process.env.NAUTAZ_UPLOADS`
  (la misma variable de `nautaz serve`, en la cabecera y exigida al cargar) con
  `import * as path from 'node:path'`, que solo se añade cuando hay archivos. Así corre sin
  editarlo; antes quedaban con un comentario para cambiar la ruta a mano.
- Un nombre sin rol (`{name}`) va a `getByText` en elementos y a `getByLabel` en campos: Playwright
  no tiene «cualquier rol con este nombre».
- `check`/`uncheck`: `promote` no los produce (el caso pulsa la casilla), así que no hay
  correspondencia propia.
- `wait selector` comprueba presencia en Nautaz y visibilidad en Playwright (`toBeVisible`, como
  pide P05); documentado.
- Coordenadas: `page.mouse.click`/`move` (no rompen el flujo); refs `r<n>` y `f<n>:r<m>`, gestos
  táctiles salvo `tap`, `audit`, `evaluate`, CPU, perfiles de red y simulaciones de la 043-C →
  comentario + `test.fixme`; lecturas (`snapshot`, `text`, `screenshot`…) y Canopy → solo comentario.

Hallazgo fuera del alcance: `promote` (044-B) prefiere el rol y nombre del elemento alcanzado al
`selector` grabado. Para elementos cuyo nombre en Nautaz sale del contenido pero no en ARIA
(p. ej. `listitem` «Nautaz T-shirt × 1»), Playwright no lo encuentra y `nautaz gherkin` da
`AMBIGUOUS_ELEMENT` (lista y elemento). Se vio con un `hover` sobre `ul li` y se quitó del E2E.

## Dependencias y riesgos

- **Dependencias:** 044-B (caso repetible y reproducción), 044-C (correlación), 024 (árbol AX),
  023 (`expect`).
- **Semántica distinta.** `networkidle`, el reintento de `expect` y la espera automática de
  Playwright no son idénticos a los de Nautaz. Se documenta cada diferencia; el E2E demuestra que
  el caso de la fixture da el mismo veredicto en los dos runners, no que todos lo harán.
- **Versiones de Playwright.** La API generada debe funcionar con la versión fijada en el E2E; se
  documenta la mínima probada.
- **Tamaño del informe.** Las instantáneas de V01 pueden acercar el informe al tope de
  `maxHtmlBytes`; por encima se exporta el ZIP, como hoy.
- **Mantenimiento.** Cada comando nuevo del protocolo necesita su correspondencia o su motivo de
  «sin equivalente». Un test recorre la lista de `op` del plan y falla si alguno no tiene ninguna
  de las dos.
