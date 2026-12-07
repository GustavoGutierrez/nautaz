<script setup lang="ts">
/**
 * Floating "back to top" button. Shows after the visitor scrolls past one viewport. The scroll
 * follows the root's CSS scroll-behavior (smooth, or instant under prefers-reduced-motion), and
 * focus moves to the top of the page so keyboard and screen-reader users land there too.
 */
import { onMounted, onUnmounted, ref } from "vue";
import type { Copy } from "../content";
import NzIcon from "./NzIcon.vue";

defineProps<{ t: Copy }>();

const shown = ref(false);
let frame = 0;

function update() {
  frame = 0;
  shown.value = window.scrollY > window.innerHeight;
}

function onScroll() {
  if (!frame) frame = requestAnimationFrame(update);
}

function toTop() {
  window.scrollTo({ top: 0 });
  const main = document.getElementById("main");
  if (main) {
    if (!main.hasAttribute("tabindex")) main.setAttribute("tabindex", "-1");
    main.focus({ preventScroll: true });
  }
}

onMounted(() => {
  update();
  window.addEventListener("scroll", onScroll, { passive: true });
});

onUnmounted(() => {
  window.removeEventListener("scroll", onScroll);
  if (frame) cancelAnimationFrame(frame);
});
</script>

<template>
  <button
    type="button"
    class="nz-to-top"
    :class="{ 'is-shown': shown }"
    :aria-label="t.backToTop"
    :title="t.backToTop"
    :tabindex="shown ? 0 : -1"
    :aria-hidden="shown ? undefined : 'true'"
    @click="toTop"
  >
    <NzIcon name="arrowUp" />
  </button>
</template>
