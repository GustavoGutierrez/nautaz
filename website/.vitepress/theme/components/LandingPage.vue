<script setup lang="ts">
import { type Copy, DOWNLOAD, REPO } from "../content";
import ChannelHero from "./ChannelHero.vue";
import NzIcon from "./NzIcon.vue";
import VideoFacade from "./VideoFacade.vue";

defineProps<{ t: Copy }>();

const media = (file: string, lang: string, width: number) => `/media/${file}-${lang}-${width}.webp`;
</script>

<template>
  <main id="main" class="nz-main">
    <ChannelHero :t="t" />
    <VideoFacade :t="t" />

    <section class="nz-loop nz-section nz-section--muted" aria-labelledby="loop-title">
      <div class="nz-wrap">
        <header class="nz-section__head">
          <h2 id="loop-title" class="nz-h2">{{ t.loop.title }}</h2>
          <p class="nz-lead">{{ t.loop.lead }}</p>
        </header>
        <ol class="nz-loop__steps">
          <li v-for="step in t.loop.steps" :key="step.verb" class="nz-loop__step" data-reveal>
            <pre class="nz-code nz-loop__code"><code><template v-for="(line, i) in step.command.split('\n')" :key="i"><span class="nz-code__p">$ </span>{{ line }}
</template><span class="nz-code__c">{{ step.reply }}</span></code></pre>
            <div class="nz-loop__verb"><span>{{ step.verb }}</span></div>
            <div class="nz-loop__text">
              <h3 class="nz-h3">{{ step.title }}</h3>
              <p>{{ step.text }}</p>
            </div>
          </li>
        </ol>
        <p class="nz-loop__foot">{{ t.loop.foot }}</p>
      </div>
    </section>

    <section id="features" class="nz-features nz-section" aria-labelledby="features-title">
      <div class="nz-wrap">
        <header class="nz-section__head">
          <h2 id="features-title" class="nz-h2">{{ t.features.title }}</h2>
          <p class="nz-lead">{{ t.features.lead }}</p>
        </header>
        <div v-for="group in t.features.groups" :key="group.id" class="nz-ledger">
          <h3 class="nz-ledger__title">{{ group.title }}</h3>
          <ul class="nz-ledger__rows">
            <li v-for="row in group.rows" :key="row.title" class="nz-ledger__row">
              <div class="nz-ledger__code">
                <code v-for="c in row.code" :key="c">{{ c }}</code>
              </div>
              <div class="nz-ledger__body">
                <h4 class="nz-ledger__name">{{ row.title }}</h4>
                <p>{{ row.text }}</p>
              </div>
            </li>
          </ul>
        </div>
      </div>
    </section>

    <section class="nz-shots nz-section nz-section--muted" aria-labelledby="shots-title">
      <div class="nz-wrap">
        <header class="nz-section__head">
          <h2 id="shots-title" class="nz-h2">{{ t.workspace.title }}</h2>
          <p class="nz-lead">{{ t.workspace.lead }}</p>
        </header>
        <div class="nz-shots__grid">
          <figure
            v-for="(shot, i) in t.workspace.shots"
            :key="shot.file"
            class="nz-shot"
            :class="{ 'nz-shot--wide': i === 0 }"
          >
            <img
              :src="media(shot.file, t.lang, 1600)"
              :srcset="`${media(shot.file, t.lang, 800)} 800w, ${media(shot.file, t.lang, 1600)} 1600w`"
              :sizes="i === 0 ? '(min-width: 1280px) 1240px, 100vw' : '(min-width: 960px) 600px, 100vw'"
              width="1600"
              height="881"
              :alt="shot.alt"
              loading="lazy"
              decoding="async"
            />
            <figcaption>{{ shot.caption }}</figcaption>
          </figure>
        </div>
      </div>
    </section>

    <section class="nz-integrate nz-section" aria-labelledby="integrate-title">
      <div class="nz-wrap">
        <header class="nz-section__head">
          <h2 id="integrate-title" class="nz-h2">{{ t.integrate.title }}</h2>
          <p class="nz-lead">{{ t.integrate.lead }}</p>
        </header>
        <div class="nz-shores">
          <article class="nz-shore">
            <h3 class="nz-h3">{{ t.integrate.mcp.title }}</h3>
            <p>{{ t.integrate.mcp.text }}</p>
            <pre class="nz-code"><code><span class="nz-code__p">$ </span>{{ t.integrate.mcp.command }}</code></pre>
            <p class="nz-shore__tools"><code>{{ t.integrate.mcp.tools }}</code></p>
            <p class="nz-shore__foot">{{ t.integrate.mcp.foot }}</p>
          </article>
          <article class="nz-shore">
            <h3 class="nz-h3">{{ t.integrate.gherkin.title }}</h3>
            <p>{{ t.integrate.gherkin.text }}</p>
            <pre class="nz-code"><code>{{ t.integrate.gherkin.feature }}</code></pre>
            <pre class="nz-code nz-code--line"><code><span class="nz-code__p">$ </span>{{ t.integrate.gherkin.command }}</code></pre>
            <p class="nz-shore__foot">{{ t.integrate.gherkin.foot }}</p>
          </article>
        </div>
      </div>
    </section>

    <section class="nz-safety nz-section nz-section--deep" aria-labelledby="safety-title">
      <div class="nz-wrap nz-safety__grid">
        <header class="nz-safety__head">
          <h2 id="safety-title" class="nz-h2">{{ t.safety.title }}</h2>
          <p class="nz-lead">{{ t.safety.lead }}</p>
        </header>
        <dl class="nz-safety__list">
          <div v-for="item in t.safety.items" :key="item.title" class="nz-safety__item">
            <dt>{{ item.title }}</dt>
            <dd>{{ item.text }}</dd>
          </div>
        </dl>
      </div>
    </section>

    <section id="download" class="nz-download nz-section" aria-labelledby="download-title">
      <div class="nz-wrap">
        <header class="nz-section__head">
          <h2 id="download-title" class="nz-h2">{{ t.download.title }}</h2>
          <p class="nz-lead">{{ t.download.lead }}</p>
        </header>
        <ul class="nz-platforms">
          <li
            v-for="p in t.download.platforms"
            :key="p.name"
            class="nz-platform"
            :class="`nz-platform--${p.status}`"
          >
            <h3 class="nz-platform__name">{{ p.name }}</h3>
            <span class="nz-badge" :class="`nz-badge--${p.status}`">
              <NzIcon :name="p.status === 'available' ? 'check' : 'clock'" />
              {{ p.badge }}
            </span>
            <p class="nz-platform__text">{{ p.text }}</p>
            <p v-if="p.status === 'available'" class="nz-platform__formats">
              <code>{{ t.download.formats }}</code>
            </p>
          </li>
        </ul>
        <div class="nz-download__actions">
          <a class="nz-button" :href="DOWNLOAD">
            <NzIcon name="download" />
            <span>{{ t.download.primary }}</span>
          </a>
          <a class="nz-button nz-button--quiet" :href="`${REPO}#readme`">
            <span>{{ t.download.secondary }}</span>
            <NzIcon name="arrow" />
          </a>
        </div>
      </div>
    </section>
  </main>
</template>
