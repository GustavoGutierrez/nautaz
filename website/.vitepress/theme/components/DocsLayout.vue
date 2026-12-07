<script setup lang="ts">
/**
 * Documentation pages: VitePress' default docs layout (sidebar, outline, previous/next) with
 * the brand signature, the site's light/dark switch and the "early docs" notice. Layout.vue
 * loads this component asynchronously, so the default theme's CSS (with its global resets)
 * ships in the docs chunk only and never reaches the landing.
 */
import DefaultTheme from "vitepress/theme-without-fonts";
import type { Copy } from "../content";
import DocsNotice from "./DocsNotice.vue";
import NzSignature from "./NzSignature.vue";
import ThemeToggle from "./ThemeToggle.vue";
import "../styles/docs.css";

defineProps<{ t: Copy }>();
</script>

<template>
  <DefaultTheme.Layout>
    <template #nav-bar-title-before>
      <NzSignature label="Nautaz Browser" />
    </template>
    <template #nav-bar-content-after>
      <ThemeToggle :t="t" />
    </template>
    <template #doc-before>
      <DocsNotice :lang="t.lang" />
    </template>
  </DefaultTheme.Layout>
</template>
