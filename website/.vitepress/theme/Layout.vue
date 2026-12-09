<script setup lang="ts">
import { useData } from "vitepress";
import { computed, defineAsyncComponent } from "vue";
import LandingPage from "./components/LandingPage.vue";
import BackToTop from "./components/BackToTop.vue";
import ConsentBanner from "./components/ConsentBanner.vue";
import NotFound from "./components/NotFound.vue";
import SiteFooter from "./components/SiteFooter.vue";
import SiteHeader from "./components/SiteHeader.vue";
import { copy } from "./content";
import { usesDocsLayout } from "./docs";

// Its own chunk (with the default theme's CSS), loaded only by documentation and legal pages.
const DocsLayout = defineAsyncComponent(() => import("./components/DocsLayout.vue"));

const { page, frontmatter, lang } = useData();
const t = computed(() => (lang.value === "es" ? copy.es : copy.en));
const docs = computed(() => !page.value.isNotFound && usesDocsLayout(page.value.relativePath));
</script>

<template>
  <DocsLayout v-if="docs" :t="t" />
  <template v-else>
    <a class="nz-skip" href="#main">{{ t.skip }}</a>
    <SiteHeader :t="t" />
    <NotFound v-if="page.isNotFound" />
    <LandingPage v-else-if="frontmatter.layout === 'landing'" :t="t" />
    <main v-else id="main" class="nz-prose"><Content /></main>
    <SiteFooter :t="t" />
    <BackToTop :t="t" />
  </template>
  <ConsentBanner :t="t" />
</template>
