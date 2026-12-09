import { ref } from "vue";

/**
 * Consent for Google Analytics through Google Tag Manager (privacy policy, section 6.5).
 *
 * Nothing from Google is in the static HTML: the loader below is injected at runtime, and only
 * when the visitor accepted on the banner (ConsentBanner.vue). Without JavaScript, or until a
 * choice is made, or after "Reject", nothing loads. The choice lives in localStorage under
 * `nz-consent` as JSON { choice, version, date }; a new CONSENT_VERSION asks again.
 */

export const GTM_ID = "GTM-M63636HX";
const KEY = "nz-consent";
/** Bump when what the banner asks for changes (new provider or purpose): everyone is asked again. */
export const CONSENT_VERSION = 1;

export type Choice = "granted" | "denied";

/** Whether the banner is shown (no stored choice, or reopened from "Cookie preferences"). */
export const bannerOpen = ref(false);

/** Set by openPreferences(): the reopened banner moves focus into itself (never on page load). */
export const focusBanner = ref(false);

let loaded = false;

/** "Cookie preferences" in the footer: show the banner again and focus it. */
export function openPreferences() {
  focusBanner.value = true;
  bannerOpen.value = true;
}

export function storedChoice(): Choice | null {
  try {
    const raw = localStorage.getItem(KEY);
    if (!raw) return null;
    const value = JSON.parse(raw) as { choice?: string; version?: number };
    if (value.version !== CONSENT_VERSION) return null;
    return value.choice === "granted" || value.choice === "denied" ? value.choice : null;
  } catch {
    return null;
  }
}

function store(choice: Choice) {
  try {
    localStorage.setItem(KEY, JSON.stringify({ choice, version: CONSENT_VERSION, date: new Date().toISOString() }));
  } catch {
    // Storage blocked: the choice lasts for this page only.
  }
}

/** The loader the site owner provided, injected once per page load. */
export function loadTagManager() {
  if (loaded || typeof document === "undefined") return;
  loaded = true;
  const loader = document.createElement("script");
  loader.async = true;
  loader.src = `https://www.googletagmanager.com/gtm.js?id=${GTM_ID}`;
  const init = document.createElement("script");
  // The owner's loader, plus the `gtm.js` event of Google's standard container snippet: GTM's
  // "All Pages" / "Initialization" triggers fire on that event.
  init.textContent =
    "window.dataLayer = window.dataLayer || [];\nfunction gtag(){dataLayer.push(arguments);}\ngtag('js', new Date());\n" +
    "dataLayer.push({'gtm.start': new Date().getTime(), event: 'gtm.js'});";
  document.head.append(init, loader);
}

/** First-party Google Analytics cookies (_ga, _ga_<id>) on this host and its parent domain. */
function clearAnalyticsCookies() {
  const host = location.hostname;
  const domains = ["", host, `.${host}`, `.${host.split(".").slice(-2).join(".")}`];
  for (const cookie of document.cookie.split(";")) {
    const name = cookie.split("=")[0].trim();
    if (!/^_ga(_|$)/.test(name)) continue;
    for (const domain of domains) {
      document.cookie = `${name}=; Max-Age=0; path=/${domain ? `; domain=${domain}` : ""}`;
    }
  }
}

export function choose(choice: Choice) {
  store(choice);
  bannerOpen.value = false;
  if (choice === "granted") {
    loadTagManager();
    return;
  }
  clearAnalyticsCookies();
  // The tag already running in this page cannot be unloaded: reload so nothing keeps measuring.
  if (loaded) location.reload();
}

/** On every page load: apply a stored "granted", or ask when there is no choice yet. */
export function initConsent() {
  const choice = storedChoice();
  if (choice === "granted") loadTagManager();
  else if (choice === null) bannerOpen.value = true;
}
