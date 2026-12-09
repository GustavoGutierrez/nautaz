<script setup lang="ts">
import { type Copy, RELEASES, REPO } from "../content";
import NzSignature from "./NzSignature.vue";

defineProps<{ t: Copy }>();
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
        <a :href="t.altLocale.href" :hreflang="t.lang === 'es' ? 'en' : 'es'" :lang="t.lang === 'es' ? 'en' : 'es'">{{
          t.altLocale.label
        }}</a>
      </nav>
      <div class="nz-footer__legal">
        <p>{{ t.footer.license }}</p>
        <p>
          <a href="/fonts/OFL.txt">{{ t.footer.font }}</a>
        </p>
      </div>
    </div>
  </footer>
</template>
