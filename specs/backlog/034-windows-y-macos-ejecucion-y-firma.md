# 034 — Windows y macOS: ejecución real, firma, notarización y actualización

> **Estado:** backlog — 2026-12-06 — creada al redefinir la [spec 028](../done/028-windows-y-macos.md) (decisión del usuario, 2026-12-06): la 028 solo compila y empaqueta Windows/macOS en el CI; aquí queda todo lo que necesita máquinas reales, certificados o cuenta de notarización. Conserva los IDs F40, F41 y F46 de la 004. Bloqueada antes de empezar por máquinas Windows 11 x86_64 y macOS Apple Silicon (o runners con escritorio), certificado de firma de Windows y Apple Developer ID. **2026-12-07, decisión del usuario:** la firma de código (D-SIGN, y la firma dentro de F46-W/F46-M) se aplaza y no es necesaria por ahora; lo primero es el motor real (F40/F41), que solo necesita las máquinas.

## Problema

Tras la 028, los paquetes de Windows (`Nautaz-<V>-Setup-x64.exe`, zip) y macOS (`.dmg`) se compilan en el CI, pero el motor devuelve «plataforma no soportada» (gates de `bootstrap.rs`), los artefactos no están firmados y no hay actualización ni prueba en máquina limpia.

## Punto de partida

- **028:** `nautaz.dll` con `RunWinMain`/`RunConsoleMain` que ya guarda el `sandbox_info` del bootstrap (`nautaz_cef::set_sandbox_info`); `nautaz.exe`/`nautaz-cli.exe` = `bootstrap.exe`/`bootstrapc.exe` de CEF con icono y versión; NSIS por usuario + zip; `.app` con framework y helpers firmado *ad hoc*; jobs `windows`/`macos` en `release-linux.yml`. Guía: [`docs/release-windows-macos.md`](../../docs/release-windows-macos.md).
- **Slice X** (transporte compile-only): Named Pipe `\\.\pipe\nautaz-<user>` con DACL del usuario; socket `$TMPDIR/nautaz-<user>/nautaz.sock` en macOS.
- **Núcleo F46** (Linux): manifiesto `nautaz.update/v1` ed25519; layout con symlinks solo Unix.
- **Workflow `platforms`**: crates neutrales en Windows/macOS; nunca ejecutado.

## Alcance / no alcance

**Alcance:** F40 Windows desktop y F41 macOS desktop (bootstrap CEF con sandbox, event loop, input, ventana), quitar los gates de `bootstrap.rs` solo con evidencia, firma de código (Windows) y firma + notarización + *stapling* (macOS), F46 en Windows/macOS sin symlinks, primera ejecución verde de `platforms`, render por plataforma, DLL de reenvío para no duplicar `nautaz.dll`.

**No alcance:** Linux (004), ARM64 de Windows y macOS Intel (posteriores salvo decisión explícita), cambiar la configuración de seguridad global del usuario, `--no-sandbox`.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| F40 | Windows desktop | En Windows 11 x86_64 real: `execute_process`/`initialize` con el `sandbox_info` del bootstrap, `ExitProcess` tras `CefShutdown` (cuelgue del broker, takosumi-mobile PR #35), comprobación de `cef_version_info_t`, input sin foco global, ventana con la marca, `smoke.py` y `e2e_s2.py` en verde por el Named Pipe; gate eliminado solo tras esa evidencia |
| F41 | macOS desktop | En macOS Apple Silicon real: `LibraryLoader` del framework en el host y en los helpers (ejecutable de helper propio con `cef::sandbox::Sandbox`), `NSApplication`/event loop, `smoke.py` y `e2e_s2.py` en verde por el socket de `$TMPDIR`; gate eliminado solo tras esa evidencia |
| F46-W | Actualización e instalador Windows | Instalador firmado con desinstalación limpia; actualización `nautaz.update/v1` verificada, layout sin symlinks y rollback probado en máquina limpia |
| F46-M | Actualización y bundle macOS | `.app` firmado (host, framework, helpers) y notarizado; actualización verificada y rollback probado en máquina limpia |
| D-SIGN | Firma y notarización | `signtool verify` (exe y DLL con el mismo certificado: el bootstrap lo exige), `codesign --verify --deep --strict`, `spctl -a`, notarización y *stapling* registrados; claves fuera del repositorio |
| D-CI | CI de plataformas | `platforms` pasa en `windows-latest` y `macos-latest`; smoke del paquete instalado en los jobs de release o motivo documentado |
| D-RENDER | Render por plataforma | Pipeline CPU BGRA correcto antes de optimizar; texturas compartidas D3D/IOSurface solo con *fences*, *ownership* y cierre validados |
| D-SIZE | Una sola DLL | DLL de reenvío `nautaz-cli.dll` → `nautaz.dll` (o alternativa documentada) probada con el bootstrap real |
| D-STATEKEY | Cifrado de archivos de estado fuera de Linux (añadido desde la [039](../done/039-estado-seguimiento.md), su R4) | `state save {encrypt:true}`, `load` y `keyStatus`/`keyDelete` con el almacén de claves del sistema detrás del trait `StateKeyStore` (`crates/nautaz-import/src/state_key.rs`): Windows (DPAPI o Credential Manager) y macOS (Keychain), con un `keySource` propio en el sobre `nautaz.state/v2`; hoy responden `STATE_KEY_UNAVAILABLE`. E2E de guardar/cargar cifrado, clave ausente y borrado en cada máquina real |

## TDD

1. Layout de instalación F46 sin symlinks (selección `current`/`previous`, rollback) antes del instalador.
2. Rutas por plataforma del perfil, artefactos y socket/pipe (`endpoint.rs`) antes de tocar el bootstrap.

El bootstrap, el sandbox, la ventana y la firma se validan con E2E real en cada plataforma.

## Evidencia esperada

`cargo test --locked`, `smoke.py` y `e2e_s2.py` en cada máquina real con versión del SO; corrida verde de `platforms`; salida de las verificaciones de firma y notarización; instalación/actualización/rollback/desinstalación en máquina limpia; límites por plataforma documentados.

## Riesgos

Hardware y credenciales; sandbox de CEF distinto por sistema; runners sin GPU ni escritorio; coste de firma y notarización; foco y bombeo de CEF integrados con winit/egui en cada plataforma.

> 2026-12-07, F40/F41 empezado en `develop`: `bootstrap.rs` ya no tiene la barrera de Windows/macOS. Windows arranca el mismo motor que Linux (ventana, `serve`, `--service`) desde `nautaz.dll`; macOS carga el framework con `cef::library_loader`, las apps auxiliares inician el sandbox antes, y `NSApplication` recibe en tiempo de ejecución `isHandlingSendEvent`/`setHandlingSendEvent:` y `CrAppControlProtocol` (`crates/nautaz-cef/src/mac.rs`). En macOS solo funciona el modo servicio: la ventana sigue con `UNSUPPORTED_PLATFORM` hasta resolver cómo comparten winit y CEF la `NSApplication`. Resolución de pantalla nativa sin `DISPLAY` (`resolve_native_display_mode`, TDD) y carpetas `%APPDATA%`/`%LOCALAPPDATA%` en Windows. Los jobs `windows`/`macos` del CI ejecutan `examples/smoke.py` contra el paquete. Pendiente: CI en verde, validación del usuario en Windows y Mac reales, quitar «vista previa» de `latest.json`, las notas y la web.
