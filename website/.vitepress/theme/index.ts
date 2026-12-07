import type { Theme } from "vitepress";
import Layout from "./Layout.vue";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/landing.css";

/**
 * Theme for nautaz.dev. The landing (`layout: landing`, at `/` and `/es`) is this theme's own
 * markup. The documentation under `/docs` and `/es/docs` renders VitePress' default docs layout
 * (components/DocsLayout.vue), restyled with the brand tokens in styles/docs.css; it is loaded
 * asynchronously so the default theme's CSS stays out of the landing. Manrope is self-hosted
 * (tokens.css), so the default theme's bundled Inter is skipped.
 */
export default {
  Layout,
} satisfies Theme;
