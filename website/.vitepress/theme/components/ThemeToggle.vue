<script setup lang="ts">
/**
 * Light/dark switch. Until the visitor chooses, the page follows the system scheme; the
 * choice is stored in localStorage and applied before paint by the inline head script.
 */
import { onMounted, onUnmounted, ref } from "vue";
import type { Copy } from "../content";
import NzIcon from "./NzIcon.vue";

defineProps<{ t: Copy }>();

const KEY = "nz-theme";
const dark = ref(false);
let media: MediaQueryList | undefined;

function effectiveDark(): boolean {
  const chosen = document.documentElement.dataset.theme;
  if (chosen === "dark") return true;
  if (chosen === "light") return false;
  return media?.matches ?? false;
}

function sync() {
  dark.value = effectiveDark();
}

function toggle() {
  const next = dark.value ? "light" : "dark";
  document.documentElement.dataset.theme = next;
  try {
    localStorage.setItem(KEY, next);
  } catch {
    // Storage blocked: the choice lasts for this page only.
  }
  sync();
}

onMounted(() => {
  media = window.matchMedia("(prefers-color-scheme: dark)");
  media.addEventListener("change", sync);
  sync();
});

onUnmounted(() => media?.removeEventListener("change", sync));
</script>

<template>
  <button
    type="button"
    class="nz-header__icon nz-theme-toggle"
    :aria-label="dark ? t.nav.toLight : t.nav.toDark"
    :title="dark ? t.nav.toLight : t.nav.toDark"
    @click="toggle"
  >
    <NzIcon :name="dark ? 'sun' : 'moon'" />
  </button>
</template>
