# Attribution

Nautaz Browser is proprietary software by Ing. Gustavo Gutiérrez (`LICENSE`). This is the base
package: one executable, with no browser engine inside. It is built on open-source work that
stays under its own licenses:

- **Rust crates**: `THIRD_PARTY_LICENSES.md` lists every crate of this executable with its
  license text; `share/nautaz/sbom.cdx.json` is the same inventory as a CycloneDX SBOM.
- **Manrope**, by The Manrope Project Authors, SIL Open Font License 1.1 (`OFL-Manrope.txt`),
  used in the window and embedded in the HTML reports.
- **egui**'s default fonts, a fallback in the window: their licenses are in the report above.
- The marks of the coding agents (Claude, Codex, Cursor, MCP) shown in the window belong to
  their owners and only identify the connected client.
- **Canopy Ruler** and **SQLite**: `THIRD_PARTY_NOTICES.md`.

The notices of a browser engine come with its own package.
