<script setup lang="ts">
/**
 * Consent banner for Google Analytics (consent.ts). A fixed bar at the bottom: it never moves
 * the page content, and while it is open the page gains bottom padding of the bar's height so
 * nothing stays hidden under it. Rendered only on the client after mount: no markup in the
 * static HTML, so visitors without JavaScript see nothing and load nothing.
 */
import { nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { bannerOpen, choose, focusBanner, initConsent } from "../consent";
import type { Copy } from "../content";

defineProps<{ t: Copy }>();

const mounted = ref(false);
const bar = ref<HTMLElement | null>(null);
let observer: ResizeObserver | undefined;

function reserveSpace() {
  const root = document.documentElement;
  if (bannerOpen.value && bar.value) {
    root.style.setProperty("--nz-consent-space", `${bar.value.offsetHeight}px`);
    root.classList.add("nz-consent-open");
  } else {
    root.classList.remove("nz-consent-open");
  }
}

watch(bannerOpen, async (open) => {
  await nextTick();
  observer?.disconnect();
  if (open && bar.value) observer?.observe(bar.value);
  reserveSpace();
  // Reopened from "Cookie preferences": move focus into the bar (never when shown on page load).
  if (open && focusBanner.value) bar.value?.querySelector<HTMLElement>("button")?.focus();
  focusBanner.value = false;
});

onMounted(async () => {
  observer = new ResizeObserver(reserveSpace);
  mounted.value = true;
  initConsent();
  await nextTick();
  if (bannerOpen.value && bar.value) observer.observe(bar.value);
  reserveSpace();
});

onUnmounted(() => observer?.disconnect());
</script>

<template>
  <section
    v-if="mounted && bannerOpen"
    ref="bar"
    class="nz-consent"
    role="region"
    aria-labelledby="nz-consent-title"
    :lang="t.lang"
  >
    <div class="nz-consent__inner">
      <div class="nz-consent__text">
        <h2 id="nz-consent-title" class="nz-consent__title">{{ t.consent.title }}</h2>
        <p>
          {{ t.consent.text }}
          <a :href="t.footer.privacyHref">{{ t.consent.policy }}</a>
        </p>
      </div>
      <div class="nz-consent__actions">
        <button type="button" class="nz-consent__button" @click="choose('denied')">{{ t.consent.reject }}</button>
        <button type="button" class="nz-consent__button" @click="choose('granted')">{{ t.consent.accept }}</button>
      </div>
    </div>
  </section>
</template>

<style>
/* Global (not scoped): the docs layout and the landing both render it. */
.nz-consent-open body {
  padding-bottom: var(--nz-consent-space, 0px);
}

.nz-consent {
  position: fixed;
  inset: auto 0 0 0;
  z-index: 100;
  border-top: 1px solid var(--nz-border);
  background: var(--nz-surface);
  color: var(--nz-text);
  font-family: var(--nz-font);
  font-size: 0.9375rem;
  line-height: 1.5;
  box-shadow: 0 -6px 24px color-mix(in srgb, var(--nz-text) 10%, transparent);
}

.nz-consent__inner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 0.75rem 2rem;
  max-width: var(--nz-max);
  margin-inline: auto;
  padding: 1rem var(--nz-gutter);
}

.nz-consent__text {
  flex: 1 1 32rem;
  min-width: 0;
}

.nz-consent__title {
  margin: 0 0 0.25rem;
  font-size: 1rem;
  font-weight: 700;
  line-height: 1.3;
  border: 0;
  padding: 0;
  letter-spacing: normal;
}

.nz-consent__text p {
  margin: 0;
  color: var(--nz-text-muted);
}

.nz-consent__text a {
  color: var(--nz-action);
  text-decoration: underline;
  text-underline-offset: 0.2em;
}

.nz-consent__actions {
  display: flex;
  flex: 0 0 auto;
  gap: 0.75rem;
}

/* Accept and reject look the same: no option is pushed over the other. */
.nz-consent__button {
  min-height: 2.75rem;
  min-width: 7.5rem;
  padding: 0.5rem 1.125rem;
  border: 1px solid var(--nz-action);
  border-radius: var(--nz-radius-control);
  background: transparent;
  color: var(--nz-text);
  font: inherit;
  font-weight: 600;
  cursor: pointer;
  transition: background-color 140ms ease;
}

.nz-consent__button:hover {
  background: color-mix(in srgb, var(--nz-action) 12%, transparent);
}

.nz-consent__button:focus-visible,
.nz-consent__text a:focus-visible {
  outline: 2px solid var(--nz-focus);
  outline-offset: 2px;
}

@media (max-width: 30rem) {
  .nz-consent__inner {
    padding-block: 0.75rem;
  }

  .nz-consent__actions {
    flex: 1 1 100%;
  }

  .nz-consent__button {
    flex: 1 1 0;
    min-width: 0;
  }
}

@media (prefers-reduced-motion: reduce) {
  .nz-consent__button {
    transition: none;
  }
}
</style>
