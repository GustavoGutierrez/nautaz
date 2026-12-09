# 050 — Exportar casos a Playwright y visor de la ejecución paso a paso

> **Estado:** in-progress — 2026-12-09 — Iniciada. Fase A (P01–P09, exportar a Playwright) primero; fase B (V01–V05, visor paso a paso) después. D1–D3 decididas.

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
| P03 | Acciones: `navigate` → `page.goto` (relativa si hay `base_url`, que pasa a `baseURL`); `click` (botón, doble clic, modificadores); `fill`; `type` → `pressSequentially`; `clear` → `fill('')`; `press` → `keyboard.press`; `select` → `selectOption`; `check`/`uncheck`; `hover`; `drag` → `dragTo`; `upload` → `setInputFiles` con rutas relativas al proyecto. | Tabla de correspondencias en la documentación, generada de la misma lista que usa el generador. |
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
