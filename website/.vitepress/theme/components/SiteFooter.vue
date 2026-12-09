<script setup lang="ts">
import { useData } from "vitepress";
import { computed } from "vue";
import { openPreferences } from "../consent";
import { type Copy, RELEASES, REPO } from "../content";
import { isLegal } from "../docs";
import NzSignature from "./NzSignature.vue";

const props = defineProps<{ t: Copy }>();

// On a legal page the language link leads to the same page in the other language.
const { page } = useData();
const altHref = computed(() => {
  const path = page.value.relativePath;
  if (!isLegal(path)) return props.t.altLocale.href;
  const name = path.replace(/^es\//, "").replace(/\.md$/, "");
  return props.t.lang === "es" ? `/${name}` : `/es/${name}`;
});
</script>

<template>
  <footer class="nz-footer">
    <div class="nz-wrap nz-footer__inner">
      <div class="nz-footer__brand">
        <NzSignature class="nz-footer__signature" label="Nautaz Browser" />
        <p class="nz-footer__tagline">{{ t.footer.tagline }}</p>
      </div>
      <nav class="nz-footer__nav" :aria-label="t.lang === 'es' ? 'Pie de página' : 'Footer'">
        <a :href="t.nav.docsHref">{{ t.nav.docs }}</a>
        <a :href="REPO" target="_blank" rel="noopener noreferrer">{{ t.footer.repo }}</a>
        <a :href="RELEASES" target="_blank" rel="noopener noreferrer">{{ t.footer.releases }}</a>
        <a :href="altHref" :hreflang="t.lang === 'es' ? 'en' : 'es'" :lang="t.lang === 'es' ? 'en' : 'es'">{{
          t.altLocale.label
        }}</a>
      </nav>
      <div class="nz-footer__legal">
        <p>{{ t.footer.license }}</p>
        <p>
          <a href="/fonts/OFL.txt">{{ t.footer.font }}</a>
        </p>
        <p class="nz-footer__legal-links">
          <a :href="t.footer.privacyHref">{{ t.footer.privacy }}</a>
          <span aria-hidden="true">·</span>
          <a :href="t.footer.termsHref">{{ t.footer.terms }}</a>
          <span aria-hidden="true">·</span>
          <button type="button" class="nz-footer__link-button" @click="openPreferences">{{ t.footer.cookies }}</button>
        </p>
      </div>
    </div>
  </footer>
</template>
