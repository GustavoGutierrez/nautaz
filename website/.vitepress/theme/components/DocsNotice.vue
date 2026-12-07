<script setup lang="ts">
/** Shown above every documentation page while the docs are still being written. */
defineProps<{ lang: "en" | "es" }>();

const SKILL = "https://github.com/GustavoGutierrez/nautaz/tree/main/skills/nautaz-browser";
</script>

<template>
  <p class="nz-docs-notice">
    <template v-if="lang === 'es'">
      <strong>Documentación inicial.</strong> Cubre lo básico y vendrán más páginas. La referencia
      completa de comandos está en la <a :href="SKILL">skill nautaz-browser</a>.
    </template>
    <template v-else>
      <strong>Early docs.</strong> They cover the basics; more pages are coming. The full command
      reference is the <a :href="SKILL">nautaz-browser skill</a>.
    </template>
  </p>
</template>
