import { type DefaultTheme, defineConfig, type HeadConfig } from "vitepress";
import { readdir, readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { isDocs, isLegal, LEGAL_PAGES, usesDocsLayout } from "./theme/docs";

/**
 * VitePress config for nautaz.dev: an English landing page at `/` and its Spanish twin at
 * `/es` (`layout: landing`), plus the documentation under `/docs` and `/es/docs`, which uses
 * VitePress' default docs layout with a sidebar (see theme/Layout.vue), and the legal pages
 * (`/privacy`, `/terms` and their Spanish twins under `/es`) in the same layout without one.
 */

const SITE = "https://nautaz.dev";
const REPO = "https://github.com/GustavoGutierrez/nautaz";
const VIDEO_ID = "PEbXiorAS6w";

type Locale = "en" | "es";

/** Public path of each locale's landing (no trailing slash: Workers drops it, see wrangler.jsonc). */
const localePath: Record<Locale, string> = { en: "/", es: "/es" };
const ogLocale: Record<Locale, string> = { en: "en_US", es: "es_ES" };

const meta: Record<Locale, { title: string; description: string; ogAlt: string }> = {
  en: {
    title: "Nautaz Browser: the browser your agents can control",
    description:
      "Real Chromium for coding agents. Drive isolated spaces from the CLI, a local socket, MCP or Gherkin, and watch every page, request and command live in one desktop workspace.",
    ogAlt: "Nautaz Browser: the browser your agents can control",
  },
  es: {
    title: "Nautaz Browser: el navegador que tus agentes pueden controlar",
    description:
      "Chromium real para agentes de programación. Controla espacios aislados desde la CLI, un socket local, MCP o Gherkin, y observa cada página, petición y orden en directo en un único espacio de trabajo.",
    ogAlt: "Nautaz Browser: el navegador que tus agentes pueden controlar",
  },
};

/** Video metadata verified on YouTube (oEmbed title and the watch page's uploadDate/duration). */
const video = {
  name: "Nautaz Browser — el navegador que tus agentes de IA pueden controlar (demo)",
  description:
    "Nautaz Browser es un navegador controlado por agentes de inteligencia artificial. Su interfaz permite observar en tiempo real lo que hace cada agente y supervisar varios espacios de navegación a la vez.",
  thumbnailUrl: `https://i.ytimg.com/vi/${VIDEO_ID}/maxresdefault.jpg`,
  uploadDate: "2026-11-15T14:11:15-08:00",
  duration: "PT2M5S",
  embedUrl: `https://www.youtube-nocookie.com/embed/${VIDEO_ID}`,
  contentUrl: `https://www.youtube.com/watch?v=${VIDEO_ID}`,
};

/**
 * The visitor's system for the download section, set on <html> before the first paint so the
 * recommended package needs no layout change (theme/components/DownloadSection.vue):
 * - data-os: linux | windows | macos, from the low-entropy client hint (navigator.userAgentData
 *   .platform) or the User-Agent. Phones, tablets (an iPad asks for the desktop site as a Mac
 *   with touch) and ChromeOS stay unknown: every package is listed and none is recommended.
 * - data-distro="other": a Linux User-Agent naming a distribution without apt (AppImage first).
 * - data-arch: arm | x86, refined afterwards with getHighEntropyValues(["platform",
 *   "architecture"]) where the browser offers it (Chromium); it only swaps one note.
 * Nothing is stored or sent anywhere.
 */
const DETECT_SYSTEM = `(function(){try{
var d=document.documentElement,n=navigator,h=n.userAgentData,u=(n.userAgent||"").toLowerCase(),
p=((h&&h.platform)||n.platform||"").toLowerCase(),o="";
var mobile=(h&&h.mobile)||/android|iphone|ipad|ipod|mobile|cros/.test(u)||(/mac/.test(p)&&n.maxTouchPoints>1);
if(!mobile){if(/win/.test(p)||/windows/.test(u))o="windows";else if(/mac/.test(p)||/macintosh|mac os x/.test(u))o="macos";else if(/linux/.test(p)||/linux|x11/.test(u))o="linux";}
if(o){d.dataset.os=o;
if(o==="linux"){if(/aarch64|arm64|armv\\d/.test(u+" "+p))d.dataset.arch="arm";
if(/fedora|red hat|suse|arch linux|manjaro|gentoo|alpine/.test(u))d.dataset.distro="other";}}
if(o&&h&&h.getHighEntropyValues)h.getHighEntropyValues(["platform","architecture"]).then(function(v){
var a=(v.architecture||"").toLowerCase();if(a==="arm"||a==="x86")d.dataset.arch=a;}).catch(function(){});
}catch(e){}})()`.replace(/\n/g, "");

/** A documentation page: file name under docs/ (and es/docs/) and its sidebar label per locale. */
type DocPage = { page: string; en: string; es: string };

/** Documentation sidebar: groups in reading order, from the first run to the reference. */
const DOC_GROUPS: { en: string; es: string; pages: DocPage[] }[] = [
  {
    en: "Getting started",
    es: "Primeros pasos",
    pages: [
      { page: "", en: "Introduction", es: "Introducción" },
      { page: "installation", en: "Installation", es: "Instalación" },
      { page: "quick-start", en: "Quick start", es: "Guía rápida" },
      { page: "window", en: "The window", es: "La ventana" },
    ],
  },
  {
    en: "Agents",
    es: "Agentes",
    pages: [
      { page: "connect", en: "Connect your agent", es: "Conectar tu agente" },
      { page: "agents", en: "MCP tools and skill", es: "Herramientas MCP y skill" },
      { page: "supervision", en: "Supervision and QA profiles", es: "Supervisión y perfiles de QA" },
    ],
  },
  {
    en: "Driving pages",
    es: "Manejar páginas",
    pages: [
      { page: "cli", en: "CLI, daemon and spaces", es: "CLI, daemon y espacios" },
      { page: "pages", en: "Read and act on a page", es: "Leer y actuar en una página" },
      { page: "sessions", en: "Sessions and sign-in", es: "Sesiones e inicio de sesión" },
      { page: "network", en: "Network, storage and scripts", es: "Red, almacenamiento y scripts" },
    ],
  },
  {
    en: "Testing",
    es: "Pruebas",
    pages: [
      { page: "assertions", en: "Assertions and visual checks", es: "Aserciones y comparación visual" },
      { page: "gherkin", en: "Gherkin tests", es: "Pruebas Gherkin" },
      { page: "ci", en: "CI and QA projects", es: "CI y proyectos de QA" },
    ],
  },
  {
    en: "Review and evidence",
    es: "Revisión y evidencia",
    pages: [
      { page: "review", en: "Responsive review and audits", es: "Revisión responsive y auditorías" },
      { page: "canopy", en: "Canopy design tools", es: "Herramientas de diseño Canopy" },
      { page: "evidence", en: "Evidence and QA reports", es: "Evidencia e informes de QA" },
      { page: "captures", en: "Screenshots, PDF and video", es: "Capturas, PDF y vídeo" },
    ],
  },
  {
    en: "Reference",
    es: "Referencia",
    pages: [
      { page: "safety", en: "Privacy and security", es: "Privacidad y seguridad" },
      { page: "troubleshooting", en: "Troubleshooting", es: "Solución de problemas" },
    ],
  },
];

function sidebar(locale: Locale): DefaultTheme.SidebarItem[] {
  const root = locale === "en" ? "/docs" : "/es/docs";
  return DOC_GROUPS.map((group) => ({
    text: group[locale],
    items: group.pages.map((doc) => ({
      text: doc[locale],
      link: doc.page ? `${root}/${doc.page}` : `${root}/`,
    })),
  }));
}

function docsThemeConfig(locale: Locale): DefaultTheme.Config {
  const en = locale === "en";
  return {
    nav: [
      { text: en ? "Home" : "Inicio", link: localePath[locale] },
      { text: en ? "Docs" : "Documentación", link: en ? "/docs" : "/es/docs", activeMatch: "/docs" },
      { text: en ? "Download" : "Descargar", link: en ? "/#download" : "/es#download" },
    ],
    sidebar: sidebar(locale),
    socialLinks: [{ icon: "github", link: REPO, ariaLabel: "GitHub" }],
    docFooter: en ? { prev: "Previous page", next: "Next page" } : { prev: "Página anterior", next: "Página siguiente" },
    outline: { level: [2, 3], label: en ? "On this page" : "En esta página" },
    returnToTopLabel: en ? "Return to top" : "Volver arriba",
    sidebarMenuLabel: en ? "Menu" : "Menú",
    langMenuLabel: en ? "Change language" : "Cambiar idioma",
    skipToContentLabel: en ? "Skip to content" : "Saltar al contenido",
  };
}

/** Public path of a page (cleanUrls, no trailing slash): docs/index.md -> /docs. */
function publicPath(relativePath: string): string {
  const path = "/" + relativePath.replace(/(^|\/)index\.md$/, "").replace(/\.md$/, "");
  return path.length > 1 ? path.replace(/\/$/, "") : path;
}

/** The same page in the other locale: /docs/x <-> /es/docs/x. */
function twinPaths(path: string): Record<Locale, string> {
  const en = path === "/es" ? "/" : path.replace(/^\/es(\/|$)/, "/");
  const es = en === "/" ? "/es" : `/es${en}`;
  return { en, es };
}

function localeOf(relativePath: string): Locale {
  return relativePath.startsWith("es/") ? "es" : "en";
}

function jsonLd(locale: Locale): string {
  const url = SITE + localePath[locale].replace(/\/$/, "/");
  const graph = [
    {
      "@type": "SoftwareApplication",
      "@id": `${SITE}/#software`,
      name: "Nautaz Browser",
      alternateName: "nautaz",
      applicationCategory: "DeveloperApplication",
      operatingSystem: "Linux (x86_64), Windows (x86_64), macOS (Apple Silicon)",
      description: meta[locale].description,
      url,
      image: `${SITE}/og-${locale}.png`,
      downloadUrl: `${REPO}/releases/latest`,
      softwareHelp: REPO,
      inLanguage: ["en", "es"],
      author: { "@type": "Person", name: "Gustavo Gutiérrez" },
      license: `${REPO}/blob/main/LICENSE`,
    },
    {
      "@type": "VideoObject",
      name: video.name,
      description: video.description,
      thumbnailUrl: [video.thumbnailUrl],
      uploadDate: video.uploadDate,
      duration: video.duration,
      embedUrl: video.embedUrl,
      contentUrl: video.contentUrl,
      inLanguage: "es",
    },
  ];
  return JSON.stringify({ "@context": "https://schema.org", "@graph": graph });
}

export default defineConfig({
  base: "/",
  lang: "en",
  title: "Nautaz Browser",
  titleTemplate: false,
  themeConfig: { siteTitle: false },
  markdown: {
    // Code blocks are always the dark terminal ground (styles/docs.css); this theme keeps every
    // token at WCAG AA contrast on it.
    theme: "github-dark-high-contrast",
  },
  description: meta.en.description,
  cleanUrls: true,
  appearance: false,
  // Project notes for contributors (and the GTM container in analytics/), not pages.
  srcExclude: ["PRODUCT.md", "DESIGN.md", "README.md", "analytics/**"],
  locales: {
    root: {
      label: "English",
      lang: "en",
      title: meta.en.title,
      description: meta.en.description,
      themeConfig: docsThemeConfig("en"),
    },
    es: {
      label: "Español",
      lang: "es",
      link: "/es",
      title: meta.es.title,
      description: meta.es.description,
      themeConfig: docsThemeConfig("es"),
    },
  },
  head: [
    ["link", { rel: "icon", href: "/favicon.ico", sizes: "32x32" }],
    ["link", { rel: "icon", href: "/favicon.svg", type: "image/svg+xml" }],
    ["link", { rel: "apple-touch-icon", href: "/apple-touch-icon.png" }],
    ["link", { rel: "manifest", href: "/site.webmanifest" }],
    ["meta", { name: "theme-color", content: "#103E48", media: "(prefers-color-scheme: light)" }],
    ["meta", { name: "theme-color", content: "#101F25", media: "(prefers-color-scheme: dark)" }],
    ["meta", { name: "color-scheme", content: "light dark" }],
    [
      "script",
      {},
      // Apply the stored light/dark choice before the first paint (no flash).
      "try{var t=localStorage.getItem('nz-theme');if(t==='light'||t==='dark')document.documentElement.dataset.theme=t}catch(e){}",
    ],
    ["script", {}, DETECT_SYSTEM],
    [
      "link",
      {
        rel: "preload",
        href: "/fonts/manrope-latin.woff2",
        as: "font",
        type: "font/woff2",
        crossorigin: "",
      },
    ],
    // Motion opt-in before first paint: reveal states only exist when the visitor allows motion
    // and scripts run, so content is never hidden for no-JS or reduced-motion visitors.
    [
      "script",
      {},
      "if(matchMedia('(prefers-reduced-motion: no-preference)').matches)document.documentElement.classList.add('motion')",
    ],
  ],
  // Doc pages: "<page title> · Nautaz docs"; legal pages: "<page title> · Nautaz Browser" (the
  // landing keeps its own full title).
  transformPageData(pageData) {
    if (isDocs(pageData.relativePath)) {
      pageData.titleTemplate = localeOf(pageData.relativePath) === "es" ? ":title · Documentación de Nautaz" : ":title · Nautaz docs";
    } else if (isLegal(pageData.relativePath)) {
      pageData.titleTemplate = ":title · Nautaz Browser";
    }
  },
  transformHead({ pageData, title: pageTitle, description: pageDescription }) {
    if (pageData.isNotFound) return [["meta", { name: "robots", content: "noindex" }]];
    const locale = localeOf(pageData.relativePath);
    const docs = usesDocsLayout(pageData.relativePath);
    const title = docs ? pageTitle : meta[locale].title;
    const description = docs ? pageDescription : meta[locale].description;
    const ogAlt = meta[locale].ogAlt;
    const twins = twinPaths(publicPath(pageData.relativePath));
    const canonical = SITE + twins[locale];
    const image = `${SITE}/og-${locale}.png`;
    const head: HeadConfig[] = [
      ["link", { rel: "canonical", href: canonical }],
      ["link", { rel: "alternate", hreflang: "en", href: SITE + twins.en }],
      ["link", { rel: "alternate", hreflang: "es", href: SITE + twins.es }],
      ["link", { rel: "alternate", hreflang: "x-default", href: SITE + twins.en }],
      ["meta", { property: "og:type", content: docs ? "article" : "website" }],
      ["meta", { property: "og:site_name", content: "Nautaz Browser" }],
      ["meta", { property: "og:title", content: title }],
      ["meta", { property: "og:description", content: description }],
      ["meta", { property: "og:url", content: canonical }],
      ["meta", { property: "og:locale", content: ogLocale[locale] }],
      [
        "meta",
        { property: "og:locale:alternate", content: ogLocale[locale === "en" ? "es" : "en"] },
      ],
      ["meta", { property: "og:image", content: image }],
      ["meta", { property: "og:image:width", content: "1200" }],
      ["meta", { property: "og:image:height", content: "630" }],
      ["meta", { property: "og:image:alt", content: ogAlt }],
      ["meta", { name: "twitter:card", content: "summary_large_image" }],
      ["meta", { name: "twitter:title", content: title }],
      ["meta", { name: "twitter:description", content: description }],
      ["meta", { name: "twitter:image", content: image }],
      ["meta", { name: "twitter:image:alt", content: ogAlt }],
    ];
    if (!docs) head.push(["script", { type: "application/ld+json" }, jsonLd(locale)]);
    return head;
  },
  // The default theme's icon stylesheet is only used by the docs layout (language menu, social
  // links, sidebar chevrons); the landing has no such icons, so it skips the request.
  transformHtml(code, _id, { pageData }) {
    if (usesDocsLayout(pageData.relativePath)) return code;
    return code.replace(/\s*<link rel="preload stylesheet" href="\/vp-icons\.css" as="style">/, "");
  },
  // Docs and legal pages link the docs layout's stylesheet up front: the layout is an async
  // chunk whose CSS VitePress would otherwise only load after hydration (an unstyled first paint).
  async buildEnd({ outDir }) {
    const css = (await readdir(join(outDir, "assets"))).find((name) => /^DocsLayout\.[\w-]+\.css$/.test(name));
    if (!css) throw new Error("docs layout stylesheet not found in the build");
    const link = `<link rel="stylesheet" href="/assets/${css}">`;
    const files: string[] = [];
    for (const dir of ["docs", "es/docs"]) {
      for (const name of await readdir(join(outDir, dir))) {
        if (name.endsWith(".html")) files.push(join(outDir, dir, name));
      }
    }
    for (const dir of ["", "es"]) {
      for (const page of LEGAL_PAGES) files.push(join(outDir, dir, page.replace(/\.md$/, ".html")));
    }
    for (const file of files) {
      await writeFile(file, (await readFile(file, "utf8")).replace("</head>", `${link}</head>`));
    }
  },
  sitemap: {
    hostname: `${SITE}/`,
    transformItems(items) {
      return items
        .filter((item) => !item.url.includes("404"))
        .map((item) => {
          // Workers serves /es/index.html at /es (html_handling: drop-trailing-slash).
          const path = "/" + item.url.replace(/\/$/, "");
          const twins = twinPaths(path === "/" ? "/" : path);
          const links = [
            { lang: "en", url: SITE + twins.en },
            { lang: "es", url: SITE + twins.es },
            { lang: "x-default", url: SITE + twins.en },
          ];
          return { ...item, url: path.slice(1), links };
        });
    },
  },
  // CSS is split per chunk: the docs layout's chunk carries the default theme's CSS, so the
  // landing loads only its own stylesheet.
  vite: {
    build: { cssCodeSplit: true },
  },
});
