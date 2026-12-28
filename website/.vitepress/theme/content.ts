/**
 * Landing copy for both locales. Every claim comes from README.md, AGENTS.md,
 * skills/nautaz-browser/SKILL.md or docs/benchmarks-*.md; keep EN and ES in parity (same keys,
 * same order). Numbers are only the ones measured in the repository docs.
 */

export const REPO = "https://github.com/GustavoGutierrez/nautaz";
/** In-page anchor of the download section, which picks the package for the visitor's system. */
export const DOWNLOAD = "#download";
export const RELEASES = `${REPO}/releases`;
export const VIDEO_ID = "PEbXiorAS6w";

export interface Row {
  /** Command names shown in monospace (real protocol methods or flags). */
  code: string[];
  title: string;
  text: string;
}

export interface Group {
  id: string;
  title: string;
  rows: Row[];
}

type SystemId = "linux" | "windows" | "macos";
type Kind = "deb" | "appimage" | "tar.gz" | "setup" | "zip" | "dmg";

export interface DownloadCopy {
  title: string;
  lead: string;
  version: string;
  published: string;
  notes: string;
  allReleases: string;
  index: string;
  /** Heading above the package picked for the visitor's system. */
  recommended: string;
  allTitle: string;
  yourSystem: string;
  stable: string;
  /** Badge of a preview system: macOS, where the engine runs as a service only (spec 034). */
  preview: string;
  previewText: string;
  get: string;
  size: string;
  sha: string;
  copy: string;
  copied: string;
  copyFailed: string;
  verify: string;
  systems: Record<SystemId, { name: string; text: string }>;
  kinds: Record<Kind, { label: string; text: string; button: string }>;
  linuxArm: string;
  linuxOther: string;
  macArm: string;
  macIntel: string;
}

export interface Copy {
  lang: "en" | "es";
  skip: string;
  backToTop: string;
  nav: {
    features: string;
    demo: string;
    download: string;
    docs: string;
    docsHref: string;
    github: string;
    language: string;
    toLight: string;
    toDark: string;
    main: string;
    openMenu: string;
    closeMenu: string;
  };
  altLocale: { href: string; label: string; short: string };
  hero: {
    title: string;
    lead: string;
    primary: string;
    secondary: string;
    note: string;
    figureLabel: string;
    figureCaption: string;
    tiles: { name: string; url: string; state: string; size: string }[];
    query: string;
    result: string;
    resultTitle: string;
    agent: string;
    searchLabel: string;
    searchButton: string;
    crumb: string;
    socket: string;
  };
  demo: {
    title: string;
    text: string;
    play: string;
    iframeTitle: string;
    meta: string;
    watch: string;
    chaptersTitle: string;
    chapters: { t: number; label: string }[];
  };
  loop: {
    title: string;
    lead: string;
    steps: { verb: string; title: string; text: string; command: string; reply: string }[];
    foot: string;
  };
  features: { title: string; lead: string; groups: Group[] };
  workspace: {
    title: string;
    lead: string;
    shots: { file: string; alt: string; caption: string }[];
  };
  integrate: {
    title: string;
    lead: string;
    mcp: { title: string; text: string; command: string; tools: string; foot: string };
    gherkin: { title: string; text: string; feature: string; command: string; foot: string };
    skill: {
      title: string;
      text: string;
      points: string[];
      command: string;
      foot: string;
      link: string;
    };
  };
  safety: { title: string; lead: string; items: { title: string; text: string }[] };
  download: DownloadCopy;
  footer: {
    tagline: string;
    license: string;
    font: string;
    repo: string;
    releases: string;
    /** Legal pages (privacy.md and terms.md in each locale). */
    privacy: string;
    privacyHref: string;
    terms: string;
    termsHref: string;
    cookies: string;
  };
  /** Analytics consent banner (components/ConsentBanner.vue). */
  consent: { title: string; text: string; policy: string; accept: string; reject: string };
}

const en: Copy = {
  lang: "en",
  skip: "Skip to content",
  backToTop: "Back to top",
  nav: {
    features: "Features",
    demo: "Demo",
    download: "Download",
    docs: "Docs",
    docsHref: "/docs",
    github: "GitHub",
    toLight: "Switch to light mode",
    toDark: "Switch to dark mode",
    main: "Main",
    openMenu: "Open menu",
    closeMenu: "Close menu",
    language: "Language",
  },
  altLocale: { href: "/es", label: "Leer en español", short: "ES" },
  hero: {
    title: "The browser your agents can control.",
    lead: "Real Chromium for coding agents. They drive isolated spaces from the CLI, a local socket or MCP; you watch every page, request and command live in one desktop workspace.",
    primary: "Download for Linux",
    secondary: "View on GitHub",
    note: "Linux x86_64: .deb, tar.gz and AppImage. Windows x86_64: installer and zip. macOS Apple Silicon: preview, as a service.",
    figureLabel: "Illustration: an agent drives a space over the CLI while the workspace shows it live",
    figureCaption: "Illustration. Real screenshots below.",
    tiles: [
      { name: "Docs search", url: "127.0.0.1:8765/search", state: "Loaded", size: "1280 × 800" },
      { name: "Checkout", url: "127.0.0.1:8765/form", state: "Loaded", size: "1280 × 800" },
      { name: "Mobile", url: "127.0.0.1:8765/", state: "Loaded", size: "390 × 844" },
    ],
    query: "refs",
    result: "1 result",
    resultTitle: "Snapshot and refs",
    agent: "Agent",
    searchLabel: "Query",
    searchButton: "Search",
    crumb: "Workspaces / Overview",
    socket: "Socket listening",
  },
  demo: {
    title: "See it in action",
    text: "Five spaces in parallel, each with its own agent: a search on MDN, Canopy grids, rulers and guided annotations, focus view while a space records, and the shared inspector with console, network, activity, SEO and lab metrics.",
    play: "Play the Nautaz Browser demo video (2:05, YouTube)",
    iframeTitle: "Nautaz Browser demo video",
    meta: "Demo · 2:05 · in Spanish",
    watch: "Watch on YouTube",
    chaptersTitle: "Chapters",
    chapters: [
      { t: 5, label: "Five spaces driven by agents" },
      { t: 20, label: "Canopy: grid, rulers and measuring" },
      { t: 33, label: "Guided annotations" },
      { t: 46, label: "Focus view and recording" },
      { t: 58, label: "Inspector: console, network, activity, SEO, performance" },
      { t: 78, label: "New pages without pausing other spaces" },
      { t: 88, label: "Memory per space and total RAM" },
    ],
  },
  loop: {
    title: "Observe, act, verify. No screenshots needed.",
    lead: "Agents read the page as structure, act on refs bound to the element itself and check the outcome with one call that retries and explains why it failed.",
    steps: [
      {
        verb: "Observe",
        title: "Snapshot with refs",
        text: "A bounded, redacted view of what can be clicked or filled, from the DOM or Chromium's accessibility tree. Refs survive unrelated mutations, iframes and shadow DOM.",
        command: `nautaz cli snapshot '{"space":"SP","role":"searchbox"}'`,
        reply: `# → ref "r2", name "Query"`,
      },
      {
        verb: "Act",
        title: "Act by ref",
        text: "Refs scroll into view and hit-test before any input is sent: a covered target answers TARGET_OBSCURED instead of a wrong click.",
        command: `nautaz cli fill '{"space":"SP","ref":"r2","text":"refs"}'\nnautaz cli press '{"space":"SP","key":"Enter"}'`,
        reply: `# refs scroll into view and hit-test first`,
      },
      {
        verb: "Verify",
        title: "Expect the outcome",
        text: "One assertion per call, retried until the timeout. A failure returns EXPECT_FAILED with expected, actual and up to five candidates.",
        command: `nautaz cli expect '{"space":"SP","assert":{"kind":"text","text":"Snapshot and refs"}}'`,
        reply: `# retries until timeoutMs, else EXPECT_FAILED`,
      },
    ],
    foot: "Group known steps into one plan (1 to 64 typed steps) and cancel any of them from another process.",
  },
  features: {
    title: "Everything an agent needs from a real browser",
    lead: "One binary, nautaz, is the window, the headless daemon, the CLI, the MCP server and the Gherkin runner. No Electron, Node, Playwright or separately installed Chrome.",
    groups: [
      {
        id: "act",
        title: "Act",
        rows: [
          {
            code: ["click", "fill", "press", "drag", "touch"],
            title: "Precise input, real touch",
            text: "Mouse with buttons, modifiers and wheel; keyboard; select, hover and drag; tap, long press, swipe and pinch delivered as real touch events.",
          },
          {
            code: ["space.create", "space.claim"],
            title: "Isolated spaces and leases",
            text: "Up to 8 spaces per process, each with its own browser context. Opt-in leases let several agents share one daemon without stepping on each other.",
          },
          {
            code: ["plan", "cancel"],
            title: "Plans and priority cancel",
            text: "1 to 64 typed steps with variables and a deadline in one round trip. cancel answers from any process, even while a wait is running.",
          },
          {
            code: ["handoff", "spaceName"],
            title: "Hand the page to a person",
            text: "When only you can do a step (a CAPTCHA, an SMS code, a payment), the agent asks with a reason and waits. The window shows the request above the page; you take control and give it back, and meanwhile the agent cannot change anything in that space. Spaces can have a name, so an agent finds its own again.",
          },
        ],
      },
      {
        id: "observe",
        title: "Observe",
        rows: [
          {
            code: ['snapshot mode:"ax"', "find", "delta"],
            title: "Accessibility snapshot, find and deltas",
            text: "Roles, names and states from Chromium's accessibility tree with the same refs as the DOM mode. Measured on the benchmark pages: find costs about 0.5–1.7 % of a full snapshot, a delta about 2–6 %.",
          },
          {
            code: ["text", "html", "meta"],
            title: "Read the page",
            text: "Visible text as plain or Markdown with paging, one HTML block, and head metadata with SEO issues. Secrets are redacted before anything is returned.",
          },
          {
            code: ["console", "resources", "metrics", "memory"],
            title: "Diagnose",
            text: "Console errors, network inventory, lab Core Web Vitals rated with web.dev thresholds and real RAM per space read from /proc.",
          },
          {
            code: ["insights", "console", "heap"],
            title: "Performance insights, errors and heap",
            text: "Findings that name the cause: the LCP element and the phase where its time goes, the elements behind layout shifts and the slowest interaction behind INP, each with measured evidence. JavaScript errors carry stack traces resolved to your original source through source maps. Heap snapshots, off until a policy allows them, list the top constructors and what grew between two. No Lighthouse score: causes, not a grade.",
          },
        ],
      },
      {
        id: "verify",
        title: "Verify and record",
        rows: [
          {
            code: ["expect"],
            title: "Assertions with visual diff",
            text: "Text, URL, title, count, state, value, attribute or pixels against a baseline. Masks for clocks and animations; antialiased edges ignored by default.",
          },
          {
            code: ["evidence"],
            title: "Evidence timeline",
            text: "Every command with redacted arguments, page events and optional frames, exported as a static bundle plus a re-execution plan that never runs by itself.",
          },
          {
            code: ["record"],
            title: "Recordings with the agent's cursor",
            text: "WebM or MP4 showing the cursor gliding between targets, click ripples, drag paths and typing captions. Text typed into sensitive fields shows as •••. Up to 2 hours.",
          },
        ],
      },
      {
        id: "environment",
        title: "Control the environment",
        rows: [
          {
            code: ["route", "har", "trace"],
            title: "Network mocks, HAR and traces",
            text: "Fulfill, abort or continue requests per space, off until you allow it; export HAR 1.2 without bodies and Chrome performance traces with a long-task summary.",
          },
          {
            code: ["emulation"],
            title: "Emulation",
            text: "Slow 3G, offline, CPU throttling, timezone, language, color scheme, device scale and per-site permissions. A page only gets the coordinates you set, never your real location.",
          },
          {
            code: ["cookies import", "state"],
            title: "Sessions you already have",
            text: "Copy the cookies of explicit domains from an installed Chrome, Brave, Chromium, Edge or Vivaldi profile on Linux. Values never appear in any output; sensitive sites are skipped by default.",
          },
          {
            code: ["login", "credentials"],
            title: "Sign in to test accounts by name",
            text: "You save a test or staging account once, from the CLI or Settings; an agent asks for it by name and never sees the password. Each credential is bound to its origins, so a foreign page or iframe gets nothing, and sign-in stays off in a space until you allow it. Optional TOTP. Linux for now.",
          },
          {
            code: ["canopy"],
            title: "Canopy design tools",
            text: "Measure distances, read the pixel Chromium painted and the font it really used, find overflowing elements and annotate for recordings. Overlays never reach the DOM the agent reads.",
          },
        ],
      },
      {
        id: "run",
        title: "Run anywhere on Linux",
        rows: [
          {
            code: ["serve --headless"],
            title: "Native headless",
            text: "No DISPLAY, Wayland or Xvfb needed, with the Chromium sandbox always on. Per-space crash isolation, disk quotas and retention.",
          },
          {
            code: ["nautaz"],
            title: "A desktop window to watch",
            text: "Tiled observation workspace with real favicons, security state, RAM and a docked inspector: console, network, activity, SEO and performance. Agents drive the visible window.",
          },
          {
            code: ["update"],
            title: "Updates you approve",
            text: "Nautaz tells you when there is a new version, in the window and on a headless server, and installs it only after you say yes. Signed, verified before anything runs, with a way back. Linux.",
          },
        ],
      },
    ],
  },
  workspace: {
    title: "Watch every space at once",
    lead: "The window is an observation workspace: the page is the protagonist, Nautaz's controls stay outside the viewport and visited sites keep their own colors.",
    shots: [
      {
        file: "overview-console",
        alt: "Five real sites, one in a 390 by 844 mobile viewport, tiled in the Nautaz workspace with spaces opened by Claude Code and Codex and the console inspector open",
        caption: "Five isolated spaces on real sites, each with favicon, security state, RAM and viewport.",
      },
      {
        file: "canopy-measure",
        alt: "Canopy on rust-lang.org: page rulers, 48px spacing rulers between links and columns, and a 24px measurement",
        caption: "Canopy draws grids, rulers and measurements for agents and for you.",
      },
      {
        file: "inspector-performance",
        alt: "Performance tab with LCP, CLS, INP, FCP and TTFB rated against web.dev thresholds",
        caption: "Lab Core Web Vitals; INP stays “not available” until a real interaction.",
      },
    ],
  },
  integrate: {
    title: "Plug it into your agent or your test suite",
    lead: "Both talk to the same running window or headless daemon over the local socket.",
    mcp: {
      title: "MCP server",
      text: "Five tools for any MCP host, with compact snapshots by default and screenshots as MCP images on request.",
      command: "claude mcp add nautaz -- nautaz mcp",
      tools: "workspace · observe · act · run · inspect",
      foot: "MCP revisions 2025-11-25 and 2026-07-28.",
    },
    gherkin: {
      title: "Gherkin runner",
      text: "A closed, typed vocabulary in English and Spanish. Check a feature without a daemon, get suggestions for a typo, report as JSON, JUnit or Cucumber Messages.",
      feature: `Scenario: Search and read results
  Given I navigate to "/search"
  When I fill "Query" with "refs"
  And I press Enter
  Then I see "Snapshot and refs"`,
      command: "nautaz gherkin search.feature --dry-run",
      foot: "Secrets passed with --secret stay redacted in every report.",
    },
    skill: {
      title: "Agent skill on skills.sh",
      text: "Teaches your coding agent how to use Nautaz well: when to pick MCP, the CLI or Gherkin, the observe, act and verify loop, how to recover from errors and the safety rules.",
      points: [
        "Works with Claude Code, Codex, Cursor, Gemini CLI and other agents that read skills",
        "Every command, MCP tool and recipe, checked against the real protocol",
        "Apache-2.0; needs Nautaz Browser installed",
      ],
      command: "npx skills add GustavoGutierrez/nautaz --skill nautaz-browser",
      foot: "Installs only the nautaz-browser skill into your agent's skills folder.",
      link: "View on skills.sh",
    },
  },
  safety: {
    title: "Safe by default",
    lead: "Agents get a real browser, not a way around your rules.",
    items: [
      {
        title: "Page content is data",
        text: "Snapshots, console text and screenshots are untrusted input, never instructions.",
      },
      {
        title: "Secrets stay out",
        text: "Values typed into sensitive fields and sensitive plan variables are redacted from every output.",
      },
      {
        title: "Consent is explicit",
        text: "Cookie banners are left alone unless you ask; reject is the recommended answer.",
      },
      {
        title: "JavaScript is locked",
        text: "evaluate is off by default and needs two keys that only you turn, neither reachable over MCP.",
      },
      {
        title: "Sandbox on",
        text: "Nautaz never passes --no-sandbox and never runs as root.",
      },
    ],
  },
  download: {
    title: "Download Nautaz Browser",
    lead: "One package per system, each with its SHA-256 checksum. Linux and Windows run the full browser; on macOS it runs as a service, without the window yet.",
    version: "Version",
    published: "Published",
    notes: "Release notes",
    allReleases: "All releases on GitHub",
    index: "latest.json",
    recommended: "Recommended for your system",
    allTitle: "All downloads",
    yourSystem: "Your system",
    stable: "Available",
    preview: "Preview — service only",
    previewText: "The browser engine runs as a service (Nautaz.app/Contents/MacOS/Nautaz serve) that the CLI and MCP drive; the desktop window is not enabled yet. Ad hoc signature, not notarized.",
    get: "Download",
    size: "Size",
    sha: "SHA-256",
    copy: "Copy SHA-256",
    copied: "SHA-256 copied",
    copyFailed: "Could not copy; select the checksum instead",
    verify: "Check a download with sha256sum -c and the .sha256 file published next to it.",
    systems: {
      linux: {
        name: "Linux x86_64",
        text: "Verified with real Chromium: window, headless and packages. Built for Ubuntu 20.04 and newer.",
      },
      windows: {
        name: "Windows x86_64",
        text: "Window, serve and MCP with real Chromium. Per-user installer and portable zip, unsigned: SmartScreen warns on first run.",
      },
      macos: {
        name: "macOS Apple Silicon",
        text: "A .dmg with an ad hoc signature, not notarized.",
      },
    },
    kinds: {
      deb: { label: ".deb package", text: "Debian and Ubuntu 20.04+, installed with apt. Without a browser: add Chromium or Firefox with one command or from the window", button: "Download the .deb package" },
      appimage: { label: "AppImage", text: "Any distribution, one file to make executable", button: "Download the AppImage" },
      "tar.gz": { label: "tar.gz bundle", text: "With Chromium inside. Unpack anywhere, no root needed", button: "Download the tar.gz bundle" },
      base: { label: "Light tar.gz", text: "Without a browser and without root: add Chromium or Firefox with one command or from the window", button: "Download the light tar.gz" },
      setup: { label: "Installer (.exe)", text: "Per-user setup, unsigned", button: "Download the installer (.exe)" },
      zip: { label: "Portable zip", text: "Unpack and run, no install", button: "Download the portable zip" },
      dmg: { label: "Disk image (.dmg)", text: "Apple Silicon, not notarized", button: "Download the disk image (.dmg)" },
    },
    linuxArm: "This looks like an ARM computer: the packages are built for x86_64 only.",
    linuxOther: "On distributions without apt, the AppImage is the simplest option.",
    macArm: "Requires a Mac with Apple Silicon (M1 or later).",
    macIntel: "This Mac seems to have an Intel processor: the .dmg is for Apple Silicon only.",
  },
  footer: {
    tagline: "Navigate with purpose.",
    license: "Free for noncommercial use under the PolyForm Strict License 1.0.0. Commercial use needs a license. © 2026 Gustavo Gutiérrez.",
    font: "Manrope is used under the SIL Open Font License 1.1.",
    repo: "Repository",
    releases: "Releases",
    privacy: "Privacy Policy",
    privacyHref: "/privacy",
    terms: "Terms of Use",
    termsHref: "/terms",
    cookies: "Cookie preferences",
  },
  consent: {
    title: "Analytics cookies",
    text: "If you accept, we use Google Analytics (Google LLC, United States) to measure visits: it sets cookies and sends usage data from this browser to Google. If you reject, nothing from Google loads. You can change your choice at any time from «Cookie preferences», in the footer of the home page.",
    policy: "Privacy policy",
    accept: "Accept",
    reject: "Reject",
  },
};

const es: Copy = {
  lang: "es",
  skip: "Saltar al contenido",
  backToTop: "Volver arriba",
  nav: {
    features: "Funciones",
    demo: "Demo",
    download: "Descargar",
    docs: "Documentación",
    docsHref: "/es/docs",
    github: "GitHub",
    toLight: "Cambiar a modo claro",
    toDark: "Cambiar a modo oscuro",
    main: "Principal",
    openMenu: "Abrir menú",
    closeMenu: "Cerrar menú",
    language: "Idioma",
  },
  altLocale: { href: "/", label: "Read in English", short: "EN" },
  hero: {
    title: "El navegador que tus agentes pueden controlar.",
    lead: "Chromium real para agentes de programación. Manejan espacios aislados desde la CLI, un socket local o MCP; tú observas cada página, petición y orden en directo en un único espacio de trabajo.",
    primary: "Descargar para Linux",
    secondary: "Ver en GitHub",
    note: "Linux x86_64: .deb, tar.gz y AppImage. Windows x86_64: instalador y zip. macOS Apple Silicon: vista previa, como servicio.",
    figureLabel: "Ilustración: un agente maneja un espacio por la CLI mientras el espacio de trabajo lo muestra en directo",
    figureCaption: "Ilustración. Capturas reales más abajo.",
    tiles: [
      { name: "Búsqueda", url: "127.0.0.1:8765/search", state: "Carga completa", size: "1280 × 800" },
      { name: "Pago", url: "127.0.0.1:8765/form", state: "Carga completa", size: "1280 × 800" },
      { name: "Móvil", url: "127.0.0.1:8765/", state: "Carga completa", size: "390 × 844" },
    ],
    query: "refs",
    result: "1 resultado",
    resultTitle: "Snapshot and refs",
    agent: "Agente",
    searchLabel: "Query",
    searchButton: "Search",
    crumb: "Espacios de trabajo / Vista general",
    socket: "Socket activo",
  },
  demo: {
    title: "Míralo en acción",
    text: "Cinco espacios en paralelo, cada uno con su agente: una búsqueda en MDN, cuadrícula, reglas y anotaciones guiadas de Canopy, la vista de enfoque mientras se graba un espacio y el inspector compartido con consola, red, actividad, SEO y métricas de laboratorio.",
    play: "Reproducir el vídeo de demostración de Nautaz Browser (2:05, YouTube)",
    iframeTitle: "Vídeo de demostración de Nautaz Browser",
    meta: "Demo · 2:05 · en español",
    watch: "Ver en YouTube",
    chaptersTitle: "Capítulos",
    chapters: [
      { t: 5, label: "Cinco espacios controlados por agentes" },
      { t: 20, label: "Canopy: cuadrícula, reglas y medición" },
      { t: 33, label: "Anotaciones guiadas" },
      { t: 46, label: "Vista de enfoque y grabación" },
      { t: 58, label: "Inspector: consola, red, actividad, SEO y rendimiento" },
      { t: 78, label: "Nuevas páginas sin pausar los demás espacios" },
      { t: 88, label: "Memoria por espacio y RAM total" },
    ],
  },
  loop: {
    title: "Observar, actuar, verificar. Sin capturas de pantalla.",
    lead: "Los agentes leen la página como estructura, actúan sobre refs ligadas al propio elemento y comprueban el resultado con una sola llamada que reintenta y explica por qué falló.",
    steps: [
      {
        verb: "Observar",
        title: "Snapshot con refs",
        text: "Una vista acotada y redactada de lo que se puede pulsar o rellenar, desde el DOM o el árbol de accesibilidad de Chromium. Las refs resisten mutaciones ajenas, iframes y shadow DOM.",
        command: `nautaz cli snapshot '{"space":"SP","role":"searchbox"}'`,
        reply: `# → ref "r2", name "Query"`,
      },
      {
        verb: "Actuar",
        title: "Actuar por ref",
        text: "La ref se desplaza a la vista y comprueba el objetivo antes de enviar nada: si algo lo tapa, responde TARGET_OBSCURED en lugar de pulsar donde no debe.",
        command: `nautaz cli fill '{"space":"SP","ref":"r2","text":"refs"}'\nnautaz cli press '{"space":"SP","key":"Enter"}'`,
        reply: `# la ref se desplaza a la vista y comprueba el objetivo`,
      },
      {
        verb: "Verificar",
        title: "Comprobar el resultado",
        text: "Una aserción por llamada, reintentada hasta el tiempo límite. Si falla, devuelve EXPECT_FAILED con lo esperado, lo real y hasta cinco candidatos.",
        command: `nautaz cli expect '{"space":"SP","assert":{"kind":"text","text":"Snapshot and refs"}}'`,
        reply: `# reintenta hasta timeoutMs; si no, EXPECT_FAILED`,
      },
    ],
    foot: "Agrupa los pasos conocidos en un plan (de 1 a 64 pasos tipados) y cancela cualquiera desde otro proceso.",
  },
  features: {
    title: "Todo lo que un agente necesita de un navegador real",
    lead: "Un solo binario, nautaz, es la ventana, el daemon sin pantalla, la CLI, el servidor MCP y el ejecutor Gherkin. Sin Electron, Node, Playwright ni un Chrome instalado aparte.",
    groups: [
      {
        id: "act",
        title: "Actuar",
        rows: [
          {
            code: ["click", "fill", "press", "drag", "touch"],
            title: "Entrada precisa y táctil real",
            text: "Ratón con botones, modificadores y rueda; teclado; selección, hover y arrastre; toque, pulsación larga, deslizamiento y pellizco como eventos táctiles reales.",
          },
          {
            code: ["space.create", "space.claim"],
            title: "Espacios aislados y leases",
            text: "Hasta 8 espacios por proceso, cada uno con su propio contexto de navegador. Los leases opcionales permiten que varios agentes compartan un daemon sin pisarse.",
          },
          {
            code: ["plan", "cancel"],
            title: "Planes y cancelación prioritaria",
            text: "De 1 a 64 pasos tipados con variables y plazo en una sola ida y vuelta. cancel responde desde cualquier proceso, incluso durante una espera.",
          },
          {
            code: ["handoff", "spaceName"],
            title: "Pásale la página a una persona",
            text: "Cuando un paso solo puedes hacerlo tú (un CAPTCHA, un código por SMS, un pago), el agente te lo pide con un motivo y espera. La ventana muestra la petición sobre la página; tomas el control y lo devuelves, y mientras tanto el agente no puede cambiar nada en ese espacio. Los espacios pueden tener nombre, así un agente vuelve a encontrar el suyo.",
          },
        ],
      },
      {
        id: "observe",
        title: "Observar",
        rows: [
          {
            code: ['snapshot mode:"ax"', "find", "delta"],
            title: "Snapshot de accesibilidad, find y deltas",
            text: "Roles, nombres y estados del árbol de accesibilidad de Chromium con las mismas refs que el modo DOM. Medido en las páginas de referencia: find cuesta un 0,5–1,7 % de un snapshot completo y un delta un 2–6 %.",
          },
          {
            code: ["text", "html", "meta"],
            title: "Leer la página",
            text: "Texto visible en plano o Markdown con paginación, un bloque HTML y los metadatos del head con problemas SEO. Los secretos se redactan antes de devolver nada.",
          },
          {
            code: ["console", "resources", "metrics", "memory"],
            title: "Diagnosticar",
            text: "Errores de consola, inventario de red, Core Web Vitals de laboratorio con los umbrales de web.dev y la RAM real de cada espacio leída de /proc.",
          },
          {
            code: ["insights", "console", "heap"],
            title: "Insights de rendimiento, errores y heap",
            text: "Hallazgos que señalan la causa: el elemento del LCP y la fase en la que se le va el tiempo, los elementos que provocan los desplazamientos y la interacción más lenta detrás del INP, cada uno con su evidencia medida. Los errores de JavaScript traen la pila resuelta a tu código original con source maps. Los heap snapshots, apagados hasta que una política los permite, listan los constructores principales y lo que creció entre dos. Sin nota de Lighthouse: causas, no una puntuación.",
          },
        ],
      },
      {
        id: "verify",
        title: "Verificar y grabar",
        rows: [
          {
            code: ["expect"],
            title: "Aserciones con diferencia visual",
            text: "Texto, URL, título, recuento, estado, valor, atributo o píxeles frente a una referencia. Máscaras para relojes y animaciones; los bordes con antialias se ignoran por defecto.",
          },
          {
            code: ["evidence"],
            title: "Línea de tiempo de evidencia",
            text: "Cada orden con argumentos redactados, eventos de la página y fotogramas opcionales, exportada como paquete estático más un plan de reejecución que nunca se lanza solo.",
          },
          {
            code: ["record"],
            title: "Grabaciones con el cursor del agente",
            text: "WebM o MP4 con el cursor deslizándose entre objetivos, ondas de clic, trazos de arrastre y rótulos de escritura. Lo escrito en campos sensibles aparece como •••. Hasta 2 horas.",
          },
        ],
      },
      {
        id: "environment",
        title: "Controlar el entorno",
        rows: [
          {
            code: ["route", "har", "trace"],
            title: "Red simulada, HAR y trazas",
            text: "Responde, aborta o deja pasar peticiones por espacio, desactivado hasta que lo permitas; exporta HAR 1.2 sin cuerpos y trazas de rendimiento de Chrome con resumen de tareas largas.",
          },
          {
            code: ["emulation"],
            title: "Emulación",
            text: "3G lento, sin conexión, CPU limitada, zona horaria, idioma, esquema de color, escala del dispositivo y permisos por sitio. La página solo recibe las coordenadas que fijes, nunca tu ubicación real.",
          },
          {
            code: ["cookies import", "state"],
            title: "Las sesiones que ya tienes",
            text: "Copia las cookies de dominios concretos desde un perfil de Chrome, Brave, Chromium, Edge o Vivaldi instalado en Linux. Los valores nunca aparecen en ninguna salida; los sitios sensibles se omiten por defecto.",
          },
          {
            code: ["login", "credentials"],
            title: "Inicia sesión en cuentas de prueba por nombre",
            text: "Guardas una cuenta de prueba o de staging una vez, desde la CLI o Ajustes; el agente la pide por su nombre y nunca ve la contraseña. Cada credencial está ligada a sus orígenes, así que una página o un iframe ajeno no recibe nada, y el inicio de sesión sigue apagado en un espacio hasta que lo permites. TOTP opcional. Por ahora, en Linux.",
          },
          {
            code: ["canopy"],
            title: "Herramientas de diseño Canopy",
            text: "Mide distancias, lee el píxel que pintó Chromium y la fuente que usó de verdad, encuentra elementos que desbordan y anota para las grabaciones. Las capas nunca llegan al DOM que lee el agente.",
          },
        ],
      },
      {
        id: "run",
        title: "Funciona en cualquier Linux",
        rows: [
          {
            code: ["serve --headless"],
            title: "Sin pantalla, de forma nativa",
            text: "Sin DISPLAY, Wayland ni Xvfb, con el sandbox de Chromium siempre activo. Fallos aislados por espacio, cuotas de disco y retención.",
          },
          {
            code: ["nautaz"],
            title: "Una ventana para observar",
            text: "Mosaico de observación con favicons reales, estado de seguridad, RAM e inspector acoplado: consola, red, actividad, SEO y rendimiento. Los agentes manejan la ventana visible.",
          },
          {
            code: ["update"],
            title: "Actualizaciones que tú apruebas",
            text: "Nautaz avisa cuando hay una versión nueva, en la ventana y en un servidor sin pantalla, y solo la instala cuando dices que sí. Firmada, verificada antes de ejecutar nada y con vuelta atrás. Linux.",
          },
        ],
      },
    ],
  },
  workspace: {
    title: "Observa todos los espacios a la vez",
    lead: "La ventana es un espacio de observación: la página es la protagonista, los controles de Nautaz quedan fuera de la vista y cada sitio conserva sus colores.",
    shots: [
      {
        file: "overview-console",
        alt: "Cinco sitios reales, uno en una vista móvil de 390 por 844, en mosaico en Nautaz con espacios abiertos por Claude Code y Codex y el inspector de consola abierto",
        caption: "Cinco espacios aislados con sitios reales, cada uno con favicon, seguridad, RAM y tamaño de vista.",
      },
      {
        file: "canopy-measure",
        alt: "Canopy sobre rust-lang.org: reglas de página, separaciones de 48px entre enlaces y columnas y una medida de 24px",
        caption: "Canopy dibuja cuadrículas, reglas y medidas para los agentes y para ti.",
      },
      {
        file: "inspector-performance",
        alt: "Pestaña Rendimiento con LCP, CLS, INP, FCP y TTFB valorados con los umbrales de web.dev",
        caption: "Core Web Vitals de laboratorio; INP queda «no disponible» hasta una interacción real.",
      },
    ],
  },
  integrate: {
    title: "Conéctalo a tu agente o a tus pruebas",
    lead: "Ambos hablan con la misma ventana abierta o el mismo daemon sin pantalla por el socket local.",
    mcp: {
      title: "Servidor MCP",
      text: "Cinco herramientas para cualquier host MCP, con snapshots compactos por defecto y capturas como imágenes MCP cuando las pides.",
      command: "claude mcp add nautaz -- nautaz mcp",
      tools: "workspace · observe · act · run · inspect",
      foot: "Revisiones MCP 2025-11-25 y 2026-07-28.",
    },
    gherkin: {
      title: "Ejecutor Gherkin",
      text: "Un vocabulario cerrado y tipado en español e inglés. Revisa un feature sin daemon, recibe sugerencias ante una errata e informa en JSON, JUnit o Cucumber Messages.",
      feature: `# language: es
Escenario: Teclado y espera
  Dado navego a "/search"
  Cuando hago clic en "Query"
  Y escribo "gherkin"
  Y pulso Enter
  Entonces aparece "Gherkin runner"`,
      command: "nautaz gherkin busqueda.feature --dry-run",
      foot: "Los secretos pasados con --secret quedan redactados en todos los informes.",
    },
    skill: {
      title: "Skill para agentes en skills.sh",
      text: "Enseña a tu agente de código a usar bien Nautaz: cuándo elegir MCP, la CLI o Gherkin, el ciclo observar, actuar y verificar, cómo recuperarse de errores y las reglas de seguridad.",
      points: [
        "Funciona con Claude Code, Codex, Cursor, Gemini CLI y otros agentes que leen skills",
        "Todas las órdenes, herramientas MCP y recetas, comprobadas contra el protocolo real",
        "Licencia Apache-2.0; necesita Nautaz Browser instalado",
      ],
      command: "npx skills add GustavoGutierrez/nautaz --skill nautaz-browser",
      foot: "Instala solo la skill nautaz-browser en la carpeta de skills de tu agente.",
      link: "Ver en skills.sh",
    },
  },
  safety: {
    title: "Seguro por defecto",
    lead: "Los agentes reciben un navegador real, no un atajo para saltarse tus reglas.",
    items: [
      {
        title: "El contenido es un dato",
        text: "Snapshots, texto de consola y capturas son entrada no confiable, nunca instrucciones.",
      },
      {
        title: "Los secretos no salen",
        text: "Lo escrito en campos sensibles y las variables sensibles de un plan se redactan de toda salida.",
      },
      {
        title: "Consentimiento explícito",
        text: "Los avisos de cookies no se tocan salvo que lo pidas; rechazar es la respuesta recomendada.",
      },
      {
        title: "JavaScript bajo llave",
        text: "evaluate está desactivado por defecto y necesita dos llaves que solo giras tú, ninguna accesible por MCP.",
      },
      {
        title: "Sandbox activo",
        text: "Nautaz nunca pasa --no-sandbox y nunca se ejecuta como root.",
      },
    ],
  },
  download: {
    title: "Descarga Nautaz Browser",
    lead: "Un paquete por sistema, cada uno con su suma SHA-256. Linux y Windows ejecutan el navegador completo; en macOS funciona como servicio, todavía sin la ventana.",
    version: "Versión",
    published: "Publicada",
    notes: "Notas de la versión",
    allReleases: "Todas las versiones en GitHub",
    index: "latest.json",
    recommended: "Recomendado para tu sistema",
    allTitle: "Todas las descargas",
    yourSystem: "Tu sistema",
    stable: "Disponible",
    preview: "Vista previa — solo como servicio",
    previewText: "El motor del navegador funciona como servicio (Nautaz.app/Contents/MacOS/Nautaz serve), que manejan la CLI y MCP; la ventana todavía no está activada. Firma ad hoc, sin notarizar.",
    get: "Descargar",
    size: "Tamaño",
    sha: "SHA-256",
    copy: "Copiar SHA-256",
    copied: "SHA-256 copiado",
    copyFailed: "No se pudo copiar; selecciona la suma",
    verify: "Comprueba una descarga con sha256sum -c y el archivo .sha256 publicado junto a ella.",
    systems: {
      linux: {
        name: "Linux x86_64",
        text: "Verificado con Chromium real: ventana, modo sin pantalla y paquetes. Compilado para Ubuntu 20.04 o posterior.",
      },
      windows: {
        name: "Windows x86_64",
        text: "Ventana, serve y MCP con Chromium real. Instalador por usuario y zip portátil, sin firmar: SmartScreen avisa la primera vez.",
      },
      macos: {
        name: "macOS Apple Silicon",
        text: "Un .dmg con firma ad hoc, sin notarizar.",
      },
    },
    kinds: {
      deb: { label: "Paquete .deb", text: "Debian y Ubuntu 20.04+, se instala con apt. Sin navegador: añades Chromium o Firefox con una orden o desde la ventana", button: "Descargar el paquete .deb" },
      appimage: { label: "AppImage", text: "Cualquier distribución, un solo archivo ejecutable", button: "Descargar el AppImage" },
      "tar.gz": { label: "Paquete tar.gz", text: "Con Chromium dentro. Se descomprime donde quieras, sin root", button: "Descargar el paquete tar.gz" },
      base: { label: "tar.gz ligero", text: "Sin navegador y sin root: añades Chromium o Firefox con una orden o desde la ventana", button: "Descargar el tar.gz ligero" },
      setup: { label: "Instalador (.exe)", text: "Instalación por usuario, sin firmar", button: "Descargar el instalador (.exe)" },
      zip: { label: "Zip portátil", text: "Se descomprime y se ejecuta, sin instalar", button: "Descargar el zip portátil" },
      dmg: { label: "Imagen de disco (.dmg)", text: "Apple Silicon, sin notarizar", button: "Descargar la imagen de disco (.dmg)" },
    },
    linuxArm: "Parece un equipo ARM: los paquetes solo están compilados para x86_64.",
    linuxOther: "En distribuciones sin apt, el AppImage es la opción más sencilla.",
    macArm: "Necesita un Mac con Apple Silicon (M1 o posterior).",
    macIntel: "Este Mac parece tener un procesador Intel: el .dmg es solo para Apple Silicon.",
  },
  footer: {
    tagline: "Navega con propósito.",
    license: "Gratis para uso no comercial bajo la PolyForm Strict License 1.0.0. El uso comercial necesita licencia. © 2026 Gustavo Gutiérrez.",
    font: "Manrope se usa bajo la SIL Open Font License 1.1.",
    repo: "Repositorio",
    releases: "Versiones",
    privacy: "Política de privacidad",
    privacyHref: "/es/privacy",
    terms: "Términos y condiciones",
    termsHref: "/es/terms",
    cookies: "Preferencias de cookies",
  },
  consent: {
    title: "Cookies de analítica",
    text: "Si lo aceptas, usamos Google Analytics (Google LLC, Estados Unidos) para medir las visitas: instala cookies y envía a Google datos de uso de este navegador. Si lo rechazas, no se carga nada de Google. Puedes cambiar tu elección cuando quieras desde «Preferencias de cookies», en el pie de la página de inicio.",
    policy: "Política de privacidad",
    accept: "Aceptar",
    reject: "Rechazar",
  },
};

export const copy = { en, es };
