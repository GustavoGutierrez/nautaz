# Benchmarks S3: latencia, CPU y RSS (headless frente a display)

Parte F48 de la [spec 004](../specs/done/004-plataformas-rendimiento-release.md), slice Linux. Mide el host real con CEF; no mide tokens, éxito ni fidelidad (eso está en [benchmarks S2](benchmarks-s2.md)). Se publican todas las corridas, también los fallos.

## Cómo reproducir

```bash
cargo build --locked --features cef-engine
DISPLAY=${DISPLAY:-:1} python3 bench/perf.py --binary $PWD/target/debug/nautaz --runs 3 --spaces 1,4 \
    --json bench/results/2026-11-14-s3-perf.json --markdown /tmp/nautaz-perf.md
```

- Corpus: 8 páginas de `bench/corpus/` servidas por `bench/server.py` en `127.0.0.1` (`/login`, `/search/`, `/wizard/`, `/table`, `/app`, `/consent`, `/long`, `/frame/`).
- Por página y espacio: `navigate` → `wait load` → `snapshot` → `screenshot` → `click` (primer nodo interactivo por ref) → `scrollBy` → `status`. Viewport 1280×800.
- Un proceso `nautaz --service` nuevo por corrida (transporte stdin), perfil temporal y artefactos propios.
- `headless`: sin `DISPLAY` ni `WAYLAND_DISPLAY` (autodetección F43: `--ozone-platform=headless --use-angle=swiftshader`). `display`: el display existente (`:0`), sin Xephyr ni Xvfb.
- Latencia: RTT del cliente (`perf_counter`) y tiempo del motor (`duration_ms`). CPU: utime+stime de todo el árbol (más cutime/cstime del navegador) en la ventana medida, sobre un núcleo. RSS/PSS: suma del árbol muestreada cada 100 ms (PSS de `smaps_rollup`).

## Entorno

| Elemento | Valor |
|---|---|
| Commit | `7dc8b09` (rama `spec004-linux`, árbol limpio) |
| CEF | `cef = "=154.5.0"`, binario `154.0.34+g14c5a08`, Chromium 154.0.8037.98 |
| Build | debug, `--features cef-engine` |
| SO | Linux 6.8.0-149-generic x86_64, 20 CPU, Python 3.10.12 |
| Fecha | 2026-11-14 |

## Resultados

Mediana (mín–máx) de 3 corridas.

| Modo/espacios | Corridas | Comandos | Fallos | CPU s | CPU % (1 núcleo) | RSS pico MB | RSS medio MB | PSS pico MB | Procesos pico |
|---|---|---|---|---|---|---|---|---|---|
| display/1 | 3 | 171 | 9 | 2.39 (2.35–2.53) | 56.4 (55.7–58.1) | 931.9 (931.7–934.2) | 901.9 (900.4–902.1) | 388.7 (388.0–392.6) | 9 |
| display/4 | 3 | 684 | 36 | 9.39 (9.19–9.42) | 55.8 (55.1–57.0) | 1364.5 (1360.6–1367.7) | 1313.6 (1306.1–1314.4) | 473.9 (471.0–474.1) | 13 |
| headless/1 | 3 | 171 | 9 | 3.62 (3.57–3.63) | 84.1 (83.0–86.9) | 933.4 (931.2–934.0) | 890.7 (887.7–894.3) | 443.5 (442.5–449.5) | 9 |
| headless/4 | 3 | 684 | 36 | 14.03 (13.92–14.16) | 86.1 (85.2–87.1) | 1422.9 (1421.5–1430.4) | 1359.7 (1359.5–1366.3) | 589.6 (585.6–590.5) | 13 |

Latencia en ms (mediana / p95), todas las corridas juntas.

| Comando | display/1 RTT | headless/1 RTT | display/4 RTT | headless/4 RTT | Motor headless/1 |
|---|---|---|---|---|---|
| `navigate` | 1.81 / 3.77 | 1.89 / 6.96 | 2.55 / 3.41 | 2.67 / 3.51 | 1.6 / 3.28 |
| `wait load` | 316.01 / 524.71 | 316.24 / 521.49 | 313.07 / 526.5 | 311.76 / 525.35 | 315.52 / 520.63 |
| `snapshot` | 8.36 / 12.58 | 10.25 / 14.06 | 9.11 / 13.7 | 8.51 / 13.1 | 7.58 / 11.29 |
| `screenshot` | 165.13 / 222.78 | 167.55 / 224.9 | 165.83 / 223.68 | 165.73 / 228.96 | 167.18 / 224.39 |
| `click` (ref) | 5.92 / 8.24 | 5.66 / 6.63 | 5.86 / 8.28 | 5.86 / 8.04 | 5.29 / 5.81 |
| `scrollBy` | 2.75 / 3.28 | 2.63 / 2.83 | 2.68 / 3.23 | 2.66 / 3.22 | 2.31 / 2.45 |
| `status` | 0.6 / 0.73 | 0.6 / 0.94 | 0.54 / 0.75 | 0.6 / 0.8 | 0.19 / 0.33 |

Fallos (iguales en los dos modos, por corrida y espacio): `click` → `TARGET_OBSCURED` en `/consent` (el modal tapa el objetivo, correcto), `STALE_REFERENCE` en `/app` (la SPA re-renderiza tras el snapshot) y `COMMAND_ERROR` en `/long`. Ningún fallo en el resto de comandos. El detalle por comando, página y código está en el JSON.

## Lectura

- Las latencias de control y captura no cambian entre headless y display.
- Headless consume ~50 % más CPU (GL por software SwiftShader frente a la GPU del display). RSS pico similar; PSS mayor en headless.
- `wait load` y `screenshot` dominan; `screenshot` incluye codificación PNG y escritura en debug.
- Límites: build debug, una máquina, sin 8 espacios, sin WebGL/heavy JS en el corpus y sin GPU separada. No son gates definitivos.
