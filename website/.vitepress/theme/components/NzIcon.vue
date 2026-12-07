<script setup lang="ts">
/**
 * Small authored icon set: 24 px grid, 1.75 stroke, round joins. Decorative by default
 * (aria-hidden); every icon sits next to a text label.
 */
defineProps<{ name: "github" | "download" | "play" | "check" | "clock" | "arrow" | "lock" | "globe" | "sun" | "moon" | "copy" | "alert" | "menu" | "close" | "arrowUp" }>();
</script>

<template>
  <svg
    class="nz-icon"
    viewBox="0 0 24 24"
    width="20"
    height="20"
    aria-hidden="true"
    focusable="false"
  >
    <path
      v-if="name === 'github'"
      fill="currentColor"
      d="M12 2.2a9.9 9.9 0 0 0-3.13 19.3c.5.09.68-.21.68-.48v-1.7c-2.77.6-3.35-1.18-3.35-1.18-.45-1.15-1.1-1.46-1.1-1.46-.9-.62.07-.6.07-.6 1 .07 1.52 1.03 1.52 1.03.89 1.52 2.33 1.08 2.9.83.09-.65.35-1.08.63-1.33-2.21-.25-4.54-1.1-4.54-4.92 0-1.09.39-1.98 1.03-2.67-.1-.26-.45-1.27.1-2.64 0 0 .84-.27 2.74 1.02a9.5 9.5 0 0 1 4.99 0c1.9-1.29 2.74-1.02 2.74-1.02.55 1.37.2 2.38.1 2.64.64.7 1.03 1.58 1.03 2.67 0 3.83-2.34 4.67-4.56 4.91.36.31.68.92.68 1.86v2.75c0 .27.18.58.69.48A9.9 9.9 0 0 0 12 2.2Z"
    />
    <g
      v-else
      fill="none"
      stroke="currentColor"
      stroke-width="1.75"
      stroke-linecap="round"
      stroke-linejoin="round"
    >
      <template v-if="name === 'download'">
        <path d="M12 4v11" />
        <path d="m7 10.5 5 5 5-5" />
        <path d="M5 19.5h14" />
      </template>
      <path v-else-if="name === 'play'" d="M8 5.5v13l10.5-6.5Z" fill="currentColor" />
      <path v-else-if="name === 'check'" d="m5 12.5 4.5 4.5L19 7.5" />
      <template v-else-if="name === 'sun'">
        <circle cx="12" cy="12" r="3.75" />
        <path d="M12 3v2M12 19v2M3 12h2M19 12h2M5.6 5.6l1.4 1.4M17 17l1.4 1.4M5.6 18.4 7 17M17 7l1.4-1.4" />
      </template>
      <path v-else-if="name === 'moon'" d="M19.5 14.5A7.5 7.5 0 0 1 9.5 4.5a7.5 7.5 0 1 0 10 10Z" />
      <template v-else-if="name === 'clock'">
        <circle cx="12" cy="12" r="8" />
        <path d="M12 7.5V12l3 2" />
      </template>
      <template v-else-if="name === 'arrow'">
        <path d="M5 12h13" />
        <path d="m13 7 5 5-5 5" />
      </template>
      <template v-else-if="name === 'lock'">
        <rect x="5.5" y="10.5" width="13" height="9" rx="2" />
        <path d="M8.5 10.5V8a3.5 3.5 0 0 1 7 0v2.5" />
      </template>
      <template v-else-if="name === 'globe'">
        <circle cx="12" cy="12" r="8" />
        <path d="M4 12h16" />
        <path d="M12 4c2.2 2.3 3.2 5 3.2 8s-1 5.7-3.2 8c-2.2-2.3-3.2-5-3.2-8s1-5.7 3.2-8Z" />
      </template>
      <template v-else-if="name === 'copy'">
        <rect x="8.5" y="8.5" width="11" height="11" rx="2" />
        <path d="M15.5 8.5V6.5a2 2 0 0 0-2-2h-7a2 2 0 0 0-2 2v7a2 2 0 0 0 2 2h2" />
      </template>
      <path v-else-if="name === 'menu'" d="M4 7h16M4 12h16M4 17h16" />
      <path v-else-if="name === 'close'" d="M6 6l12 12M18 6 6 18" />
      <template v-else-if="name === 'arrowUp'">
        <path d="M12 19V6" />
        <path d="m7 11 5-5 5 5" />
      </template>
      <template v-else-if="name === 'alert'">
        <path d="M10.3 4.6 3.2 17a2 2 0 0 0 1.7 3h14.2a2 2 0 0 0 1.7-3L13.7 4.6a2 2 0 0 0-3.4 0Z" />
        <path d="M12 9.5v4" />
        <path d="M12 17h.01" />
      </template>
    </g>
  </svg>
</template>
