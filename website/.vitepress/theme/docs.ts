/** Documentation pages live under docs/ (English) and es/docs/ (Spanish). */
export function isDocs(relativePath: string): boolean {
  return relativePath.startsWith("docs/") || relativePath.startsWith("es/docs/");
}
