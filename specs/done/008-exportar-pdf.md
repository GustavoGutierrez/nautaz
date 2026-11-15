# 008 — Exportar la página a PDF

> **Estado:** done — 2026-11-15 — verificado en Linux headless (`e2e_s3_pdf.py` 52/0/0) y en la ventana `desktop` con el paquete 0.1.3 instalado (demo aprobada por el usuario).

## Objetivo

Los agentes necesitan guardar una página como documento: todas las páginas del documento (no
solo el viewport) y con el CSS de impresión del sitio (`@media print`, `@page`). `screenshot
fullPage` da una imagen cosida, sin paginación ni texto seleccionable. El comando `pdf` usa el
pipeline de impresión de Chromium (`BrowserHost::PrintToPDF`) y deja un PDF en los artefactos.

## Alcance / no alcance

Alcance:

- Comando de protocolo `pdf` por stdin, daemon/CLI (`nautaz cli pdf`), MCP (`observe`
  `action:"pdf"`) y paso de `plan` (`{"op":"pdf"}`).
- Medio `print` (por defecto) o `screen` (emulado por DevTools solo durante la impresión).
- Papel por nombre o en pulgadas, orientación, márgenes, escala, fondo, rangos de páginas,
  cabecera/pie por defecto de Chromium, PDF etiquetado y outline.
- Salida `<artifacts>/pdf/<uuid>.pdf` con `bytes`, `sha256` y `pages`; cuota y retención F47.
- Registro en la evidencia F38 (no se reejecuta en el plan derivado, como `screenshot`).

No alcance:

- Plantillas HTML arbitrarias de cabecera/pie (superficie pequeña; solo las de Chromium).
- PDF de frames cross-origin por separado, imprimir una selección o un elemento concreto.
- Devolver el PDF en línea (base64) por el socket o MCP: siempre es una ruta.
- Diálogo de impresión del sistema (`window.print()` de la página no se toca).

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| P1 | `pdf` imprime el documento completo por el pipeline de impresión | Página alta → `pages` > 1; `%PDF-`; `bytes`/`sha256` coinciden con el fichero |
| P2 | `media:"print"` por defecto aplica `@media print`; `media:"screen"` usa estilos de pantalla | `pdftotext`: marca print-only presente y screen-only ausente (y al revés con `screen`) |
| P3 | `media:"screen"` no deja rastro | Tras imprimir, la página vuelve a pantalla normal y la emulación `colorScheme` del espacio se conserva (también dentro del PDF) |
| P4 | Papel y orientación | A4 por defecto (595×842 pt); `landscape` 842×595; Letter, Legal, A5; `paperWidth`/`paperHeight` 4×6 in → 288×432 pt |
| P5 | `preferCssPageSize` | `@page { size: 5in 5in }` → 360×360 pt; sin él gana el papel |
| P6 | `pageRanges`, márgenes, escala, cabecera/pie, `tagged`, `outline`, `printBackground` | `"1"` → 1 página; `"1-2, 4"` → 3 páginas y eco normalizado; fuera del documento → `PDF_FAILED`; `margins:"none"` < 2 in; `scale:0.5` menos páginas; `headerFooter` muestra el título |
| P7 | Validación | `INVALID_ARGUMENT` para rangos/combinaciones fuera de límite; campos desconocidos y `headerTemplate` rechazados al parsear |
| P8 | Lease | Con lease activo: sin token `LEASE_REQUIRED`, token erróneo `LEASE_MISMATCH`; en `plan` se usa el lease del plan y un `lease` en el paso se rechaza |
| P9 | Errores del motor | `DIALOG_OPEN` con un diálogo JS pendiente; `RENDERER_CRASHED`; `PDF_TIMEOUT` a los 30 s; `CANCELLED` por `cancel`; `ENGINE_UNAVAILABLE` en el build por defecto |
| P10 | Artefactos | Fichero 0600 en `<artifacts>/pdf/` (directorio 0700); categoría `pdf` en `capabilities.artifacts.usage`, cuenta en la cuota global y lo poda `nautaz artifacts prune` |
| P11 | Superficies | `capabilities.commands` incluye `pdf` y `capabilities.pdf` lo describe; CLI y MCP `observe` funcionan; la evidencia registra la op |

## Parámetros

| Param | Default | Validación |
| --- | --- | --- |
| `space` | requerido | |
| `media` | `print` | `print` \| `screen` |
| `landscape` | `false` | |
| `printBackground` | `true` | |
| `scale` | `1.0` | 0.1–2.0 |
| `paper` | `A4` | `A4` \| `Letter` \| `Legal` \| `A3` \| `A5` \| `Tabloid`; excluyente con `paperWidth`/`paperHeight` |
| `paperWidth`, `paperHeight` | | pulgadas 1–100, los dos juntos |
| `preferCssPageSize` | `false` | |
| `margins` | `default` | `default` \| `none` \| `minimum` (0,1 in) \| `{top,right,bottom,left}` 0–10 in (lados ausentes = 0); deben dejar ≥ 0,5 in imprimibles |
| `pageRanges` | todas | `N`, `N-M` (N ≤ M), `N-`, `-M` separados por coma; páginas 1–100000; ≤ 256 bytes |
| `headerFooter` | `false` | plantillas por defecto de Chromium |
| `tagged` | `true` | |
| `outline` | `false` | |
| `lease` | | token del lease si el espacio está reclamado |

Resultado: `{path, format:"pdf", bytes, sha256, pages?, media, paper ("custom" con pulgadas),
size:{widthIn,heightIn} (orientado), landscape, scale, margins, preferCssPageSize,
printBackground, headerFooter, tagged, outline, url (redactada como en status), title,
pageRanges?}`.

## Diseño

- `crates/nautaz-protocol/src/pdf.rs`: `PdfQuery` (compartido por comando y paso de plan),
  `PdfLayout` resuelto, `normalize_page_ranges`, `count_pdf_pages` (objetos `/Type /Page` de la
  salida de Skia), `build_pdf_result` y `pdf_capability`. Puro y con TDD.
- `crates/nautaz-cef/src/engine.rs`: `take_pdf` crea el directorio privado, aplica
  `Emulation.setEmulatedMedia` (`media` + las features del espacio) si `media:"screen"`, llama a
  `print_to_pdf` con un `PdfPrintCallback` y bombea `do_message_loop_work` hasta el callback,
  crash, diálogo, cancelación o timeout; restaura siempre el medio; 0600 y sha256.
- `crates/nautaz-runtime`: `retention::Category::Pdf` y `host::artifact_write` (comando y pasos
  de plan).
- `crates/nautaz-cef/src/bootstrap.rs`: se elimina el switch `headless` del proceso browser.
  Causa: el flag `--headless` de Nautaz llegaba a Chromium; `headless::IsHeadlessMode()` creaba
  `HeadlessPrintManager` en vez de `PrintViewManager` y CEF registraba `PrintToPDF was not
  handled` (con `NAUTAZ_HEADLESS=1` sí funcionaba). El headless de Nautaz son los switches ozone.

## TDD

Casos escritos antes de la implementación (rojo verificado en los de comando/plan/retención/MCP;
la validación pura se escribió junto a sus tests en el mismo paso):

1. `s008_defaults_are_a4_portrait_print_media_with_background`
2. `s008_paper_presets_and_landscape_orientation`
3. `s008_custom_paper_requires_both_sides_in_range_and_excludes_preset`
4. `s008_scale_range`
5. `s008_margins_presets_custom_box_and_printable_area`
6. `s008_page_ranges_syntax_is_validated_and_normalized`
7. `s008_unknown_fields_and_templates_are_rejected`
8. `s008_pdf_command_parses_validates_and_is_lease_gated` (rojo: `lease_token` sin `Pdf`)
9. `s008_pdf_plan_step_maps_to_command_with_plan_space_and_lease` (rojo: lease del paso)
10. `s008_count_pdf_pages_counts_page_objects_only`, `s008_result_reports_oriented_size_and_optional_fields`
11. Runtime: `f47_scan_groups_units...` y `f47_quota_rejects...` con `pdf/*.pdf`;
    `f47_artifact_write_classifies_disk_writers` con `pdf` y plan con paso `pdf` (rojo: compilación).
12. MCP: `f17_tools_call_mapping` con `observe` `pdf` y esquema de `run` (rojo: acción desconocida).
13. Raíz: `f38_reexecution_plan...` con un `pdf` que no se reejecuta (rojo: `not a plan op`).

## Evidencia

| Fecha | Comando | Resultado |
| --- | --- | --- |
| 2026-11-15 | `cargo test --locked` | 288 = 100 raíz + 2 arquitectura + 3 contrato + 13 interfaces + 72 protocolo + 59 runtime + 4 theme + 35 update (antes 277; +11 protocolo) |
| 2026-11-15 | `cargo build --locked --features cef-engine` + `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_pdf.py target/debug/nautaz` | 52 PASS / 0 FAIL / 0 GAP (headless, con `pdftotext`/`pdfinfo`) |
| 2026-11-15 | `python3 examples/smoke.py target/debug/nautaz` | PASS |
| 2026-11-15 | `e2e_s3_linux.py` y `e2e_s2.py --headless` (regresión del cambio en `bootstrap.rs`) | 46/0/1 (mismo GAP SIGKILL) y 171/171 |
| 2026-11-15 | `scripts/check_examples.py` | 255 ejemplos, 0 fallos |
| 2026-11-15 | `cargo build --locked --features desktop,recording` | compila |
| 2026-11-15 | Demo con `nautaz_0.1.3_amd64.deb` instalado: ventana `desktop`, `nautaz cli pdf` (print A4 3 págs. sin bloque de pantalla y con recuadro de impresión; `media:"screen"` 3 págs. con estilos de pantalla; MDN `@media` 10 págs.) y `screenshot fullPage` 1265×2149 | Aprobada por el usuario |
| 2026-11-15 | `DISPLAY=:0 python3 examples/e2e_s3_desktop_socket.py target/debug/nautaz` (spec 009) | `W2 cli pdf` PASS contra la ventana `desktop` real por el socket (cabecera `%PDF-`); 47/0 |

## Dependencias y riesgos

- CEF `=154.5.0` (`PrintToPDF`, `CefPdfPrintSettings`). No hace falta `CefPrintHandler` en Linux
  para `PrintToPDF` en esta versión.
- `margins:"minimum"` no existe en CEF: es un margen propio de 0,1 in.
- `headerFooter` imprime la URL de la página tal cual (sin redacción) en el pie.
- Si un manejador `beforeprint` abre un diálogo, `pdf` responde `DIALOG_OPEN`; tras un
  `PDF_TIMEOUT`/`DIALOG_OPEN`, Chromium aún podría escribir el fichero más tarde (se borra solo el
  intento fallido en ese momento).
- `pages` cuenta objetos de página sin comprimir; si Chromium cambiara a object streams se omite.
