<script setup lang="ts">
import { nextTick, ref } from "vue";
import { type Copy, VIDEO_ID } from "../content";
import NzIcon from "./NzIcon.vue";

const props = defineProps<{ t: Copy }>();

/**
 * Lightweight YouTube facade: a self-hosted poster and a real button. The privacy-enhanced
 * iframe (youtube-nocookie.com) loads only after the visitor asks for the video, so the page
 * makes no third-party request on load. The frame reserves 16:9 up front: no layout shift.
 */
const start = ref<number | null>(null);
const frame = ref<HTMLIFrameElement | null>(null);

function play(at = 0) {
  start.value = at;
  nextTick(() => frame.value?.focus());
}

function src(at: number) {
  const params = new URLSearchParams({ autoplay: "1", rel: "0", start: String(at) });
  params.set("hl", props.t.lang);
  return `https://www.youtube-nocookie.com/embed/${VIDEO_ID}?${params}`;
}

function stamp(seconds: number) {
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}
</script>

<template>
  <section id="demo" class="nz-demo nz-section" aria-labelledby="demo-title">
    <div class="nz-wrap nz-demo__grid">
      <div class="nz-demo__text">
        <h2 id="demo-title" class="nz-h2">{{ t.demo.title }}</h2>
        <p class="nz-lead">{{ t.demo.text }}</p>
        <h3 class="nz-demo__chapters-title">{{ t.demo.chaptersTitle }}</h3>
        <ol class="nz-demo__chapters">
          <li v-for="c in t.demo.chapters" :key="c.t">
            <button type="button" class="nz-demo__chapter" @click="play(c.t)">
              <span class="nz-demo__time">{{ stamp(c.t) }}</span>
              <span>{{ c.label }}</span>
            </button>
          </li>
        </ol>
      </div>
      <div class="nz-demo__media">
        <div class="nz-video">
          <iframe
            v-if="start !== null"
            ref="frame"
            class="nz-video__frame"
            :src="src(start)"
            :title="t.demo.iframeTitle"
            allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share"
            referrerpolicy="strict-origin-when-cross-origin"
            allowfullscreen
          />
          <button v-else type="button" class="nz-video__facade" @click="play(0)">
            <img
              class="nz-video__poster"
              src="/media/demo-poster.webp"
              srcset="/media/demo-poster-560.webp 560w, /media/demo-poster.webp 1120w"
              sizes="(max-width: 60rem) 92vw, 46rem"
              width="1120"
              height="720"
              alt=""
              loading="lazy"
              decoding="async"
            />
            <span class="nz-video__play">
              <NzIcon name="play" />
            </span>
            <span class="nz-sr">{{ t.demo.play }}</span>
          </button>
        </div>
        <p class="nz-video__meta">
          <span>{{ t.demo.meta }}</span>
          <a :href="`https://www.youtube.com/watch?v=${VIDEO_ID}`" target="_blank" rel="noopener noreferrer">{{ t.demo.watch }}</a>
        </p>
      </div>
    </div>
  </section>
</template>
