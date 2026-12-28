/**
 * The download data of the latest release, read once when the site is built (static output:
 * no request at visit time). Source: the `latest.json` asset of the newest GitHub release
 * (scripts/release_manifest.py, schema nautaz.latest/v1). A browser cannot fetch it at visit
 * time: github.com answers the asset URL with a redirect that carries no CORS header.
 *
 * Without network, while the repository is private, or for a release that predates latest.json,
 * the pinned copy in website/data/latest.fallback.json is used, so a build never fails for it.
 * The light package is not in that index. It is read from the signed manifest this site serves
 * (website/public/latest.json), and only when both are of the same version.
 *
 * Refresh that copy after each release:
 *   python3 scripts/release_manifest.py github --tag vX.Y.Z --notes-ref main \
 *     --repo GustavoGutierrez/nautaz --out website/data/latest.fallback.json
 */
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineLoader } from "vitepress";

const LATEST_URL =
  "https://github.com/GustavoGutierrez/nautaz/releases/latest/download/latest.json";

const SIGNED = fileURLToPath(new URL("../../public/latest.json", import.meta.url));

const FALLBACK = fileURLToPath(new URL("../../data/latest.fallback.json", import.meta.url));

export type System = "linux" | "windows" | "macos";

export interface ReleaseFile {
  id: string;
  os: System;
  arch: string;
  kind: "deb" | "appimage" | "tar.gz" | "base" | "setup" | "zip" | "dmg";
  name: string;
  url: string;
  size: number;
  sha256: string;
  recommended: boolean;
  status: "stable" | "preview";
}

export interface Release {
  version: string;
  tag: string;
  published: string;
  notes: { release: string; en: string; es: string };
  files: ReleaseFile[];
  /** Where the data came from, for the build log. */
  source: "latest.json" | "fallback";
}

interface Manifest extends Omit<Release, "source"> {
  schema: string;
}

function usable(manifest: Manifest): boolean {
  return (
    manifest.schema === "nautaz.latest/v1" &&
    /^\d+\.\d+\.\d+/.test(manifest.version) &&
    Array.isArray(manifest.files) &&
    manifest.files.some((f) => f.os === "linux") &&
    manifest.files.every(
      (f) => f.url.startsWith("https://") && /^[0-9a-f]{64}$/.test(f.sha256) && f.size > 0,
    )
  );
}

/** The light package, or nothing: a missing one never breaks the build. */
function lightPackage(version: string): ReleaseFile[] {
  try {
    const envelope = JSON.parse(readFileSync(SIGNED, "utf8")) as { payload: string };
    const signed = JSON.parse(Buffer.from(envelope.payload, "base64").toString("utf8")) as {
      version: string;
      files: Pick<ReleaseFile, "id" | "name" | "url" | "size" | "sha256">[];
    };
    const file = signed.files.find((f) => f.id === "linux-base-x86_64");
    if (signed.version !== version || !file) throw new Error(`no light package of ${version}`);
    const { id, name, url, size, sha256 } = file;
    return [{ id, os: "linux", arch: "x86_64", kind: "base", name, url, size, sha256, recommended: false, status: "stable" }];
  } catch (error) {
    console.warn(`[release] light package not listed: ${(error as Error).message}`);
    return [];
  }
}

function pick(manifest: Manifest, source: Release["source"]): Release {
  const { version, tag, published, notes } = manifest;
  const files = manifest.files.some((f) => f.kind === "base")
    ? manifest.files
    : [...manifest.files, ...lightPackage(version)];
  return { version, tag, published, notes, files, source };
}

declare const data: Release;
export { data };

export default defineLoader({
  watch: [FALLBACK, SIGNED],
  async load(): Promise<Release> {
    const fallback = JSON.parse(readFileSync(FALLBACK, "utf8")) as Manifest;
    if (process.env.NAUTAZ_OFFLINE === "1") return pick(fallback, "fallback");
    try {
      const response = await fetch(LATEST_URL, {
        headers: { "User-Agent": "nautaz-website-build" },
        signal: AbortSignal.timeout(10_000),
      });
      if (!response.ok) throw new Error(`GitHub answered ${response.status}`);
      const live = (await response.json()) as Manifest;
      if (!usable(live)) throw new Error("latest.json is not nautaz.latest/v1");
      // Never step back to an older version than the pinned copy.
      const newer = live.version.localeCompare(fallback.version, "en", { numeric: true }) >= 0;
      return newer ? pick(live, "latest.json") : pick(fallback, "fallback");
    } catch (error) {
      console.warn(`[release] using website/data/latest.fallback.json: ${(error as Error).message}`);
      return pick(fallback, "fallback");
    }
  },
});
