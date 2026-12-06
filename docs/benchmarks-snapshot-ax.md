# Benchmark: modos de snapshot, `delta` y `find` (spec 024)

Medido el 2026-12-06 en Linux con CEF 154 real, binario de depuración
(`cargo build --locked --features cef-engine,recording`), *headless* nativo, viewport
1280×800. Script: `bench/snapshot_modes.py` (5 corridas, mediana). Datos en bruto:
`bench/results/2026-12-06-snapshot-ax/snapshot_modes.json`.

```bash
export LD_LIBRARY_PATH=$PWD/target/debug
env -u DISPLAY -u WAYLAND_DISPLAY python3 bench/snapshot_modes.py $PWD/target/debug/nautaz --runs 5
```

- **Bytes**: JSON compacto del `result` del daemon. **MCP**: la vista compacta de `observe`
  (spec 021) de la misma llamada.
- **Tokens**: `tiktoken` `o200k_base` (`bench/tokenizers.py`). Es un *proxy*, no el tokenizador
  de Claude; sirve para comparar modos entre sí.
- Todas las llamadas con `limit:500` (sin truncar). `delta` = `mode:"ax", interactiveOnly:true,
  delta:true, since` tras un clic que muestra un aviso (`role=alert`) y desplaza lo que hay debajo.
  `find` = `{role:"button", name:<uno>}`.

## Resultados

| Página (nodos dom / ax / ax interactivos) | Modo | Bytes | Tokens | MCP bytes | MCP tokens | ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Catálogo de 60 artículos (195 / 258 / 130) | `dom` | 42 459 | 14 350 | 18 111 | 6 502 | 20,5 |
| | `ax` | 42 622 | 14 315 | 18 290 | 6 516 | 60,5 |
| | `ax` + `interactiveOnly` | 27 194 | 9 128 | 11 012 | 3 957 | 55,2 |
| | `delta` | 1 028 | 437 | 1 047 | 441 | 51,1 |
| | `find` | 223 | 72 | 202 | 64 | 10,4 |
| Formulario de 80 campos (88 / 89 / 85) | `dom` | 17 199 | 5 601 | 8 986 | 3 012 | 19,2 |
| | `ax` | 17 277 | 5 632 | 9 059 | 3 043 | 50,9 |
| | `ax` + `interactiveOnly` | 16 282 | 5 318 | 8 622 | 2 895 | 52,8 |
| | `delta` | 794 | 317 | 813 | 321 | 56,3 |
| | `find` | 225 | 70 | 204 | 62 | 10,5 |
| Artículo largo (143 / 143 / 65) | `dom` | 43 474 | 12 873 | 18 371 | 5 805 | 20,7 |
| | `ax` | 43 270 | 12 847 | 18 401 | 5 836 | 51,5 |
| | `ax` + `interactiveOnly` | 13 772 | 4 695 | 5 731 | 2 103 | 40,7 |
| | `delta` | 640 | 251 | 659 | 255 | 51,4 |
| | `find` | 226 | 70 | 187 | 57 | 10,3 |
| SPA con lista virtual de 10 000 filas (54 / 54 / 26) | `dom` | 12 667 | 4 195 | 4 903 | 1 747 | 20,6 |
| | `ax` | 12 798 | 4 204 | 5 151 | 1 822 | 32,1 |
| | `ax` + `interactiveOnly` | 6 044 | 1 969 | 2 255 | 808 | 39,0 |
| | `delta` | 381 | 140 | 400 | 144 | 45,5 |
| | `find` | 220 | 71 | 181 | 58 | 10,3 |

Latencia con `limit:100` en el catálogo (7 corridas): `dom` 20,3 ms, `ax` 46,1 ms.

## Hipótesis de D8

| Hipótesis | Resultado |
| --- | --- |
| `interactiveOnly` ≤ 50 % del compacto DOM | Parcial (tokens MCP de `ax`+`interactiveOnly` frente al DOM compacto): artículo 36 % y SPA 46 % sí; catálogo 61 % y formulario 96 % no (casi todo es interactivo). |
| `find` ≤ 5 % del snapshot completo | Sí: 0,5–1,7 % del `dom` completo; 1–4 % del DOM compacto MCP. |
| `delta` tras un cambio pequeño ≤ 10 % | Sí: 2,4–6,1 % del `ax` `interactiveOnly` completo, gracias a `moved` (ver abajo). |
| `ax` ≤ 2× la latencia de `dom` con 100 nodos | Casi: 2,3× (46 ms frente a 20 ms, binario de depuración). Con 258 nodos, 3×. |

Notas:

- `ax` sin filtro cuesta lo mismo que `dom` en bytes: el ahorro llega con `interactiveOnly`,
  `scopeRef`, `delta` y `find`. Su ventaja es la calidad (rol y nombre accesibles reales,
  `states`, `aria-hidden` y `role=presentation` respetados, shadow cerrado incluido).
- `delta` sin `moved`: en la primera medición cada nodo desplazado por el aviso aparecía en
  `changed` con su `rect` nuevo (124 entradas, 8 018 B en el catálogo, el 30 % del completo).
  Los cambios solo de posición se listan ahora como refs en `moved` (1 028 B).
- El aviso (`role=alert`) no aparece en `added` con `interactiveOnly` porque no es interactivo;
  sin el filtro sí aparece.
- El coste de `ax` es el mapeo AX → ref (DevTools en tubería + un probe), lineal en los nodos
  de la página devuelta; `find` en modo DOM no usa DevTools.
