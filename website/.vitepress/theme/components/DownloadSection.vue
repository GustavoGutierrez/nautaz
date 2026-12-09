<script setup lang="ts">
/**
 * Download section. The data is the release's latest.json, read at build time
 * (release.data.ts). Every package of every system is in the HTML; the visitor's system only
 * decides which one is shown first as "recommended". That choice is made before the first
 * paint by the inline script in config.ts, which sets data-os/data-arch/data-distro on <html>,
 * and is applied by CSS alone: no layout shift, and without JavaScript or for an unknown
 * system every option is still there.
 */
import { computed, ref } from "vue";
import { type Copy, RELEASES } from "../content";
import { trackDownload } from "../downloads";
import { data as release, type ReleaseFile, type System } from "../release.data";
import NzIcon from "./NzIcon.vue";

const props = defineProps<{ t: Copy }>();
const d = computed(() => props.t.download);

const systems: System[] = ["linux", "windows", "macos"];

const filesOf = (os: System) => release.files.filter((f) => f.os === os);
const present = systems.filter((os) => filesOf(os).length > 0);
const recommendedOf = (os: System) => filesOf(os).find((f) => f.recommended) ?? filesOf(os)[0];
const appImage = release.files.find((f) => f.kind === "appimage");
const isPreview = (os: System) => filesOf(os).some((f) => f.status === "preview");

const published = computed(() =>
  new Intl.DateTimeFormat(props.t.lang === "es" ? "es-ES" : "en-US", {
    dateStyle: "long",
    timeZone: "UTC",
  }).format(new Date(release.published)),
);

/** Decimal megabytes, as file managers show them. */
const megabytes = (bytes: number) => `${Math.round(bytes / 1_000_000)} MB`;

const latestJson = `${RELEASES}/latest/download/latest.json`;

const status = ref("");
const copiedId = ref("");
let timer: ReturnType<typeof setTimeout> | undefined;

async function copySha(file: ReleaseFile, where: string) {
  try {
    await navigator.clipboard.writeText(file.sha256);
    status.value = `${d.value.copied}: ${file.name}`;
    copiedId.value = `${where}-${file.id}`;
  } catch {
    status.value = d.value.copyFailed;
    copiedId.value = "";
  }
  clearTimeout(timer);
  timer = setTimeout(() => (copiedId.value = ""), 2000);
}
</script>

<template>
  <section id="download" class="nz-download nz-section" aria-labelledby="download-title">
    <div class="nz-wrap">
      <header class="nz-section__head">
        <h2 id="download-title" class="nz-h2">{{ d.title }}</h2>
        <p class="nz-lead">{{ d.lead }}</p>
        <p class="nz-dl__meta">
          <span class="nz-dl__version">{{ d.version }} {{ release.version }}</span>
          <span>
            {{ d.published }} <time :datetime="release.published">{{ published }}</time>
          </span>
          <a :href="release.notes.release" target="_blank" rel="noopener noreferrer">
            {{ d.notes }}
            <NzIcon name="arrow" />
          </a>
        </p>
      </header>

      <div class="nz-dl__picks">
        <article
          v-for="os in present"
          :key="os"
          class="nz-dl__pick"
          :class="[`nz-dl__pick--${os}`, { 'nz-dl__pick--preview': isPreview(os) }]"
          :aria-labelledby="`dl-pick-${os}`"
        >
          <div class="nz-dl__pick-head">
            <p class="nz-dl__eyebrow">{{ d.recommended }}</p>
            <h3 :id="`dl-pick-${os}`" class="nz-dl__pick-name">{{ d.systems[os].name }}</h3>
            <span v-if="isPreview(os)" class="nz-badge nz-badge--preview">
              <NzIcon name="alert" />
              {{ d.preview }}
            </span>
            <p class="nz-dl__warn">{{ isPreview(os) ? d.previewText : d.systems[os].text }}</p>
          </div>
          <div class="nz-dl__pick-body">
            <div
              v-for="file in os === 'linux' && appImage ? [recommendedOf(os)!, appImage] : [recommendedOf(os)!]"
              :key="file.id"
              class="nz-dl__choice"
              :class="`nz-dl__choice--${file.kind === 'tar.gz' ? 'tar' : file.kind}`"
            >
              <a
                class="nz-button nz-dl__primary"
                :class="{ 'nz-dl__primary--preview': file.status === 'preview' }"
                :href="file.url"
                @click="trackDownload(file, release.version, 'primary')"
              >
                <NzIcon name="download" />
                <span>{{ d.kinds[file.kind].button }}</span>
                <span class="nz-dl__primary-size">{{ megabytes(file.size) }}</span>
              </a>
              <p class="nz-dl__kind-text">{{ d.kinds[file.kind].text }} · <code>{{ file.name }}</code></p>
              <div class="nz-dl__sum">
                <span class="nz-dl__sum-label">{{ d.sha }}</span>
                <code class="nz-dl__sum-value">{{ file.sha256.slice(0, 32) }}<wbr />{{ file.sha256.slice(32) }}</code>
                <button
                  type="button"
                  class="nz-dl__copy"
                  :aria-label="`${d.copy}: ${file.name}`"
                  @click="copySha(file, 'pick')"
                >
                  <NzIcon :name="copiedId === `pick-${file.id}` ? 'check' : 'copy'" />
                </button>
              </div>
            </div>
            <p v-if="os === 'linux'" class="nz-dl__note nz-dl__note--linux-other">{{ d.linuxOther }}</p>
            <p v-if="os === 'linux'" class="nz-dl__note nz-dl__note--linux-arm">
              <NzIcon name="alert" />{{ d.linuxArm }}
            </p>
            <p v-if="os === 'macos'" class="nz-dl__note nz-dl__note--mac">
              <span class="nz-dl__note-arm">{{ d.macArm }}</span>
              <span class="nz-dl__note-intel"><NzIcon name="alert" />{{ d.macIntel }}</span>
            </p>
          </div>
        </article>
      </div>

      <h3 class="nz-dl__all-title">{{ d.allTitle }}</h3>
      <ul class="nz-dl__systems">
        <li
          v-for="os in present"
          :key="os"
          class="nz-dl__system"
          :class="[`nz-dl__system--${os}`, { 'nz-dl__system--preview': isPreview(os) }]"
        >
          <div class="nz-dl__system-head">
            <h4 class="nz-dl__system-name">{{ d.systems[os].name }}</h4>
            <span class="nz-dl__yours">{{ d.yourSystem }}</span>
          </div>
          <span v-if="isPreview(os)" class="nz-badge nz-badge--preview">
            <NzIcon name="alert" />
            {{ d.preview }}
          </span>
          <span v-else class="nz-badge nz-badge--available">
            <NzIcon name="check" />
            {{ d.stable }}
          </span>
          <p class="nz-dl__system-text">{{ d.systems[os].text }}</p>
          <ul class="nz-dl__files">
            <li v-for="file in filesOf(os)" :key="file.id" class="nz-dl__file">
              <a class="nz-dl__file-link" :href="file.url" @click="trackDownload(file, release.version, 'file_list')">
                <span class="nz-dl__file-text">
                  <strong>{{ d.kinds[file.kind].label }}</strong>
                  <span>{{ d.kinds[file.kind].text }}</span>
                </span>
                <span class="nz-dl__file-size">{{ megabytes(file.size) }}</span>
                <NzIcon name="download" />
                <span class="nz-visually-hidden">{{ d.get }} {{ file.name }}</span>
              </a>
              <div class="nz-dl__sum nz-dl__sum--small">
                <span class="nz-dl__sum-label">{{ d.sha }}</span>
                <code class="nz-dl__sum-value">{{ file.sha256.slice(0, 32) }}<wbr />{{ file.sha256.slice(32) }}</code>
                <button
                  type="button"
                  class="nz-dl__copy"
                  :aria-label="`${d.copy}: ${file.name}`"
                  @click="copySha(file, 'all')"
                >
                  <NzIcon :name="copiedId === `all-${file.id}` ? 'check' : 'copy'" />
                </button>
              </div>
            </li>
          </ul>
        </li>
      </ul>

      <p class="nz-dl__foot">
        <span>{{ d.verify }}</span>
        <a :href="release.notes.release" target="_blank" rel="noopener noreferrer">{{ d.notes }}</a>
        <a :href="latestJson" target="_blank" rel="noopener noreferrer">{{ d.index }}</a>
        <a :href="RELEASES" target="_blank" rel="noopener noreferrer">{{ d.allReleases }}</a>
      </p>
      <p class="nz-visually-hidden" role="status" aria-live="polite">{{ status }}</p>
    </div>
  </section>
</template>
