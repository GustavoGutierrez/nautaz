<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from "vue";
import { type Copy, DOWNLOAD, REPO } from "../content";
import NzIcon from "./NzIcon.vue";

defineProps<{ t: Copy }>();

/**
 * The scene loops a short agent session (snapshot, fill, press, expect) in CSS. Pause it while
 * it is off screen so the page does no work the visitor cannot see.
 */
const scene = ref<HTMLElement | null>(null);
let observer: IntersectionObserver | undefined;

onMounted(() => {
  if (!scene.value || !("IntersectionObserver" in window)) return;
  observer = new IntersectionObserver(([entry]) => {
    scene.value?.classList.toggle("is-paused", !entry.isIntersecting);
  });
  observer.observe(scene.value);
});

onBeforeUnmount(() => observer?.disconnect());
</script>

<template>
  <section class="nz-hero" aria-labelledby="hero-title">
    <div class="nz-hero__inner">
      <div class="nz-hero__copy">
        <h1 id="hero-title" class="nz-hero__title">{{ t.hero.title }}</h1>
        <div class="nz-hero__side">
          <p class="nz-hero__lead">{{ t.hero.lead }}</p>
          <div class="nz-hero__actions">
            <a class="nz-button nz-button--deep" :href="DOWNLOAD">
              <NzIcon name="download" />
              <span>{{ t.hero.primary }}</span>
            </a>
            <a class="nz-button nz-button--ghost" :href="REPO" target="_blank" rel="noopener noreferrer">
              <NzIcon name="github" />
              <span>{{ t.hero.secondary }}</span>
            </a>
          </div>
          <p class="nz-hero__note">{{ t.hero.note }}</p>
        </div>
      </div>

      <figure class="nz-stage">
        <div ref="scene" class="nz-scene" aria-hidden="true">
          <svg class="nz-channel" viewBox="0 0 1240 540" preserveAspectRatio="none">
            <!-- Banks of the channel the command chips cross: from the terminal's
                 right edge (x 372) to the workspace's left edge (x 496), parallel to
                 the chip path (372,432) -> (496,162). -->
            <line x1="372" y1="402" x2="496" y2="132" />
            <line x1="372" y1="462" x2="496" y2="192" />
          </svg>
          <span class="nz-chip nz-chip--1">snapshot</span>
          <span class="nz-chip nz-chip--2">fill r2</span>
          <span class="nz-chip nz-chip--3">press Enter</span>
          <span class="nz-chip nz-chip--4">expect</span>

          <div class="nz-window nz-depth nz-depth--far">
            <div class="nz-window__bar">
              <svg class="nz-window__mark" viewBox="0 0 100 100">
                <g fill="currentColor">
                  <path d="M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z" />
                  <path
                    d="M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z"
                    transform="rotate(180 50 50)"
                  />
                </g>
              </svg>
              <span class="nz-window__name">Nautaz</span>
              <span class="nz-window__crumb">{{ t.hero.crumb }}</span>
              <span class="nz-window__socket"><i />{{ t.hero.socket }}</span>
            </div>
            <div class="nz-window__tiles">
              <div class="nz-tile nz-tile--main">
                <div class="nz-tile__head">
                  <span class="nz-tile__fav" />
                  <span class="nz-tile__name">{{ t.hero.tiles[0].name }}</span>
                  <span class="nz-tile__state"><i />{{ t.hero.tiles[0].state }}</span>
                </div>
                <div class="nz-tile__url"><NzIcon name="lock" />{{ t.hero.tiles[0].url }}</div>
                <div class="nz-tile__view">
                  <div class="nz-page">
                    <div class="nz-page__title">Search</div>
                    <div class="nz-page__form">
                      <div class="nz-page__input">
                        <span class="nz-page__label">{{ t.hero.searchLabel }}</span>
                        <span class="nz-page__typed">{{ t.hero.query }}</span>
                        <span class="nz-page__caret" />
                        <span class="nz-page__ref">r2</span>
                      </div>
                      <div class="nz-page__btn">{{ t.hero.searchButton }}</div>
                    </div>
                    <div class="nz-page__results">
                      <div class="nz-page__count">{{ t.hero.result }}</div>
                      <div class="nz-page__hit">
                        <b>{{ t.hero.resultTitle }}</b>
                        <span class="nz-page__line" />
                        <span class="nz-page__line nz-page__line--short" />
                      </div>
                    </div>
                  </div>
                  <svg class="nz-wake" viewBox="0 0 100 100" preserveAspectRatio="none">
                    <path class="nz-wake__a" pathLength="1" d="M86 88 Q62 74 36 38" />
                    <path class="nz-wake__b" pathLength="1" d="M36 38 Q55 30 73 38" />
                    <path class="nz-wake__c" pathLength="1" d="M73 38 Q54 52 30 64" />
                  </svg>
                  <span class="nz-ripple nz-ripple--1" />
                  <span class="nz-ripple nz-ripple--2" />
                  <span class="nz-ripple nz-ripple--3" />
                  <span class="nz-cursor">
                    <svg viewBox="0 0 20 24" width="18" height="22">
                      <path d="M2 2 L2 19 L6.5 14.8 L9.6 21.6 L12.6 20.3 L9.6 13.6 L15.8 13.6 Z" />
                    </svg>
                    <span class="nz-cursor__label">{{ t.hero.agent }}</span>
                  </span>
                </div>
                <div class="nz-tile__foot">{{ t.hero.tiles[0].size }}</div>
              </div>

              <div class="nz-tile nz-tile--form">
                <div class="nz-tile__head">
                  <span class="nz-tile__fav nz-tile__fav--b" />
                  <span class="nz-tile__name">{{ t.hero.tiles[1].name }}</span>
                  <span class="nz-tile__state"><i />{{ t.hero.tiles[1].state }}</span>
                </div>
                <div class="nz-tile__url"><NzIcon name="lock" />{{ t.hero.tiles[1].url }}</div>
                <div class="nz-tile__view">
                  <div class="nz-page nz-page--form">
                    <span class="nz-page__line nz-page__line--title" />
                    <span class="nz-page__field nz-page__field--1" />
                    <span class="nz-page__field nz-page__field--2" />
                    <span class="nz-page__field nz-page__field--3" />
                    <span class="nz-page__pill" />
                  </div>
                </div>
                <div class="nz-tile__foot">{{ t.hero.tiles[1].size }}</div>
              </div>

              <div class="nz-tile nz-tile--mobile">
                <div class="nz-tile__head">
                  <span class="nz-tile__fav nz-tile__fav--c" />
                  <span class="nz-tile__name">{{ t.hero.tiles[2].name }}</span>
                </div>
                <div class="nz-tile__url"><NzIcon name="lock" />{{ t.hero.tiles[2].url }}</div>
                <div class="nz-tile__view">
                  <div class="nz-page nz-page--mobile">
                    <span class="nz-page__block" />
                    <span class="nz-page__line" />
                    <span class="nz-page__line nz-page__line--short" />
                    <span class="nz-page__block nz-page__block--b" />
                    <span class="nz-page__line" />
                    <span class="nz-page__line" />
                    <span class="nz-page__line nz-page__line--short" />
                    <span class="nz-page__block" />
                    <span class="nz-page__line" />
                  </div>
                </div>
                <div class="nz-tile__foot">{{ t.hero.tiles[2].size }}</div>
              </div>
            </div>
          </div>

          <div class="nz-term nz-depth nz-depth--near">
            <div class="nz-term__bar"><i /><i /><i /><span>nautaz cli</span></div>
            <ol class="nz-term__lines">
              <li class="nz-term__l nz-term__l--1">
                <span class="nz-term__p">$</span> nautaz cli snapshot
                <span class="nz-term__s">'{"space":"SP","role":"searchbox"}'</span>
              </li>
              <li class="nz-term__r nz-term__r--1"># → ref "r2", name "Query"</li>
              <li class="nz-term__l nz-term__l--2">
                <span class="nz-term__p">$</span> nautaz cli fill
                <span class="nz-term__s">'{"space":"SP","ref":"r2","text":"refs"}'</span>
              </li>
              <li class="nz-term__l nz-term__l--3">
                <span class="nz-term__p">$</span> nautaz cli press
                <span class="nz-term__s">'{"space":"SP","key":"Enter"}'</span>
              </li>
              <li class="nz-term__l nz-term__l--4">
                <span class="nz-term__p">$</span> nautaz cli expect
                <span class="nz-term__s"
                  >'{"space":"SP","assert":{"kind":"text","text":"Snapshot and refs"}}'</span
                >
              </li>
              <li class="nz-term__r nz-term__r--4 nz-term__ok">→ "ok": true</li>
            </ol>
          </div>
        </div>
        <figcaption class="nz-stage__caption">
          <span class="nz-sr">{{ t.hero.figureLabel }}. </span>{{ t.hero.figureCaption }}
        </figcaption>
      </figure>
    </div>
  </section>
</template>
