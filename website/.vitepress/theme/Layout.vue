<script setup lang="ts">
import { useData } from "vitepress";
import { computed } from "vue";
import LandingPage from "./components/LandingPage.vue";
import NotFound from "./components/NotFound.vue";
import SiteFooter from "./components/SiteFooter.vue";
import SiteHeader from "./components/SiteHeader.vue";
import { copy } from "./content";

const { page, frontmatter, lang } = useData();
const t = computed(() => (lang.value === "es" ? copy.es : copy.en));
</script>

<template>
  <a class="nz-skip" href="#main">{{ t.skip }}</a>
  <SiteHeader :t="t" />
  <NotFound v-if="page.isNotFound" />
  <LandingPage v-else-if="frontmatter.layout === 'landing'" :t="t" />
  <main v-else id="main" class="nz-prose"><Content /></main>
  <SiteFooter :t="t" />
</template>
