---
name: nautaz-brand
description: "Trigger: Nautaz UI, brand identity, logo, icon, palette, colors, typography, naming, manual de marca, visual redesign. Apply the Nautaz brand rules to product UI, docs, assets and code."
license: PolyForm-Strict-1.0.0
metadata:
  author: Nautaz
  # Project-internal: hidden from `npx skills add` (skills.sh).
  internal: true
  version: "2.1"
---

# Nautaz brand rules

Source of truth: `docs/manual-marca/nautaz-manual-marca.md` (v2.1, 2026-10-21).
Machine tokens: `docs/manual-marca/nautaz-tokens.json` and `nautaz-tokens.css`.
Assets: `docs/manual-marca/assets/` (SVG masters, PNG exports, Manrope + OFL).
This skill is the quick contract; the manual wins if they disagree.

## Naming and voice

- Product: **Nautaz Browser**. CLI, binary and Cargo package: `nautaz`.
- Write `Nautaz` with a capital N, no accent, no space. Never `NautazBrowser`, `NAUTAZ` in prose, or `Prism`.
- Tagline: **Navega con propósito.**
- Descriptor: **El navegador que tus agentes pueden controlar.** English: *The browser your agents can control.*
- Write `Browser` as a product descriptor, not as part of the symbol.
- Use concrete verbs: abrir, navegar, observar, ejecutar, capturar.
- Avoid "magia", "revolucionario", "100 % seguro" and unmeasured numbers.
- Never claim E2E, security, headless or performance without reproducible evidence.

## Color

Components consume semantic roles, never palette names or raw HEX. The typed
source is `src/theme.rs`; the JSON/CSS files are the design reference.

| Role | Light | Dark |
| --- | --- | --- |
| background | `#F6F8F7` Sal | `#101F25` |
| surface | `#FFFFFF` | `#192F37` |
| surfaceMuted | `#E7EEF0` Bruma | `#24434D` |
| text | `#172A30` Tinta | `#F6F8F7` Sal |
| textMuted | `#49636C` | `#B9CDD3` |
| action | `#236F7A` Canal | `#91CFD7` |
| onAction | `#F6F8F7` | `#101F25` |
| border | `#CBD7DB` Borde | `#537782` |
| focus | `#236F7A` | `#91CFD7` |
| danger | `#B23C35` Error | `#FFAAA2` |
| accent | `#D6AE60` Arena | `#D6AE60` |
| warning | `#855A16` Aviso | `#D6AE60` Arena |
| info | `#285F99` Info | `#A8C8F0` |
| letterbox | `#E7EEF0` Bruma | `#101F25` |
| inverseSurface | `#103E48` Abisal | `#F6F8F7` Sal |

Brand palette: Abisal `#103E48`, Canal `#236F7A`, Bruma `#E7EEF0`, Sal
`#F6F8F7`, Tinta `#172A30`, Arena `#D6AE60`, Borde `#CBD7DB`, Error `#B23C35`,
Aviso `#855A16`, Info `#285F99`.

Hard rules:

- The brand theme affects only the Nautaz frame. Visited pages keep their own colors; never tint page content.
- Arena on Sal is 1.95:1: never use it for normal text or an essential control boundary. Use it as a surface with Tinta text, or as a decorative accent.
- Color is never the only carrier of a state. Pair every state color with an icon and a label.
- Keep the documented proportion: mostly Sal/Bruma, Tinta/Abisal structure, Canal for action, Arena at most as a small accent.
- Surfaces are flat. No gradients, bevels, 3D, glows, textures or decorative shadows.

## Typography

- Manrope: 400 body, 600 controls, 700 titles and logotype. Avoid 200/300 for small text.
- Product scale: view title 28/36 700; section 20/28 700; body 14/22 400; control 14/20 600; metadata 12/18 400; editorial 16/26.
- Technical text (JSON, CLI, selectors, metrics): `ui-monospace`, `SFMono-Regular`, Consolas or Liberation Mono, with monospace fallback. Prefer tabular figures.
- Left aligned. No justification, no long uppercase runs, no compressed or stretched letters.
- Manrope is SIL OFL 1.1. Keep `OFL-Manrope.txt` when redistributing.

## Symbol, signature and app icon

The symbol is **Paso**: two curved shores with oblique terminals delimiting an
open diagonal channel. Geometry is fixed; do not redraw it.

- Master canvas `100 × 100`; visible bounds `x=18..82`, `y=18..82` (64 % occupancy); nominal thickness 16 units.
- First shore path: `M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z`.
- Second shore: exact `rotate(180 50 50)` of the first path. Never draw a different piece.
- Paths are closed fills; the channel is background and must stay transparent.
- Protection area: `u = 16` units; reserve at least `1u` around the visible symbol or the full signature.
- Signature: symbol left + `Nautaz` in Manrope Bold 700. Horizontal master 100 units high: symbol visible 64, type N 44, visible separation 26. Align by optical centers.
- App icon: flat Abisal background, Sal symbol, 64 % visible, 18-unit margin. No text, no signature inside the icon. Adapt masks per OS; do not duplicate OS shadows or corners.
- Minimum sizes: symbol 20 px visible or 5 mm printed; signature 120 px or 30 mm recommended. At 16 px use the symbol only.
- Variants: Abisal on Sal (positive), Sal on Abisal (negative), black on white and white on black (monochrome). There is no multicolor symbol.
- The logo is not a button, progress indicator or status icon. Do not add arrows, cursors, eyes, robots, waves, compasses or outlines. Do not rotate the set, move one shore, fill the channel, crop, deform or join the pieces.

Implementation in this repo:

- Window/app icon: `docs/manual-marca/assets/nautaz-icono-256.png` via `ViewportBuilder::with_icon`.
- Header and empty state: embedded `nautaz-icono-128.png` / `nautaz-icono-256.png`; the icon's Abisal background blends into the Abisal header, leaving the Sal symbol visible.
- Fonts: `Manrope-Regular.ttf`, `Manrope-SemiBold.ttf`, `Manrope-Bold.ttf` loaded in `src/desktop.rs`.

## Product UI

- The content is the protagonist. A tile shows the page without an address bar, menus or browser tabs. Nautaz controls live outside the viewport and never modify page captures.
- Tile hierarchy: compact header with space name, state and essential actions; viewport in the center; inspector on demand for resources, console, metrics and evidence.
- States always icon + text: `Creado`, `Cargando`, `Carga completa`, `Error`, `Cerrando`, `Cerrado`. Use `DOM listo`, `Ejecutando` and `En pausa` only when the engine actually reports them; never equate network idle with universal load completion.
- Grid: 4 px base; spacing 4, 8, 12, 16, 24, 32. Radii 6 px controls, 10 px panels; observation panels of the dense workspace (spec 012) use 6 px (`RADIUS_OBSERVATION_PANEL`). Density tokens: `nautaz_theme::density`. Borders 1 px. Shadows only for real elevation.
- Compact desktop controls: 32 px; comfortable: 40 px. Do not shrink text to fit more tiles; reduce columns instead.
- Focus visible: 2 px outline, 2 px offset, contrast checked. Targets at least 24 × 24 px; prefer 32–40 px. Respect reduced motion.
- Control transitions: 100–160 ms design target, not a measured performance claim.
- Agent cursor: visible inside its own viewport, drawn in the viewport layer, separate from the system cursor. Use color plus a small `Agente` label. Exclude it from evidence captures unless requested.
- Recording state always includes text.
- Empty, loading, error and dark/light states are part of the review. Check at 100 % and 200 % zoom.

## Code contract

- Rust theme: `src/theme.rs` is the single typed theme. Components consume semantic roles (`background`, `surface`, `text`, `text_muted`, `action`, `on_action`, `border`, `focus`, `danger`, `accent`).
- Never duplicate HEX in views. If a new role is needed, add it to `src/theme.rs` and to the token files.
- `capabilities` reports `product: "Nautaz Browser"` and `cli: "nautaz"`.
- Docs are Spanish; code identifiers and comments are English.
- App name in Cargo/window/binary/help: `nautaz` / `Nautaz Browser`. Artifact env var: `NAUTAZ_ARTIFACTS`.
- Before delivery: `cargo test --locked`, `cargo check --locked --features cef-check,desktop`; run the desktop build when UI files changed and verify both themes plus empty/loading/error states.

## Verification checklist

- [ ] No `Prism` remains in a product surface or command.
- [ ] No raw HEX outside `src/theme.rs` and the token files.
- [ ] Symbol geometry matches the master; channel transparent; icon has no text.
- [ ] Signature keeps Nautaz capitalization; Browser is a descriptor, not part of the mark.
- [ ] Every state has icon + text, not color alone.
- [ ] Text contrast: 4.5:1 normal, 3:1 large; essential UI 3:1.
- [ ] Focus visible, targets ≥ 24 px, reduced motion respected.
- [ ] Controls stay outside the viewport; captures show only page content plus the documented agent cursor.
- [ ] Light and dark themes use the documented roles; visited pages keep their palette.
