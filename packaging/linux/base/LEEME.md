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
nautaz update install                    # más adelante: actualiza Nautaz y sus motores
nautaz update rollback                   # vuelve a la versión anterior
nautaz engines remove chromium           # vuelve a quedar sin motor; conserva los perfiles
nautaz engines install firefox           # opcional: el navegador Firefox, para pruebas sin ventana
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
- Firefox se descarga de Mozilla, sin modificar. Admite menos órdenes que Chromium y no recibe
  datos sensibles; se pide con `--engine firefox` o al abrir un espacio. Firefox is a trademark of
  the Mozilla Foundation in the U.S. and other countries; Nautaz is not affiliated with Mozilla.
- Carpeta de motores: `~/.local/share/nautaz/engines` (`NAUTAZ_ENGINES_DIR` la cambia).
- El motor necesita bibliotecas del sistema que esta copia no puede instalar: NSS, GBM, X11/xcb,
  ALSA, CUPS… para Chromium y GTK 3 para Firefox. La comprobación de la instalación nombra las que
  falten. El paquete `.deb` las recomienda y `apt` las instala con él.
- **Ubuntu 24.04 o posterior: usa el paquete `.deb`.** Ese sistema no deja que un programa de una
  carpeta de usuario aísle las páginas. Aquí Chromium no se instala ni se abre
  (`ENGINE_SANDBOX_UNAVAILABLE`), porque Nautaz nunca lo ejecuta sin aislamiento, y Firefox
  funciona con menos aislamiento, tras avisarte. El `.deb` trae un perfil de AppArmor que lo
  permite solo a Nautaz y a lo que Nautaz abre. En Ubuntu 22.04 y anteriores no hace falta nada.
- En un servidor sin pantalla no hacen falta bibliotecas gráficas: la ventana las carga al abrirse.
- Licencias y SBOM de lo que contiene este paquete: `share/`. Los del motor van en el suyo.
