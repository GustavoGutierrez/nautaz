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
   la marca aplicada (barra Abisal, Manrope, icono Paso). Revisar tema claro/oscuro en Ajustes.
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

Ajustes en `%APPDATA%\nautaz`; artefactos en `%LOCALAPPDATA%\nautaz\artifacts`; socket en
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

## Spec 042-C: importar una sesión y perfiles de QA

Importar desde un navegador instalado está verificado solo en Linux. En Windows y macOS los
lectores existen pero `cookies import` responde `COOKIE_UNSUPPORTED_PLATFORM`
(`reason:"unverified-platform"`, `alternative:"qa-profile"`) hasta que esta prueba pase. Para
hacerla, arrancar Nautaz con `NAUTAZ_COOKIE_IMPORT_PREVIEW=1` (vista previa, `importVerified:false`).
Usar **siempre un perfil desechable** del navegador, nunca el habitual.

### Preparar una SPA ficticia y un perfil desechable

1. Guardar como `spa.html` en una carpeta vacía:

   ```html
   <!doctype html><title>SPA ficticia</title>
   <p id="who"></p><button id="in">Entrar</button><button id="out">Salir</button>
   <script>
   const show = () => who.textContent = document.cookie.includes("demo_session=")
     ? "Sesión de " + localStorage.getItem("demo_user") : "Sin sesión";
   document.getElementById("in").onclick = () => {
     document.cookie = "demo_session=ficticia; Max-Age=2592000; Path=/";
     localStorage.setItem("demo_user", "ana"); show(); };
   document.getElementById("out").onclick = () => {
     document.cookie = "demo_session=; Max-Age=0; Path=/"; localStorage.clear(); show(); };
   show();
   </script>
   ```

2. Servirla: `python -m http.server 8765` (Windows) o `python3 -m http.server 8765` (macOS) en esa
   carpeta.
3. Abrir el navegador con un perfil nuevo y entrar en la SPA (`*.localhost` va a 127.0.0.1):

   ```powershell
   # Windows (Chrome; Edge: "C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe")
   & "C:\Program Files\Google\Chrome\Application\chrome.exe" --user-data-dir="$env:TEMP\nz-042c" http://app.localhost:8765/spa.html
   ```

   ```bash
   # macOS (Edge: "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge")
   "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" --user-data-dir=/tmp/nz-042c http://app.localhost:8765/spa.html
   ```

   Pulsar «Entrar»: la página dice «Sesión de ana». **Cerrar el navegador** (en Windows Chrome
   bloquea el archivo de cookies mientras está abierto).

### Importar

1. Sin la variable, comprobar que no se ofrece: `cli capabilities` → `cookies.import:false` y
   `cookies.importAvailability.reason:"unverified-platform"`. En Windows, la sección «Sesión del
   navegador» del menú «…» de un panel explica el motivo y ofrece «Abrir Perfiles de QA».
2. Arrancar con la vista previa (`$env:NAUTAZ_COOKIE_IMPORT_PREVIEW="1"` en PowerShell,
   `NAUTAZ_COOKIE_IMPORT_PREVIEW=1 "$NZ" serve` en macOS). `capabilities` → `cookies.import:true`,
   `importVerified:false`.
3. `cli cookies '{"action":"sources"}'` (escapar comillas en PowerShell como arriba): lista los
   navegadores instalados con sus perfiles.
4. Importar en un espacio nuevo:

   ```text
   cli space.create '{"viewport":{"width":1024,"height":700}}'
   cli cookies '{"action":"import","space":"<ID>","from":{"userDataDir":"<carpeta del perfil desechable>","profile":"Default"},"domains":["app.localhost"],"include":["cookies","localStorage"]}'
   cli navigate '{"space":"<ID>","url":"http://app.localhost:8765/spa.html"}'
   cli text '{"space":"<ID>"}'
   ```

   En macOS aparece el diálogo del Llavero («… quiere usar … Chrome Safe Storage»): «Permitir».
5. **Esperado:** `imported` ≥ 1 y `skipped` sin `decryptFailed`; la página dice «Sesión de ana».
   Chrome en Windows puede guardar las cookies como `v20` (cifrado ligado a la app): Nautaz no las
   abre, las cuenta en `skipped.appBound` y no importa nada. Es lo esperado; probar entonces con
   Edge.
6. **Quitar la sesión:** `cli cookies '{"action":"clear","space":"<ID>","session":"<status.cookieSessions[].id>"}'`
   y recargar: «Sin sesión». Abrir el navegador con el mismo `--user-data-dir`: sigue «Sesión de
   ana» (el origen no cambia).

### Perfil de QA (inicio manual y reapertura)

1. `cli profiles '{"action":"create","name":"qa-demo"}'` y
   `cli space.create '{"profile":"qa-demo"}'`; navegar a la SPA y pulsar «Entrar» (en Windows con
   «Control manual» del menú «…»; en macOS `cli click` sobre el botón).
2. `cli space.close '{"space":"<ID>"}'`, `cli shutdown` y volver a arrancar.
3. `cli space.create '{"profile":"qa-demo"}'` y navegar: **esperado** «Sesión de ana». La carpeta
   está en `%LOCALAPPDATA%\nautaz\qa-profiles\qa-demo` (Windows) o
   `~/.local/share/nautaz/qa-profiles/qa-demo` (macOS).
4. `cli profiles '{"action":"delete","name":"qa-demo","confirm":true}'`.

### Qué registrar

- Sistema y versión, versión de Nautaz, navegador y versión (`chrome://version`, `edge://version`).
- Alcance efectivo de cada importación: `imported`, `skipped` (sobre todo `appBound` y
  `decryptFailed`), `schemes`, `resolvedFrom`, `localStorage` y si apareció el diálogo del Llavero.
- Si la SPA mostró la sesión tras importar, tras `clear` y en el navegador de origen; y la
  reapertura del perfil de QA.
- Con el resultado, la plataforma pasa a verificada en `crates/nautaz-import/src/lib.rs`
  (`PLATFORMS`) o se abre un defecto.

## Qué reportar

- Sistema y versión (`winver` / `sw_vers`), versión de Nautaz (`cli capabilities`).
- El paso que falló, el comando exacto y la salida con `NAUTAZ_LOG=info`.
- Para la ventana, una captura de pantalla.
