import type { Theme } from "vitepress";
import Layout from "./Layout.vue";
import "./styles/tokens.css";
import "./styles/base.css";
import "./styles/landing.css";

/**
 * Custom theme for nautaz.dev. It does not extend the VitePress default theme: the site is a
 * single landing page per locale, and skipping the default theme keeps the page light. When a
 * documentation section is added, extend `vitepress/theme-without-fonts` here and render
 * `DefaultTheme.Layout` for doc pages in Layout.vue (the landing keeps `layout: landing`).
 */
export default {
  Layout,
} satisfies Theme;
