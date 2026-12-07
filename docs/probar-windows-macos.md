# Probar Nautaz en Windows y macOS

Guía de validación manual de la spec 034 (motor real en Windows y macOS). El CI ya ejecuta
`examples/smoke.py` contra el paquete de cada sistema (Chromium real en `--service`: navegar,
escribir, hacer clic, captura fresca y efecto confirmado por la página); esta guía cubre lo que el
CI no ve: la ventana, el uso con un agente y equipos reales.

Estado desde la 0.5.0:

| Sistema | Ventana | `serve` / `--service` | Firma |
| --- | --- | --- | --- |
| Windows x86_64 | Sí (`nautaz.exe`), sin verificar en CI | Sí, verificado en CI | Sin firmar |
| macOS Apple Silicon | No: `UNSUPPORTED_PLATFORM` | Sí, verificado en CI | Ad hoc, sin notarizar |

Si algo falla, repetir el comando con `NAUTAZ_LOG=info` y guardar la salida de la terminal
(stderr lleva los registros; stdout solo JSON).

## Windows x86_64

### Instalar

1. Descargar `Nautaz-<V>-Setup-x64.exe` del release.
2. SmartScreen avisa porque no está firmado: «Más información» → «Ejecutar de todas formas».
3. Se instala por usuario, sin administrador, en `%LOCALAPPDATA%\Programs\Nautaz`, con acceso
   «Nautaz Browser» en el menú Inicio. El zip portátil es la misma carpeta sin instalador.

### Comprobar

1. **Ventana.** Abrir «Nautaz Browser» desde el menú Inicio. Debe abrir la ventana de Nautaz con
   la marca aplicada (barra Abisal, Manrope, icono Paso). Revisar tema claro/oscuro en Preferencias.
2. **Control de la ventana por el socket.** Con la ventana abierta, en PowerShell:

   ```powershell
   $nz = "$env:LOCALAPPDATA\Programs\Nautaz\nautaz-cli.exe"
   & $nz cli capabilities
   & $nz cli space.create '{\"viewport\":{\"width\":1024,\"height\":700}}'
   & $nz cli navigate '{\"space\":\"<ID>\",\"url\":\"https://example.com\"}'
   & $nz cli screenshot '{\"space\":\"<ID>\"}'
   ```

   `capabilities` debe decir `browserAvailable:true`; el espacio debe aparecer en la ventana y la
   respuesta de `screenshot` da en `path` el PNG (bajo `%LOCALAPPDATA%\nautaz\artifacts`).
3. **Servicio sin ventana.** Cerrar la ventana y en una terminal `& $nz serve`; en otra, los mismos
   comandos `cli` del paso 2. `& $nz cli shutdown` lo cierra.
4. **Escritura.** `& $nz cli click '{\"space\":\"<ID>\",\"x\":100,\"y\":100}'` sobre un campo y
   `& $nz cli type '{\"space\":\"<ID>\",\"text\":\"hola ñandú\"}'`; el texto (con acentos) debe
   verse en la página.
5. **MCP.** Configurar un agente con `nautaz-cli.exe mcp` y pedirle que abra una página.
6. **Desinstalar.** Desde «Aplicaciones instaladas» o `Uninstall.exe`: no debe quedar la carpeta.

Preferencias en `%APPDATA%\nautaz`; artefactos en `%LOCALAPPDATA%\nautaz\artifacts`; socket en
`\\.\pipe\nautaz-<usuario>`.

## macOS Apple Silicon

### Instalar

1. Descargar `Nautaz-<V>-macos-arm64.dmg`, abrirlo y arrastrar `Nautaz.app` a Aplicaciones.
2. Quitar la cuarentena (no está notarizado):

   ```bash
   xattr -dr com.apple.quarantine /Applications/Nautaz.app
   ```

### Comprobar

1. **Servicio.** En una terminal:

   ```bash
   NZ=/Applications/Nautaz.app/Contents/MacOS/Nautaz
   NAUTAZ_LOG=info "$NZ" serve
   ```

2. En otra terminal:

   ```bash
   NZ=/Applications/Nautaz.app/Contents/MacOS/Nautaz
   "$NZ" cli capabilities
   "$NZ" cli space.create '{"viewport":{"width":1024,"height":700}}'
   "$NZ" cli navigate '{"space":"<ID>","url":"https://example.com"}'
   "$NZ" cli screenshot '{"space":"<ID>"}'
   "$NZ" cli shutdown
   ```

   `screenshot` devuelve en `path` el PNG (bajo `~/.local/share/nautaz/artifacts`). Revisar en el Monitor de
   Actividad que los procesos «Nautaz Helper» terminan tras `shutdown`.
3. **Escritura.** `click` sobre un campo y `type` con acentos, como en Windows.
4. **MCP.** Configurar un agente con `"$NZ" mcp` con `serve` en marcha.
5. **Ventana.** Abrir `Nautaz.app` desde Aplicaciones todavía no muestra la ventana: el proceso
   termina con `UNSUPPORTED_PLATFORM` (pendiente en la spec 034: winit y CEF deben compartir la
   `NSApplication`).

## Qué reportar

- Sistema y versión (`winver` / `sw_vers`), versión de Nautaz (`cli capabilities`).
- El paso que falló, el comando exacto y la salida con `NAUTAZ_LOG=info`.
- Para la ventana, una captura de pantalla.
