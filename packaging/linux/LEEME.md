# Nautaz Browser — bundle Linux

Bundle autocontenido: binario `nautaz`, runtime CEF/Chromium incluido (no se descarga ningún
navegador), licencias y SBOM. Guía completa: `docs/release-linux.md` en el repositorio.

```bash
tar -xzf nautaz-<versión>-linux-x86_64.tar.gz
cd nautaz-<versión>-linux-x86_64
sha256sum -c SHA256SUMS                     # integridad de cada fichero
bin/nautaz-healthcheck                      # daemon headless + captura; exit 0 = OK
bin/nautaz                                  # ventana Nautaz (si el bundle trae `desktop`)
bin/nautaz serve --headless --socket "$XDG_RUNTIME_DIR/nautaz/nautaz.sock" &
bin/nautaz cli capabilities --socket "$XDG_RUNTIME_DIR/nautaz/nautaz.sock"
```

- Para que se actualice: `bin/nautaz update setup` lo instala para tu usuario, sin root; después,
  `nautaz update install` o el aviso de la ventana. Nada se instala sin tu orden.
- Artefactos por defecto en `~/.local/share/nautaz/artifacts` (`NAUTAZ_ARTIFACTS` lo cambia).
- Ejecutar siempre como usuario normal. Nautaz nunca pasa `--no-sandbox`.
- Sandbox: con user namespaces sin privilegios (por defecto en Ubuntu 22.04) no hace falta nada.
  Si el sistema los desactiva (`kernel.unprivileged_userns_clone=0`, o Ubuntu 24.04 con la
  restricción de AppArmor para binarios no confinados), un administrador puede instalar el
  helper setuid con `sudo ./install-sandbox.sh`. El paquete `.deb` trae un perfil de AppArmor para
  ese caso y no lleva Chromium dentro: se instala aparte.
- Dependencias del sistema: las que necesita Chromium (NSS, ATK, GBM, X11/xcb,
  cups, asound, pango, cairo, dbus, udev, xkbcommon); en headless no se abre ninguna
  conexión X11/Wayland, pero `libcef.so` las enlaza.
- Contenido: `bin/` (lanzador y health check), `lib/nautaz/` (binario y runtime CEF),
  `share/doc/nautaz/` (avisos y licencias, `CREDITS.html` de Chromium), `share/nautaz/`
  (SBOM CycloneDX y metadatos del archivo CEF), `BUNDLE-MANIFEST.json` y `SHA256SUMS`.
