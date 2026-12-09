---
name: nautaz-website
description: "Trigger: web de Nautaz, landing, nautaz.dev, website/, publicar/desplegar/subir la web, Cloudflare Workers del sitio, OG/favicon del sitio. Construir, revisar y desplegar la landing (VitePress, EN/ES) en Cloudflare Workers en nautaz.dev; los despliegues son locales, nunca desde CI."
license: PolyForm-Strict-1.0.0
metadata:
  author: Nautaz
  # Project-internal: hidden from `npx skills add` (skills.sh).
  internal: true
  version: "1.0"
---

# Web de Nautaz: build y despliegue

La landing vive en `website/` (paquete pnpm `@nautaz/website`, independiente del workspace de
Cargo). Se construye con VitePress y la sirven los *static assets* de Cloudflare Workers en
<https://nautaz.dev>: inglés en `/`, español en `/es`. Todos los comandos se ejecutan dentro de
`website/`.

## Reglas de oro

1. **Despliegues locales y solo cuando se piden.** Ningún workflow de CI despliega la web. Un
   despliegue publica al instante en el dominio público.
2. **Nada de la cuenta en el repositorio.** Nunca commitear el *account ID*, el *zone ID*, tokens ni
   `website/.env`. Wrangler lee `CLOUDFLARE_ACCOUNT_ID` y, opcionalmente, `CLOUDFLARE_API_TOKEN` del
   entorno o de `website/.env` (plantilla sin valores: `website/.env.example`). `.gitignore` cubre
   `website/.env`, `.wrangler/`, `.dev.vars*`, `node_modules`, `dist` y `cache`.
3. **Nunca pedir ni imprimir credenciales en el chat.** `wrangler login` lo ejecuta el operador
   (en Claude Code, con `! pnpm exec wrangler login`).
4. **Contenido verdadero.** Cada afirmación sale de `README.md`, `AGENTS.md`,
   `skills/nautaz-browser/SKILL.md` o `specs/README.md`. Windows y macOS se presentan como «vista
   previa» mientras el motor responda `UNSUPPORTED_PLATFORM` (spec 034). Sin testimonios, logos ni
   cifras inventadas. Sin `offers`/precio en JSON-LD: la licencia (PolyForm Strict 1.0.0) solo permite el uso no comercial.
5. **Solo el plan gratuito de Cloudflare, sin costes.** La web es solo de archivos estáticos: sus
   peticiones son gratis e ilimitadas y no invocan ningún Worker (límites del plan Free: 20 000
   archivos por versión, 25 MiB por archivo). No añadir `main`, `run_worker_first`, Workers Caching,
   `observability` (apagado), KV/D1/R2 ni nada que requiera Workers Paid; si una función nueva lo
   necesita, se consulta antes al usuario.
6. **Marca.** `docs/manual-marca/nautaz-manual-marca.md`, la skill `nautaz-brand` y
   `website/DESIGN.md`. El logo nunca es botón ni indicador de estado.

## Estructura

| Ruta | Qué es |
|---|---|
| `website/index.md`, `website/es/index.md` | Páginas (solo frontmatter `layout: landing`) |
| `website/.vitepress/theme/content.ts` | Todo el texto EN/ES de la landing (mantener paridad) |
| `website/.vitepress/theme/components/` | Cabecera, héroe «el canal», vídeo, pie, 404 |
| `website/.vitepress/theme/styles/` | `tokens.css` (roles de marca), `base.css`, `landing.css` |
| `website/.vitepress/config.ts` | SEO por idioma: canonical, hreflang, OG/Twitter, JSON-LD, sitemap |
| `website/.vitepress/theme/release.data.ts` | Datos de descarga: el `latest.json` del último release, leído al compilar; sin red, con el repo privado o sin el asset, usa `website/data/latest.fallback.json` |
| `website/.vitepress/theme/components/DownloadSection.vue` | Sección de descarga: todos los paquetes en el HTML; el sistema del visitante (`data-os`/`data-arch`/`data-distro` en `<html>`, script en `config.ts` antes del primer pintado) solo decide el recomendado, con CSS |
| `website/docs/`, `website/es/docs/` | Documentación (`/docs`, `/es/docs`): las mismas páginas en EN y ES, con `title` y `description` en el frontmatter |
| `website/privacy.md`, `website/terms.md`, `website/es/privacy.md`, `website/es/terms.md` | Política de privacidad y términos de uso (`/privacy`, `/terms`, `/es/privacy`, `/es/terms`) bajo la ley colombiana; el español prevalece. Layout de documentación sin barra lateral (`pageClass: nz-legal`, `isLegal` en `theme/docs.ts`), con el pie del sitio; enlazadas desde el pie (`footer.privacy`/`terms` en `content.ts`). Cambiar el texto = nueva versión y fecha al final de ambas páginas |
| `website/.vitepress/theme/consent.ts`, `components/ConsentBanner.vue` | Google Tag Manager (`GTM-M63636HX`) solo con consentimiento: aviso inferior EN/ES con «Aceptar»/«Rechazar» iguales, elección en `localStorage` `nz-consent` (`{choice, version, date}`; subir `CONSENT_VERSION` si cambia lo que se pide), carga del *loader* en tiempo de ejecución, nada en el HTML estático; «Preferencias de cookies» en el pie lo reabre y retirar borra `_ga*` y recarga. Cualquier etiqueta nueva de terceros pasa por aquí y por la política de privacidad |
| `website/.vitepress/theme/downloads.ts`, `website/analytics/` | Evento `nautaz_download` en `dataLayer` al pulsar una descarga (solo con consentimiento) y el contenedor GTM importable que lo envía a GA4 como `file_download`; pasos de importación y ajustes de GA4 en `website/analytics/README.md` (excluida de las páginas en `srcExclude`) |
| `website/public/` | Favicons, manifest, `robots.txt`, `og-{en,es}.png`, marca, fuente, capturas |
| `website/og/` | Fuente de las imágenes OG (`build-og.py` → SVG → PNG con Inkscape) |
| `website/wrangler.jsonc` | Worker `nautaz-website`, dominio propio `nautaz.dev` |
| `website/PRODUCT.md`, `website/DESIGN.md` | Contexto de producto y sistema visual de la web |

### Documentación

- Usa el layout de documentación de VitePress (barra lateral, índice de la página,
  anterior/siguiente) en `components/DocsLayout.vue`, cargado de forma asíncrona: el CSS del tema
  por defecto (con sus *resets* globales) va en su propio *chunk* y nunca llega a la landing. Un
  `buildEnd` de `config.ts` enlaza ese CSS en el `<head>` de cada página de `docs/`.
- Barra lateral y orden: `DOC_GROUPS` en `config.ts` (grupos por tarea: primeros pasos, agentes,
  manejar páginas, pruebas, revisión y evidencia, referencia). Página nueva = archivo en `docs/` y
  en `es/docs/` con el mismo nombre + entrada en su grupo de `DOC_GROUPS`.
- Colores: `styles/docs.css` mapea las variables `--vp-*` a los roles `--nz-*`, así que siguen al
  sistema y al botón claro/oscuro (`:root[data-theme]`). Bloques de código siempre sobre el fondo
  oscuro de terminal (`github-dark-high-contrast`, contraste AA).
- Contenido verdadero: sacado de `README.md`, `AGENTS.md` y la skill `nautaz-browser`. Las órdenes
  `nautaz cli` deben ser válidas para el protocolo, y los ejemplos de «Primeros pasos» y Gherkin se
  ejecutaron de verdad contra un daemon sin pantalla.

## Comandos (`website/package.json`)

| Comando | Hace |
|---|---|
| `pnpm install` | Dependencias (pnpm 12; `pnpm-workspace.yaml` permite los builds de esbuild/workerd) |
| `pnpm dev` | Servidor de desarrollo |
| `pnpm build` | Build de producción en `.vitepress/dist` |
| `pnpm preview` | Build y servirlo con el runtime de Workers (`wrangler dev`) |
| `pnpm run deploy:dry-run` | Build y validar la subida sin publicar (funciona sin credenciales) |
| `pnpm run deploy` | Build y publicar (`wrangler deploy`) |

Usar `pnpm run deploy`: `pnpm deploy` a secas es un comando propio de pnpm.

Imágenes OG tras cambiar el titular: `python3 -B og/build-og.py` y
`inkscape og/og-en.svg -o public/og-en.png` (igual con `es`; necesita Manrope instalada).

## Tras cada release

La sección de descarga se rellena al compilar con el `latest.json` del último release (un
navegador no puede pedirlo en la visita: la redirección de GitHub no lleva cabecera CORS). Tras
publicar una versión, actualizar la copia de respaldo y volver a desplegar:

```sh
python3 scripts/release_manifest.py github --tag vX.Y.Z --notes-ref main \
  --repo GustavoGutierrez/nautaz --out website/data/latest.fallback.json
```

`NAUTAZ_OFFLINE=1 pnpm build` compila solo con la copia. Windows y macOS siempre con la etiqueta
«Vista previa — el motor aún no funciona» mientras `latest.json` los marque `preview`.

## Primera vez en una máquina

```sh
cd website
pnpm install
cp .env.example .env            # el operador rellena CLOUDFLARE_ACCOUNT_ID
pnpm exec wrangler login        # o CLOUDFLARE_API_TOKEN en .env
```

El token necesita «Workers Scripts: Edit» en la cuenta y «Workers Routes: Edit» y «DNS: Edit» en
la zona `nautaz.dev`. La zona `nautaz.dev` debe existir en esa cuenta de Cloudflare: la ruta
`custom_domain` crea el registro DNS y el certificado en el primer despliegue.

## Flujo de despliegue

```sh
cd website
git status --short              # lo local se publica tal cual
pnpm run deploy:dry-run         # debe terminar en "--dry-run: exiting now."
pnpm run deploy                 # imprime "nautaz.dev (custom domain)" y un Version ID
```

Comprobar el sitio en vivo:

```sh
for u in / /es /robots.txt /sitemap.xml /og-en.png /no-existe; do
  printf "%s " "$u"; curl -s -o /dev/null -w "%{http_code}\n" "https://nautaz.dev$u"
done
# 200 en páginas y recursos, 404 en la página inexistente; /es/ responde 307 a /es.
pnpm exec wrangler deployments list
```

Rollback: `pnpm exec wrangler deployments list` y `pnpm exec wrangler rollback <VERSION_ID>`.

## Antes de dar la web por buena

- `pnpm build` sin avisos; `sitemap.xml` con `/` y `/es` y sus `xhtml:link` hreflang.
- Capturas EN/ES a 1440 y 390 px, claro y oscuro, y con `prefers-reduced-motion: reduce`.
- Lighthouse móvil ≥ 95 en las cuatro categorías (medido 100/100/100/100 el 2026-12-06).
- `impeccable embed-prompt --scan public` sin rasters pendientes de procedencia.

## Pendiente conocido

El repositorio `GustavoGutierrez/nautaz` es privado: los enlaces a GitHub y a
`releases/latest` dan 404 a visitantes anónimos hasta que se publique o se cambie el destino de
descarga en `website/.vitepress/theme/content.ts` (`REPO`, `DOWNLOAD`) y en `config.ts`.
