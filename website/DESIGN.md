---
name: Nautaz Browser website
description: Marketing landing for nautaz.dev. The agent's terminal and the live workspace are two shores; commands cross the channel between them.
colors:
  abisal: "#103E48"
  tinta: "#101F25"
  tinta-raised: "#192F37"
  canal: "#236F7A"
  canal-light: "#91CFD7"
  sal: "#F6F8F7"
  bruma: "#E7EEF0"
  texto: "#172A30"
  texto-muted: "#49636C"
  texto-muted-dark: "#B9CDD3"
  borde: "#CBD7DB"
  borde-dark: "#537782"
  arena: "#D6AE60"
  page-link: "#285F99"
  video-ground: "#124246"
typography:
  display:
    fontFamily: "Manrope, system-ui, sans-serif"
    fontSize: "clamp(2.625rem, 1.25rem + 5vw, 5.25rem)"
    fontWeight: 700
    lineHeight: 1
    letterSpacing: "-0.04em"
  headline:
    fontFamily: "Manrope, system-ui, sans-serif"
    fontSize: "clamp(2rem, 1.35rem + 2.2vw, 3.25rem)"
    fontWeight: 700
    lineHeight: 1.08
    letterSpacing: "-0.03em"
  title:
    fontFamily: "Manrope, system-ui, sans-serif"
    fontSize: "1.25rem"
    fontWeight: 700
    lineHeight: 1.3
  body:
    fontFamily: "Manrope, system-ui, sans-serif"
    fontSize: "1.0625rem"
    fontWeight: 400
    lineHeight: 1.65
  label:
    fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace"
    fontSize: "0.8125rem"
    fontWeight: 400
    lineHeight: 1.6
rounded:
  control: "6px"
  panel: "10px"
  pill: "999px"
spacing:
  gutter: "clamp(1.25rem, 4vw, 2.5rem)"
  section: "clamp(5rem, 4rem + 6vw, 9rem)"
  max: "77.5rem"
components:
  button-primary:
    backgroundColor: "{colors.canal}"
    textColor: "{colors.sal}"
    rounded: "{rounded.control}"
    padding: "12px 20px"
    height: "48px"
  button-primary-dark:
    backgroundColor: "{colors.canal-light}"
    textColor: "{colors.tinta}"
    rounded: "{rounded.control}"
  code-block:
    backgroundColor: "{colors.tinta-raised}"
    textColor: "{colors.sal}"
    typography: "{typography.label}"
    rounded: "{rounded.control}"
  badge-available:
    textColor: "{colors.canal}"
    rounded: "{rounded.pill}"
---

# Nautaz Browser website: design system

Built from `.vitepress/theme/styles/{tokens,base,landing}.css`. Brand authority is
`docs/manual-marca/nautaz-manual-marca.md` (v2.1); this file records how the website applies it.

## Overview

Dark-first and flat. The page alternates three grounds: the Abisal band (header, hero, safety,
footer: the product's own window chrome), the neutral page ground and the Bruma band. The one idea
is the channel: the agent's terminal on one shore, the browser workspace on the other, commands
crossing a dashed diagonal. It returns in the loop section (command left, explanation right, verb
on a dashed rule) and in the integrations (two shores split by a dashed rule).

## Colors

Semantic roles switch with `prefers-color-scheme`; there is no manual toggle. Light: page
`#F6F8F7`, text `#172A30`, action Canal `#236F7A`. Dark: page Tinta `#101F25`, text Sal, action
`#91CFD7` on Tinta. Arena is an accent only (the "Agente" cursor label, one form field); never
text on light grounds. Depicted web pages inside the illustration keep their own light palette
(`--nz-page*`) in both schemes, like visited sites in the product. No gradients, no glows.

## Typography

Manrope variable (Latin subset, self-hosted, `font-display: swap`, preloaded) for everything but
code, which uses the system monospace. Display and headline sizes are fluid clamps; one `h1` per
page. Weight separates the small steps (body 400, ledger names 700 at 19px, titles 700 at 20px).

## Layout

Content max 77.5rem plus a fluid gutter; sections pad `clamp(5rem, 4rem + 6vw, 9rem)`. Two-column
grids (4fr/7fr) collapse at 60rem; the hero scene switches to a stacked window plus overlapping
terminal below 48rem. The features ledger keeps the group name on a sticky rail.

## Elevation & Depth

Flat surfaces separated by borders and tone. The only shadows: the hero terminal (it floats over
the channel) and the video play button. Depth in motion comes from scroll-driven parallax: the
near shore (terminal) rises faster than the far shore (workspace).

## Shapes

Controls 6px, panels 10px, chips and badges fully rounded. Rules are 1px; channel rules are dashed.

## Components

Buttons: primary (action fill), deep (on Abisal), ghost (outline on Abisal), quiet (text). Code
blocks always sit on the terminal ground, prompts in Canal light, strings in Arena, comments muted.
Video: a facade with a self-hosted poster; the youtube-nocookie iframe loads only on click.

## Do's and Don'ts

- Do keep motion optional: animations exist only under `html.motion` (set before paint when
  `prefers-reduced-motion: no-preference`); the default CSS is the final, still frame.
- Do label illustrations as illustrations and point to the real screenshots.
- Don't use the logo or signature as a button, link or state indicator.
- Don't invent shades; take values from the brand tokens.
- Don't show numbers, logos or quotes the repository cannot back.
