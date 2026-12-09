<script setup lang="ts">
/**
 * Documentation and legal pages: VitePress' default docs layout (sidebar, outline,
 * previous/next) with the brand signature and the site's light/dark switch. Layout.vue
 * loads this component asynchronously, so the default theme's CSS (with its global resets)
 * ships in the docs chunk only and never reaches the landing.
 */
import { useData } from "vitepress";
import DefaultTheme from "vitepress/theme-without-fonts";
import { computed } from "vue";
import type { Copy } from "../content";
import { isLegal } from "../docs";
import NzSignature from "./NzSignature.vue";
import SiteFooter from "./SiteFooter.vue";
import ThemeToggle from "./ThemeToggle.vue";
import "../styles/docs.css";

defineProps<{ t: Copy }>();

// Legal pages (privacy, terms) have no sidebar and end with the site footer.
const { page } = useData();
const legal = computed(() => isLegal(page.value.relativePath));
</script>

<template>
  <DefaultTheme.Layout>
    <template #nav-bar-title-before>
      <NzSignature label="Nautaz Browser" />
    </template>
    <template #nav-bar-content-after>
      <ThemeToggle :t="t" />
    </template>
    <template v-if="legal" #layout-bottom>
      <SiteFooter :t="t" />
    </template>
  </DefaultTheme.Layout>
</template>
