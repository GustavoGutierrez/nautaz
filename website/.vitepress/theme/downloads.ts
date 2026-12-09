import { storedChoice } from "./consent";
import type { ReleaseFile } from "./release.data";

/**
 * Download events for Google Analytics 4 through Google Tag Manager. The container
 * (website/analytics/gtm-download-tracking.json) turns `nautaz_download` into a GA4
 * `file_download` event. Nothing is pushed unless the visitor accepted analytics (consent.ts).
 */

export type LinkLocation = "primary" | "file_list";

export interface DownloadEvent {
  event: "nautaz_download";
  download_os: ReleaseFile["os"];
  download_kind: ReleaseFile["kind"];
  download_version: string;
  download_file: string;
  download_status: ReleaseFile["status"];
  link_location: LinkLocation;
}

/** Pure mapping from a release file to the dataLayer object. */
export function downloadEvent(file: ReleaseFile, version: string, location: LinkLocation): DownloadEvent {
  const last = file.url.split(/[?#]/)[0].split("/").pop() ?? "";
  return {
    event: "nautaz_download",
    download_os: file.os,
    download_kind: file.kind,
    download_version: version,
    download_file: decodeURIComponent(last),
    download_status: file.status,
    link_location: location,
  };
}

/**
 * Click handler of a download link: one synchronous push, only with consent. It never calls
 * preventDefault, so the link opens the GitHub asset as usual.
 */
export function trackDownload(file: ReleaseFile, version: string, location: LinkLocation) {
  if (storedChoice() !== "granted") return;
  const w = window as unknown as { dataLayer?: unknown[] };
  w.dataLayer = w.dataLayer || [];
  w.dataLayer.push(downloadEvent(file, version, location));
}
