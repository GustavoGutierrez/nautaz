<script setup lang="ts">
/**
 * Site header. On wide screens the section links sit inline; below 54rem they move into a
 * disclosure menu (button + panel under the bar). The panel closes on Escape, on a link, on an
 * outside click and when the viewport grows back past the breakpoint.
 */
import { nextTick, onMounted, onUnmounted, ref } from "vue";
import { type Copy, DOWNLOAD, REPO } from "../content";
import NzIcon from "./NzIcon.vue";
import NzSignature from "./NzSignature.vue";
import ThemeToggle from "./ThemeToggle.vue";

defineProps<{ t: Copy }>();

const open = ref(false);
const header = ref<HTMLElement>();
const toggleButton = ref<HTMLButtonElement>();
const panel = ref<HTMLElement>();
let wide: MediaQueryList | undefined;

function close(returnFocus = false) {
  if (!open.value) return;
  open.value = false;
  if (returnFocus) toggleButton.value?.focus();
}

async function toggle() {
  open.value = !open.value;
  if (open.value) {
    await nextTick();
    panel.value?.querySelector<HTMLElement>("a")?.focus();
  }
}

function onKey(event: KeyboardEvent) {
  if (event.key === "Escape") close(true);
}

function onPointer(event: PointerEvent) {
  if (open.value && !header.value?.contains(event.target as Node)) close();
}

function onWide(event: MediaQueryListEvent) {
  if (event.matches) close();
}

onMounted(() => {
  wide = window.matchMedia("(min-width: 54.01rem)");
  wide.addEventListener("change", onWide);
  document.addEventListener("keydown", onKey);
  document.addEventListener("pointerdown", onPointer);
});

onUnmounted(() => {
  wide?.removeEventListener("change", onWide);
  document.removeEventListener("keydown", onKey);
  document.removeEventListener("pointerdown", onPointer);
});
</script>

<template>
  <header ref="header" class="nz-header" :class="{ 'is-open': open }">
    <div class="nz-header__inner">
      <NzSignature class="nz-header__brand" label="Nautaz Browser" />
      <nav class="nz-header__nav" :aria-label="t.nav.main">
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
        <a class="nz-header__icon nz-header__wide" :href="REPO" target="_blank" rel="noopener noreferrer" :aria-label="t.nav.github">
          <NzIcon name="github" />
        </a>
        <a class="nz-button nz-button--small nz-header__wide" :href="DOWNLOAD">
          <NzIcon name="download" />
          <span>{{ t.nav.download }}</span>
        </a>
        <button
          ref="toggleButton"
          type="button"
          class="nz-header__icon nz-header__menu-toggle"
          aria-controls="nz-mobile-menu"
          :aria-expanded="open ? 'true' : 'false'"
          :aria-label="open ? t.nav.closeMenu : t.nav.openMenu"
          @click="toggle"
        >
          <NzIcon :name="open ? 'close' : 'menu'" />
        </button>
      </div>
    </div>
    <div
      id="nz-mobile-menu"
      ref="panel"
      class="nz-header__panel"
      :hidden="!open"
      @click="(e) => (e.target as HTMLElement).closest('a') && close()"
    >
      <nav :aria-label="t.nav.main">
        <ul class="nz-header__panel-list">
          <li><a href="#demo">{{ t.nav.demo }}</a></li>
          <li><a href="#features">{{ t.nav.features }}</a></li>
          <li><a :href="t.nav.docsHref">{{ t.nav.docs }}</a></li>
          <li>
            <a :href="REPO" target="_blank" rel="noopener noreferrer"><NzIcon name="github" /><span>{{ t.nav.github }}</span></a>
          </li>
        </ul>
        <a class="nz-button nz-header__panel-cta" href="#download">
          <NzIcon name="download" />
          <span>{{ t.nav.download }}</span>
        </a>
      </nav>
    </div>
  </header>
</template>
