# 029 — Seguimiento de `expect`: iframes cross-origin, máscaras animadas y referencias

> **Estado:** done — 2026-12-06 — cerrada con evidencia automática en Linux (CEF 154): R1–R6
> verificados. `crossOriginFrames` en `expect`, máscara sobre un reloj de 100 ms, `expect` en
> `e2e_s2_mcp.py` (dos eras), antialias tipo *pixelmatch* por defecto (P6), carpeta `baselines`
> configurable (P7) y poda de `diffs/` sin tocar referencias. `cargo test --locked` 655,
> `e2e_s3_expect.py` 117/0/0, `e2e_s2_mcp.py --headless` 65/65. Creada al cerrar la 023
> ([`023-expect-aserciones-deterministas.md`](023-expect-aserciones-deterministas.md)).

## Problema

La spec 023 se cerró con R1–R17 verificados por pruebas unitarias y E2E reales
(`e2e_s3_expect.py` 77/0/0), pero dejó tres huecos de cobertura y dos decisiones de diseño
aplazadas:

1. Las aserciones de estado, valor, atributo y conteo solo recorren el documento principal,
   el shadow DOM abierto y los iframes same-origin. En un iframe cross-origin (OOPIF, F24) el
   probe de `expect` solo entra si el localizador es un `ref` `f<n>:r<m>`; un localizador por
   `role`+`name`, `text` o `selector` no ve esos elementos.
2. Las máscaras de la diferencia visual se probaron con un bloque estático, no con contenido que
   cambia entre capturas (un reloj o una animación), que es su caso de uso real.
3. `expect` por MCP se comprobó en `e2e_s3_expect.py`, pero `e2e_s2_mcp.py` (la batería del MCP)
   no tiene casos de `expect`.

## Objetivos

- Localizadores de `expect` dentro de iframes cross-origin, con la misma semántica que en el
  documento principal.
- Evidencia de que una máscara aísla contenido animado.
- Cobertura de `expect` en la batería del MCP.
- Decidir P6 y P7 de la 023.

## No objetivos

- Cambiar el contrato de `expect` de la 023 (códigos, campos de resultado, reintento).
- Aserciones sobre el árbol de accesibilidad nativo: dependen de la spec 024.

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | `expect` con `crossOriginFrames:true` (opt-in, como `snapshot` F24) resuelve localizadores `role`+`name`, `text` y `selector` también dentro de los iframes cross-origin, ejecutando el probe en cada frame; candidatos de `ambiguous`/`noMatch` indican el `frameId` | E2E con un iframe de otro origen: `state`, `value`, `attribute` y `count` pasan y fallan como en el documento principal; sin la opción, el comportamiento de la 023 no cambia |
| R2 | Máscara sobre contenido animado | E2E: página con un reloj que cambia cada 100 ms; la comparación pasa con la máscara sobre el reloj y falla sin ella |
| R3 | `e2e_s2_mcp.py` cubre `observe` `expect` | Casos: aserción que pasa, que falla con `details` agrupados (`isError:true`) y paso `expect` dentro de `run`; en las dos eras MCP (2025-11-25 y 2026-07-28) |
| R4 | Decisión P6 (algoritmo) | Si se adopta detección de antialias: TDD en `nautaz-protocol` y `capabilities.expect.visual.antialiasDetection:true`; si no, se documenta el motivo y se cierra la pregunta |
| R5 | Decisión P7 (carpeta de referencias) | Si se adopta una carpeta `baselines` propia: flag/env/guardada como las demás de `artifacts` (spec 019) y migración documentada; si no, se documenta el motivo |
| R6 | Limpieza de `<screenshots>/diffs/` | Decidir si la retención F47 poda los diffs (no las referencias, que se versionan con el proyecto); hoy no entra en subcarpetas y se acumulan |

## Preguntas abiertas

- P6 (heredada): ¿detección de antialias tipo *pixelmatch* o SSIM? v1 usa solo distancia YIQ
  por píxel con `threshold`.
- P7 (heredada): ¿carpeta `baselines` configurable aparte para guardarla en el repositorio del
  usuario?
- ¿Coste de ejecutar el probe en todos los frames cross-origin en cada reintento? Medir con
  varios iframes antes de fijar límites (F24 usa `MAX_PROBED_FRAMES`).

## Evidencia esperada

`cargo test --locked` en verde (TDD de R4 si aplica), `e2e_s3_expect.py` ampliado (R1, R2,
R6), `e2e_s2_mcp.py --headless` ampliado (R3) y regresiones `e2e_s2_frames.py` y
`e2e_s2.py --headless`.

## Decisiones (2026-12-06)

- **R1 — `crossOriginFrames` en `expect`.** Opt-in en la consulta (`ExpectQuery.crossOriginFrames`,
  también en pasos de `plan` y en MCP `observe`), igual que `snapshot` F24. Con la opción, el
  mismo probe de observación se ejecuta en cada iframe cross-origin enlazado a su `<iframe>`
  (hasta `MAX_PROBED_FRAMES` = 16); los frames sin enlace se enlazan una sola vez con la
  maquinaria de F24 (`snapshot_cross_origin_frames`) y no se reintenta el mismo conjunto en cada
  intento. Los elementos encontrados llevan ref `f<n>:r<m>` (accionable) y `frameId` en
  `actual` y en `candidates`; `count` suma todos los documentos; el texto de página añade el de
  cada frame. Se rechaza (`INVALID_ARGUMENT`) con `url`, `title`, `screenshot` y localizador
  `ref` (una ref `f<n>:r<m>` ya llega a su frame). Sin la opción no cambia nada. Coste medido
  (headless, debug): una evaluación 2 ms sin frames, 9 ms con 1 OOPIF y 11 ms con 4; la primera
  llamada enlaza los frames (~58 ms). No hace falta un límite propio aparte de los 16 frames de F24.
- **R2 — Máscaras sobre contenido animado.** Sin cambios de código: E2E con un reloj que cambia
  cada 100 ms. Sin máscara falla siempre (`mismatch`, varios intentos); con una máscara de
  rectángulo pasa al primer intento con 0 píxeles distintos; con una máscara por `ref` pasa 5
  veces seguidas mientras el reloj sigue avanzando.
- **R4 (P6) — Detección de antialias tipo *pixelmatch*, activa por defecto.** Se adopta el
  algoritmo de *pixelmatch* (vecindario 3×3, brillo, como mucho 2 hermanos iguales y
  `has_many_siblings` en las dos imágenes) en `nautaz-protocol/src/visual_diff.rs` con TDD; los
  píxeles de antialias no cuentan como diferencia, se informan en `actual.antialiasedPixels` y se
  pintan amarillos en el PNG de diferencias. `assert.ignoreAntialiasing:false` los cuenta (opt-out);
  `capabilities.expect.visual.antialiasDetection:true` e `ignoreAntialiasingDefault:true`. Queda
  activa por defecto porque la batería visual existente de `e2e_s3_expect.py` sigue en verde con
  ella (los bloques sólidos no tienen bordes de antialias) y el caso real (un bloque desplazado
  medio píxel) da 200 píxeles de antialias que antes fallaban la comparación. SSIM se descarta:
  es una medida global que no dice qué píxeles cambiaron, no encaja con `maxDiffPixels` ni con
  las máscaras y es más cara; P6 queda cerrada.
- **R5 (P7) — Carpeta de referencias configurable.** Nuevo tipo `baselines` en `artifacts`
  (spec 019): `--baselines-dir` > `NAUTAZ_BASELINES_DIR` > guardada (`artifacts setDirs`
  `baselines`, `artifacts.json`) > por defecto. El valor por defecto sigue siendo
  `<screenshots>/baselines` (sigue a la carpeta de capturas efectiva; `artifacts dirs` lo marca con
  `defaultUnder:"screenshots"`), así que nadie tiene que migrar. Motivo: las referencias se
  versionan con el proyecto del usuario y deben poder vivir en su repositorio. Migración: cambiar
  la carpeta no mueve nada; copiar los pares `<nombre>.png` + `<nombre>.json` a la carpeta nueva
  (mientras otra carpeta está configurada, la antigua no se lee: `EXPECT_BASELINE_MISSING`). La
  sección «Grabaciones y capturas» de la ventana no muestra esta carpeta (se configura por socket,
  CLI o variable; el texto ES/EN ya existe en `i18n.rs` para el modelo).
- **R6 — Retención de `diffs/`.** La retención F47 (`artifacts usage|prune` y las cuotas)
  cuenta y poda `<screenshots>/diffs/` como capturas (una unidad por comparación:
  `<uuid>-actual.png` + `<uuid>-diff.png`, solo nombres de Nautaz) y **nunca** la carpeta de
  referencias, aunque esté dentro de la carpeta de capturas o la comparta (`Layout.protected`,
  `neverPruned` en la salida). TDD en `nautaz-runtime/src/retention.rs`.
- **R3 — MCP.** `observe` `expect` reenvía también `crossOriginFrames`. El catálogo no cambia
  (`crossOriginFrames` ya era una propiedad de `observe` y `ignoreAntialiasing` va dentro de
  `assert`): `tools/list` 2025-11-25 mide 13 919 B (tope 14 000).

## Evidencia (Linux, CEF 154, 2026-12-06)

- `cargo test --locked`: 655 (106 raíz + 2 arquitectura + 3 contrato + 24 import + 73 interfaces + 290 protocolo + 112 runtime + 10 theme + 35 update); `cargo test --locked -p nautaz-desktop`: 148.
  TDD nuevo: `nautaz-protocol` (`s029_r1_*` ×2, `s029_r4_*` ×5, `s029_r5_*`), `nautaz-runtime`
  (`s029_r5_*`, `s029_r6_*` ×2) y `nautaz-interfaces` (`s029_observe_expect_forwards_cross_origin_frames`).
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_expect.py`: 117/0/0 (antes 77):
  R1 (estado, valor, atributo, conteo y texto dentro de un OOPIF, pasan y fallan; `frameId` en
  candidatos; la ref devuelta hace clic dentro del frame; sin la opción igual que la 023; coste
  con 1 y 4 OOPIF), R2, R4 (200 píxeles de antialias ignorados; con el opt-out cuentan y falla),
  R5 (`setDirs`, `reset`, `--baselines-dir`) y R6 (`artifacts prune` borra los diffs viejos y
  conserva las referencias por defecto y la carpeta configurada).
- `e2e_s2_mcp.py --headless`: 65/65 (antes 58): `observe` `expect` que pasa y que falla con
  `details` agrupados e `isError:true`, pasos `expect` en `run` (incluido uno que falla), en las
  dos eras.
- Regresiones: `e2e_s2.py --headless` 171/171, `e2e_s3_gherkin025.py` 23/23,
  `e2e_s3_linux.py` 46/0/1 (GAP de siempre: SIGKILL deja el perfil temporal),
  `DISPLAY=:1 e2e_s2_frames.py` 25/25.
- `cargo fmt --check`, `cargo check --locked --features cef-check,desktop`, clippy de los crates
  tocados, `scripts/audit.sh` y `check_examples.py` (432 ejemplos, 0 fallos) limpios.
