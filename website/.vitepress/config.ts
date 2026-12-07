import { defineConfig, type HeadConfig } from "vitepress";

/**
 * VitePress config for nautaz.dev: an English landing page at `/` and its Spanish twin at
 * `/es`. There is no documentation section yet; the theme renders the landing for pages with
 * `layout: landing` and leaves room for doc pages later (see theme/Layout.vue).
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
      operatingSystem: "Linux (x86_64); Windows and macOS preview packages",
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
  description: meta.en.description,
  cleanUrls: true,
  appearance: false,
  // Copy only: no docs pages exist yet, so nothing else to exclude.
  srcExclude: ["PRODUCT.md", "DESIGN.md", "README.md"],
  locales: {
    root: { label: "English", lang: "en", title: meta.en.title, description: meta.en.description },
    es: {
      label: "Español",
      lang: "es",
      link: "/es",
      title: meta.es.title,
      description: meta.es.description,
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
  transformHead({ pageData }) {
    if (pageData.isNotFound) return [["meta", { name: "robots", content: "noindex" }]];
    const locale = localeOf(pageData.relativePath);
    const { title, description, ogAlt } = meta[locale];
    const canonical = SITE + localePath[locale];
    const image = `${SITE}/og-${locale}.png`;
    const head: HeadConfig[] = [
      ["link", { rel: "canonical", href: canonical }],
      ["link", { rel: "alternate", hreflang: "en", href: SITE + localePath.en }],
      ["link", { rel: "alternate", hreflang: "es", href: SITE + localePath.es }],
      ["link", { rel: "alternate", hreflang: "x-default", href: SITE + localePath.en }],
      ["meta", { property: "og:type", content: "website" }],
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
      ["script", { type: "application/ld+json" }, jsonLd(locale)],
    ];
    return head;
  },
  // VitePress always links an icon stylesheet for its default theme; this theme has no icons
  // there, so drop the empty request.
  transformHtml(code) {
    return code.replace(/\s*<link rel="preload stylesheet" href="\/vp-icons\.css" as="style">/, "");
  },
  sitemap: {
    hostname: `${SITE}/`,
    transformItems(items) {
      const alternates = [
        { lang: "en", url: SITE + localePath.en },
        { lang: "es", url: SITE + localePath.es },
        { lang: "x-default", url: SITE + localePath.en },
      ];
      return items
        .filter((item) => !item.url.includes("404"))
        .map((item) => {
          // Workers serves /es/index.html at /es (html_handling: drop-trailing-slash).
          const url = item.url === "es/" ? "es" : item.url;
          return { ...item, url, links: alternates };
        });
    },
  },
  vite: {
    build: { cssCodeSplit: false },
  },
});
