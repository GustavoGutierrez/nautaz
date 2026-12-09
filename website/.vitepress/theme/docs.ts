/** Documentation pages live under docs/ (English) and es/docs/ (Spanish). */
export function isDocs(relativePath: string): boolean {
  return relativePath.startsWith("docs/") || relativePath.startsWith("es/docs/");
}

/** Legal pages: privacy.md and terms.md, at the root (English) and under es/ (Spanish). */
export const LEGAL_PAGES = ["privacy.md", "terms.md"];

export function isLegal(relativePath: string): boolean {
  return LEGAL_PAGES.includes(relativePath.replace(/^es\//, ""));
}

/** Pages rendered with the documentation layout (outline, docs styles): docs and legal pages. */
export function usesDocsLayout(relativePath: string): boolean {
  return isDocs(relativePath) || isLegal(relativePath);
}
