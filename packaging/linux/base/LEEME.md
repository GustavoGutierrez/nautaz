# Nautaz Browser — paquete base para Linux x86_64

`bin/nautaz` es un único ejecutable y no trae ningún navegador. Sin motor, la ventana,
`nautaz serve`, la CLI, MCP y Gherkin arrancan, pero abrir páginas da `ENGINE_NOT_INSTALLED`.
Chromium es el motor recomendado y se instala aparte, con «Instalar Chromium» en Ajustes ›
«Motores web» o en la terminal.

```bash
sha256sum -c SHA256SUMS                  # integridad de este paquete
bin/nautaz update setup                  # lo instala para tu usuario, sin root
nautaz engines install chromium          # descarga Chromium, tras confirmar el tamaño
nautaz                                   # la ventana; necesita X11 o Wayland
nautaz serve --headless                  # el servicio, sin pantalla
nautaz update install                    # más adelante: actualiza Nautaz y su Chromium
nautaz update rollback                   # vuelve a la versión anterior
nautaz engines remove chromium           # vuelve a quedar sin motor; conserva los perfiles
```

- `update setup` copia esta carpeta a `~/.local/share/nautaz/app` (`--root` la cambia), crea
  `~/.local/bin/nautaz` y la entrada del menú. Si `~/.local/bin` no está en el `PATH`, usa la ruta
  completa. Después puedes borrar la carpeta extraída.
- En un servidor es igual, con el usuario que ejecutará el servicio.
- Nautaz busca versiones nuevas al arrancar y una vez al día, y nunca instala sin tu orden.
  `nautaz update auto-check off` lo apaga.
- Sin red: descarga en otro equipo el descriptor firmado (`.signed.json`), el *runtime* y el
  adaptador, déjalos en una carpeta y usa `nautaz engines install --from <archivo>.signed.json`.
  `--pubkey` solo hace falta si el paquete no lo firmó Nautaz. Sin firma válida no se instala.
- El adaptador debe ser exactamente de la misma versión que Nautaz (`ENGINE_VERSION_MISMATCH`
  nombra las dos versiones); `update install` los actualiza juntos. Si el *runtime* que
  pide ya está instalado, basta con descargar el descriptor y el adaptador; si no, el error
  `ENGINE_RUNTIME_MISSING` dice qué archivo falta.
- Carpeta de motores: `~/.local/share/nautaz/engines` (`NAUTAZ_ENGINES_DIR` la cambia).
- El motor necesita las bibliotecas del sistema de Chromium (NSS, GBM, X11/xcb, ALSA…). La
  comprobación de la instalación nombra la que falte.
- En un servidor sin pantalla no hacen falta bibliotecas gráficas: la ventana las carga al abrirse.
- Licencias y SBOM de lo que contiene este paquete: `share/`. Los del motor van en el suyo.
