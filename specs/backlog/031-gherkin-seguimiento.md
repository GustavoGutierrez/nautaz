# 031 — Seguimiento de Gherkin: alias, espacio por `Rule`, tiempos y `suggest`

> **Estado:** backlog — 2026-12-06 — creada al cerrar la spec 025
> ([`done/025-gherkin-determinista-cucumber-expressions.md`](../done/025-gherkin-determinista-cucumber-expressions.md))
> con sus preguntas abiertas P2–P5 y dos límites encontrados al implementarla.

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

## No objetivos

- Pasos arbitrarios, hooks de shell o un LLM en tiempo de ejecución (sigue prohibido).
- Cambiar el contrato de la 025 para los pasos existentes.

## Evidencia esperada

`cargo test --locked` en verde, `e2e_s3_gherkin025.py` ampliado, `e2e_s2_gherkin.py` sin
regresiones, skill (`references/gherkin.md`) actualizada y `check_examples.py` sin fallos.
