<script setup lang="ts">
import { type Copy, DOWNLOAD, REPO } from "../content";
import NzIcon from "./NzIcon.vue";
import NzSignature from "./NzSignature.vue";
import ThemeToggle from "./ThemeToggle.vue";

defineProps<{ t: Copy }>();
</script>

<template>
  <header class="nz-header">
    <div class="nz-header__inner">
      <NzSignature class="nz-header__brand" label="Nautaz Browser" />
      <nav class="nz-header__nav" :aria-label="t.lang === 'es' ? 'Principal' : 'Main'">
        <a href="#demo">{{ t.nav.demo }}</a>
        <a href="#features">{{ t.nav.features }}</a>
        <a href="#download">{{ t.nav.download }}</a>
        <a :href="t.nav.docsHref">{{ t.nav.docs }}</a>
      </nav>
      <div class="nz-header__tools">
        <a
          class="nz-header__lang"
          :href="t.altLocale.href"
          :hreflang="t.lang === 'es' ? 'en' : 'es'"
          :lang="t.lang === 'es' ? 'en' : 'es'"
          :title="t.altLocale.label"
        >
          <NzIcon name="globe" />
          <span>{{ t.altLocale.short }}</span>
          <span class="nz-sr">: {{ t.altLocale.label }}</span>
        </a>
        <ThemeToggle :t="t" />
        <a class="nz-header__icon" :href="REPO" :aria-label="t.nav.github">
          <NzIcon name="github" />
        </a>
        <a class="nz-button nz-button--small" :href="DOWNLOAD">
          <NzIcon name="download" />
          <span>{{ t.nav.download }}</span>
        </a>
      </div>
    </div>
  </header>
</template>
