# Release Windows y macOS: build y paquetes (spec 028)

Guía operativa de la [spec 028](../specs/done/028-windows-y-macos.md): Nautaz **compila y se empaqueta** para Windows x86_64 (MSVC) y macOS Apple Silicon en el workflow de release. Es documentación, no spec. La ejecución real, la firma y la notarización están en la [spec 034](../specs/backlog/034-windows-y-macos-ejecucion-y-firma.md); el flujo de ramas, versiones y el release Linux, en [`release-linux.md`](release-linux.md).

> **Estado (0.5.0, spec 034):** sin firmar. Windows ejecuta el motor completo (ventana, `serve`, `--service`); macOS lo ejecuta como servicio y la ventana responde `UNSUPPORTED_PLATFORM`. Los jobs `windows` y `macos` ejecutan `examples/smoke.py` contra el paquete; prueba manual en [`probar-windows-macos.md`](probar-windows-macos.md).

## Resumen

| Pieza | Comando | Resultado |
| --- | --- | --- |
| Windows desde Linux (cruzado) | `XWIN_ACCEPT_LICENSE=1 packaging/windows/build.sh --out-dir <dir>` | `Nautaz-<V>-Setup-x64.exe`, `nautaz-<V>-windows-x64.zip` y sus `.sha256` |
| Windows nativo (MSVC, Git Bash con el entorno de desarrollo de VS) | `packaging/windows/build.sh --out-dir dist` | Lo mismo |
| Comprobar el paquete de Windows | `python3 packaging/windows/check_package.py <zip\|carpeta>`; `--pe <dll\|exe>` | Ficheros obligatorios, exports `RunWinMain`/`RunConsoleMain`, import de `libcef.dll`, subsistemas y recurso de versión |
| macOS (solo en macOS) | `packaging/macos/build.sh --out-dir dist` | `Nautaz-<V>-macos-arm64.dmg` y `.sha256` |
| Comprobar el paquete de macOS | `packaging/macos/check_package.sh <dmg>` | Layout del `.app`, framework, cinco helpers, `arm64`, firma *ad hoc* |

`--no-build` reutiliza la DLL/binario ya compilado; `--features` cambia las features (Windows: `desktop`; macOS: `desktop,recording`); `--cef-dir` fuerza la distribución CEF; `--no-installer` (Windows) solo genera el zip.

## Windows x86_64

### Por qué DLL + bootstrap

Desde CEF 138 ya no existe `cef_sandbox.lib`: la distribución trae `bootstrap.exe` (subsistema GUI) y `bootstrapc.exe` (consola), que crean el sandbox, cargan **`<su propio nombre>.dll`** de su carpeta y llaman a `RunWinMain`/`RunConsoleMain` (`include/cef_sandbox_win.h`) con el puntero `sandbox_info` y la `cef_version_info_t` de su `libcef.dll`. CEF en Windows solo admite MSVC (`download-cef` solo mapea `*-pc-windows-msvc`; MinGW no está soportado), así que nunca se usa `windows-gnu` para este build.

| Fichero del paquete | Origen |
| --- | --- |
| `nautaz.exe` | `bootstrap.exe` renombrado, con icono y versión de Nautaz (`rcedit` 2.0.0, fijado por sha256; en Linux corre con `wine`) |
| `nautaz-cli.exe` | `bootstrapc.exe` renombrado, igual |
| `nautaz.dll`, `nautaz-cli.dll` | la misma `cdylib` dos veces: `cargo rustc --lib --crate-type cdylib` del crate raíz |
| `nautaz.exe.manifest`, `nautaz-cli.exe.manifest` | `build_util/win/cef-app.exe.manifest` del crate `cef` (el bootstrap ya embebe uno equivalente, que Windows prefiere) |
| `libcef.dll`, `chrome_elf.dll`, `icudtl.dat`, `resources.pak`, `chrome_{100,200}_percent.pak`, `v8_context_snapshot.bin`, `locales/` | obligatorios de CEF 154.0.34 |
| `d3dcompiler_47.dll`, `dxcompiler.dll`, `dxil.dll`, `vk_swiftshader*`, `vulkan-1.dll` (`libEGL`/`libGLESv2` si existieran) | opcionales: se copian si la distribución los trae (CEF 154 ya no trae `libEGL`/`libGLESv2`) |
| `VERSION`, `LEEME.txt`, `LICENSE.txt`, `ATTRIBUTION.md`, `THIRD_PARTY_NOTICES.md`, `CREDITS.html` | versión, estado y licencias |

- **Dos copias de la DLL:** el bootstrap carga la DLL con su mismo nombre. Existe un interruptor `--module` en el bootstrap, pero no se usa: no está documentado y la firma de la 034 exige que exe y DLL vayan juntos. Una DLL de reenvío queda para la 034.
- **Código:** la lógica de `main` vive en `nautaz::entry` (`src/entry.rs`; `src/main.rs` solo la llama). `src/win_entry.rs` (`cfg(all(windows, feature = "cef-engine"))`) comprueba la versión de CEF, guarda `sandbox_info` (`nautaz_cef::set_sandbox_info`; en Linux sigue nulo) y termina con `ExitProcess`. La ventana muestra los errores en un `MessageBoxW`.
- **CRT estático:** el wrapper de CEF se compila con `/MT`, así que la DLL usa `-C target-feature=+crt-static` y no necesita el VC++ Redistributable.
- **Sin grabación en Windows:** el prebuilt de `shiguredo_libvpx` para Windows usa el CRT dinámico (`/MD`) y no enlaza con `/MT` (`__declspec(dllimport) longjmp` sin resolver); el paquete usa `--features desktop`. Arreglo en la 034.

### Build cruzado desde Linux

```bash
export XWIN_ACCEPT_LICENSE=1          # acepta la licencia del Windows SDK que descarga cargo-xwin
packaging/windows/build.sh --out-dir /ruta/de/salida
```

Necesita `cargo-xwin` (0.24.2 probado), el target `x86_64-pc-windows-msvc`, LLVM con `clang-cl`, `lld-link`, `llvm-lib` y `llvm-rc` (el script antepone `/usr/lib/llvm-20/bin` al `PATH` si existe), `ninja`, `cmake`, `makensis` 3, `wine` y Python 3. El target va a `target/xwin` y la caché de CEF a `target/xwin/cef` (`CEF_PATH`), así que el build Linux no se toca. `cef-dll-sys` admite `cargo xwin` desde 152.3 (tauri-apps/cef-rs PR #462).

### Instalador y zip

- `Nautaz-<V>-Setup-x64.exe` (NSIS 3, Modern UI 2, ES/EN): instalación **por usuario**, sin administrador (`RequestExecutionLevel user`), en `%LOCALAPPDATA%\Programs\Nautaz`, acceso directo «Nautaz Browser» en el menú Inicio, desinstalador en «Aplicaciones instaladas» (`HKCU\...\Uninstall\Nautaz`), sin acceso directo en el escritorio. El desinstalador borra solo la lista exacta de ficheros instalados (generada por `build.sh`); perfiles, artefactos y preferencias se quedan.
- `nautaz-<V>-windows-x64.zip`: la misma carpeta `nautaz-<V>-windows-x64/`, entradas ordenadas y fecha fija (`SOURCE_DATE_EPOCH` o el último commit).
- Uso desde una terminal: `nautaz-cli.exe cli capabilities --socket \\.\pipe\nautaz-<usuario>`, `nautaz-cli.exe mcp`, `nautaz-cli.exe update verify ...`.
- Evidencia local del build cruzado (tamaños, sha256, exports/imports, contenido del instalador, instalación y desinstalación en Wine como señal): [spec 028, Evidencia](../specs/done/028-windows-y-macos.md#evidencia). Wine no cuenta como prueba de ejecución en Windows.

## macOS Apple Silicon

- `cargo build --release --features desktop,recording` en `macos-15` (el prebuilt `macos_arm64` de libvpx existe).
- `Nautaz.app` con el layout de `cef::build_util::mac`: `Contents/MacOS/Nautaz`, `Contents/Frameworks/Chromium Embedded Framework.framework` (copiado con `ditto`), helpers `Nautaz Helper`, `Nautaz Helper (GPU)`, `(Renderer)`, `(Plugin)` y `(Alerts)` como `.app` con su `Info.plist` (`LSUIElement`), `Nautaz.icns` desde los PNG de marca (`iconutil`). Hasta la 034 los helpers llevan una copia del mismo binario.
- Firma *ad hoc* de dentro afuera (framework, helpers, app) y `codesign --verify --deep --strict`; sin *hardened runtime* ni notarización. Gatekeeper bloquea la primera apertura: clic derecho → Abrir, o `xattr -dr com.apple.quarantine /Applications/Nautaz.app`.
- `.dmg` con `hdiutil` (UDZO) y enlace a `/Applications`.
- Sin evidencia local: este repositorio se desarrolla en Linux; el `.dmg` solo existe tras el job `macos` del CI.

## CI (`release-linux.yml`)

| Job | Runner | Qué hace |
| --- | --- | --- |
| `windows` | `windows-2022` | MSVC (`ilammy/msvc-dev-cmd`), Ninja y NSIS (choco si faltan), caché de cargo/target/CEF (`CEF_PATH=target\cef`), `packaging/windows/build.sh`, `check_package.py` del zip y `--pe` de la DLL, `::warning::` de artefactos sin firmar, artefacto `nautaz-windows-x64` |
| `macos` | `macos-15` | Ninja, caché, `packaging/macos/build.sh` (incluye `check_package.sh`), `::warning::`, artefacto `nautaz-macos-arm64` |
| `publish` | `ubuntu-22.04` | Además de Linux, exige el instalador y el zip de Windows; el `.dmg` se adjunta si el job `macos` terminó bien (si no, aviso y se publica sin él) |

Mismos disparadores que el release Linux: solo el PR `develop`→`main`, su fusión y `workflow_dispatch`; push a `develop` no ejecuta nada.

## Pendiente (spec 034)

Hecho en la 0.5.0: ejecución real sin las barreras (sandbox con `sandbox_info` y `ExitProcess` en Windows; `LibraryLoader`, sandbox de los helpers y `CrAppControlProtocol` en macOS, `crates/nautaz-cef/src/mac.rs`). Falta: la ventana en macOS (winit y CEF comparten la `NSApplication`), firma y notarización (aplazadas), actualización F46 sin symlinks, grabación en Windows, SBOM e informe de licencias por plataforma, DLL de reenvío y workflow `platforms`.
