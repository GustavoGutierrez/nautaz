# 028 — Windows y macOS: builds y paquetes en el CI de release

> **Estado:** done — 2026-12-06 — cerrada con el release **v0.2.0** (run `47693705353` de `release-linux.yml` en `main`): los jobs `windows` (MSVC nativo, `check_package.py`) y `macos` (`.app` + `.dmg`, `check_package.sh`) pasaron y `publish` adjuntó `Nautaz-0.2.0-Setup-x64.exe`, `nautaz-0.2.0-windows-x64.zip` y `Nautaz-0.2.0-macos-arm64.dmg` al release. Alcance redefinido por el usuario (2026-12-06): compilar y empaquetar, sin firma ni ejecución real, que siguen en la [spec 034](../backlog/034-windows-y-macos-ejecucion-y-firma.md). Ver [Evidencia](#evidencia).

## Origen

Separada de la [spec 004](../004-plataformas-rendimiento-release.md) el 2026-12-06 (regla 6 de [`nautaz-specs`](../../.agents/skills/nautaz-specs/SKILL.md)). La versión anterior de esta spec pedía ejecución real, firma, notarización y actualización en máquinas Windows/macOS. El 2026-12-06 el usuario decidió partirla:

- **028 (esta):** builds y paquetes de Windows y macOS en el CI de release, sin firma ni prueba en máquina real.
- **[034](../backlog/034-windows-y-macos-ejecucion-y-firma.md):** ejecución real (F40/F41: quitar los gates de `bootstrap.rs` con evidencia), firma, notarización, actualización F46 sin symlinks, workflow `platforms` y render por plataforma.

## Problema

Nautaz solo se compila y se distribuye en Linux. En Windows y macOS no hay build del binario con CEF, ni bundle, ni instalador; los gates de `bootstrap.rs` devuelven un error explícito a propósito. Sin build y paquete reproducibles en CI no se puede empezar la ejecución real (034).

## Resultado esperado

El PR `develop`→`main` compila Nautaz con CEF para `x86_64-pc-windows-msvc` y `aarch64-apple-darwin`, monta los paquetes (`Nautaz-<V>-Setup-x64.exe`, `nautaz-<V>-windows-x64.zip`, `Nautaz-<V>-macos-arm64.dmg`), los comprueba de forma estructural y, al fusionar, el job `publish` los adjunta al release junto a los de Linux. El motor del navegador sigue respondiendo «plataforma no soportada» en Windows/macOS hasta la 034; los clientes puros (`cli`, `mcp`, `gherkin`, `update verify`) sí funcionan.

## Alcance / no alcance

**Alcance:**

- Windows x86_64 MSVC: `nautaz.dll` (cdylib) con `RunWinMain`/`RunConsoleMain`, lanzadores `bootstrap.exe`/`bootstrapc.exe` de CEF renombrados y con icono/versión de Nautaz, runtime CEF, instalador NSIS por usuario y zip portable.
- Build cruzado local desde Linux con `cargo xwin` (para evidencia y depuración) y build nativo MSVC en `windows-2022` (CI).
- macOS Apple Silicon: `.app` con el framework de CEF y los cinco helpers (layout de `cef::build_util::mac`), firma *ad hoc*, `.dmg`.
- Windows con `--features desktop` (sin `recording`: el prebuilt de `shiguredo_libvpx` para Windows usa `/MD` y no enlaza con el `/MT` de CEF, queda `__declspec(dllimport) longjmp` sin resolver); macOS con `desktop,recording`.
- Jobs `windows` y `macos` en `release-linux.yml` con cachés de CEF, comprobación de exports PE, ficheros obligatorios y aviso de artefactos sin firmar; `publish` los adjunta.
- Documentación: [`docs/release-windows-macos.md`](../../docs/release-windows-macos.md).

**No alcance (a la [034](../backlog/034-windows-y-macos-ejecucion-y-firma.md)):**

- Quitar los gates de `bootstrap.rs` o ejecutar CEF en Windows/macOS (nunca con `--no-sandbox`).
- Firma de código, notarización, *stapling*.
- Actualización F46 en Windows/macOS, workflow `platforms`, texturas compartidas D3D/IOSurface.
- Windows ARM64, macOS Intel.

## Investigación verificada (2026-12-06)

- **CEF en Windows es solo MSVC.** `download-cef` 3.0.0 solo mapea `*-pc-windows-msvc`; `cef` 154.5.0 solo trae bindings para `windows-msvc`; el mantenedor de CEF considera MinGW no soportado (foro magpcss `t=16357`, CEF bitbucket #2153). Nunca se usa `windows-gnu` para el build con CEF (Slice X sigue usando `windows-gnu` solo para `cargo check` de los crates neutrales).
- **Build cruzado:** `cargo xwin build --target x86_64-pc-windows-msvc` (soportado por `cef-dll-sys` desde 152.3, tauri-apps/cef-rs PR #462). Herramientas locales: cargo-xwin 0.24.2, LLVM 20 (`clang-cl`, `lld-link`, `llvm-lib`, `llvm-rc`), ninja, cmake, makensis 3.08. La licencia del Windows SDK se acepta con `XWIN_ACCEPT_LICENSE=1` (aprobado por el usuario).
- **Sandbox de Windows desde CEF 138:** ya no hay `cef_sandbox.lib`. La aplicación se compila como DLL que exporta `RunWinMain`/`RunConsoleMain` (`include/cef_sandbox_win.h`) y recibe el puntero `sandbox_info` del `bootstrap.exe`/`bootstrapc.exe` de la distribución de CEF, que carga `<su propio nombre>.dll` de su carpeta.
- **Antecedentes:** Magnetite PR #69 (sin bootstrap el proceso GPU caía; hay que cambiar icono y versión del exe porque Windows lo listaba como «CEF Bootstrap Application»), Ferrox (NSIS + zip en CI), Tauri PR #16431 (build cruzado con cargo-xwin; comprobar que la DLL exporta `RunWinMain` e importa `libcef.dll`; CEF 154 quitó `libEGL`/`libGLESv2`, así que los ficheros opcionales de CEF son opcionales y los obligatorios fatales), takosumi-mobile PR #35 con cef 154.5.0 (`RunWinMain` devuelve el código de salida; `ExitProcess` tras `CefShutdown` para evitar el cuelgue del broker del sandbox, 7014; exe y DLL ambos sin firmar o con el mismo certificado).

## Diseño

### Windows: DLL + bootstrap de CEF

| Fichero | Origen | Uso |
| --- | --- | --- |
| `nautaz.exe` | `bootstrap.exe` de CEF (subsistema GUI) renombrado, con icono y versión de Nautaz | Ventana (acceso directo del menú Inicio) |
| `nautaz.dll` | `cargo rustc --lib --crate-type cdylib` del crate raíz | Exporta `RunWinMain` |
| `nautaz-cli.exe` | `bootstrapc.exe` de CEF (subsistema consola) renombrado, con icono y versión | `serve`, `cli`, `mcp`, `gherkin`, `update`, `--service` desde una terminal |
| `nautaz-cli.dll` | copia idéntica de `nautaz.dll` | Exporta `RunConsoleMain` |
| `nautaz.exe.manifest`, `nautaz-cli.exe.manifest` | `build_util/win/cef-app.exe.manifest` del crate `cef` | Compatibilidad y `asInvoker`; el bootstrap ya embebe un manifest equivalente (verificado: `asInvoker`, Common-Controls 6, supportedOS Vista–10), que Windows prefiere |
| `libcef.dll`, `chrome_elf.dll`, `*.pak`, `icudtl.dat`, `v8_context_snapshot.bin`, `locales/`… | distribución CEF 154.0.34 | Runtime |

- El bootstrap de CEF 154 trae un interruptor `--module` (cadena «Missing module name» en `bootstrap_win.cc`), no documentado y pensado para desarrollo; no se usa porque la firma de la 034 exige que exe y DLL vayan juntos.
- El bootstrap carga la DLL con **su mismo nombre** (`nautaz.exe` → `nautaz.dll`, `nautaz-cli.exe` → `nautaz-cli.dll`), así que hay dos copias idénticas de la DLL. Es la opción más simple y la única que no depende de un comportamiento no documentado del bootstrap; una DLL de reenvío (*export forwarding*) para no duplicar los bytes queda anotada para la 034.
- La lógica de `main` vive en `nautaz::entry` (`src/entry.rs`); `src/main.rs` solo la llama, así que Linux ejecuta el mismo código. `src/win_entry.rs` (`cfg(all(windows, feature = "cef-engine"))`) exporta `RunWinMain(HINSTANCE, LPWSTR, int, void* sandbox_info, cef_version_info_t*)` y `RunConsoleMain(int, char**, void*, cef_version_info_t*)`: guardan `sandbox_info` con `nautaz_cef::set_sandbox_info` (que `execute_process`/`initialize` recibirán cuando la 034 quite el gate; en Linux sigue siendo nulo), ejecutan `entry::run` y terminan con `ExitProcess(código)`.
- El gate de `bootstrap.rs` se conserva. En Windows, `RunWinMain` muestra el error en un `MessageBoxW` (la ventana no tiene consola) y sale con 1; `RunConsoleMain` lo escribe en stderr.
- CRT estático (`-C target-feature=+crt-static`): el wrapper de CEF se compila con `/MT` (`CMAKE_MSVC_RUNTIME_LIBRARY=MultiThreaded` en `cef-dll-sys`) y así la DLL no depende del VC++ Redistributable.

### macOS: `.app` sin firmar

- `cargo build --release --features desktop,recording` en `macos-15` (Apple Silicon).
- `packaging/macos/build.sh` monta `Nautaz.app` con el layout de `cef::build_util::mac` (`Contents/MacOS/nautaz`, `Contents/Frameworks/Chromium Embedded Framework.framework`, helpers `nautaz Helper`, `nautaz Helper (GPU)`, `(Renderer)`, `(Plugin)`, `(Alerts)` como `.app` con su `Info.plist`; el ejecutable del helper es el mismo binario hasta la 034), `nautaz.icns` desde el icono de marca, firma *ad hoc* (`codesign --sign -`) y `.dmg` con `hdiutil`.

### Instalador y zip de Windows

- NSIS 3 con Modern UI 2: instalación **por usuario** (`RequestExecutionLevel user`, `$LOCALAPPDATA\Programs\Nautaz`, claves en `HKCU`), acceso directo en el menú Inicio, desinstalador en «Aplicaciones instaladas», sin acceso directo en el escritorio, ES/EN.
- Zip portable con la misma carpeta.
- Icono y versión del exe con `rcedit` 2.0.0 (fijado por sha256; en Linux, con `wine`).

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| W1 | DLL de Windows | `nautaz.dll` compila para `x86_64-pc-windows-msvc` con `desktop` (`recording` a la 034); la tabla de exports PE contiene `RunWinMain` y `RunConsoleMain`; importa `libcef.dll` |
| W2 | Lanzadores de Windows | `nautaz.exe`/`nautaz-cli.exe` son `bootstrap.exe`/`bootstrapc.exe` de la misma distribución CEF, con icono y versión de Nautaz (no «CEF Bootstrap Application») y su manifest |
| W3 | Paquetes de Windows | `packaging/windows/build.sh` produce `Nautaz-<V>-Setup-x64.exe` (por usuario, menú Inicio, desinstalador, sin admin) y `nautaz-<V>-windows-x64.zip` con los ficheros obligatorios; los opcionales de CEF ausentes no fallan |
| W4 | Build cruzado local | El mismo script funciona en Linux con `cargo xwin` y en Windows con MSVC; caché de CEF y target aparte (`target/xwin`), sin tocar el build Linux |
| M1 | Paquete de macOS | `packaging/macos/build.sh` en `macos-15` produce `Nautaz-<V>-macos-arm64.dmg` con el `.app`, framework y cinco helpers, firmado *ad hoc* |
| CI1 | Jobs de release | `release-linux.yml` tiene jobs `windows` (windows-2022, MSVC) y `macos` (macos-15) con caché de CEF, comprobación de exports PE, ficheros obligatorios, `::warning::` de artefactos sin firmar y subida de artefactos; `publish` los adjunta; solo el PR `develop`→`main` (y su fusión) lo ejecuta |
| G1 | Gates intactos | `bootstrap.rs` sigue devolviendo error en Windows/macOS; nunca `--no-sandbox`; la documentación y las notas del release lo dicen |
| L1 | Linux sin cambios | `cargo test --locked`, `-p nautaz-desktop`, `cef-check,desktop`, build `cef-engine,recording`, `e2e_s2.py --headless` 171/171 y `scripts/audit.sh` igual que antes |

## TDD

No hay lógica crítica nueva (protocolo, seguridad, políticas, refs): `entry.rs` es el `main` de antes movido y `win_entry.rs` es FFI sin decisiones. Se valida por estructura (exports PE, ficheros del paquete, `actionlint`) y por la regresión Linux completa (L1).

## Evidencia

### Local, Linux x86_64 (2026-12-06, commit del build: `fix(cef): serve reports UNSUPPORTED_PLATFORM…`)

Build cruzado completo desde cero de la DLL (`XWIN_ACCEPT_LICENSE=1 packaging/windows/build.sh --out-dir <scratch>`; cargo-xwin 0.24.2, LLVM 20, rustc 1.93, CEF `cef_binary_154.0.34+g14c5a08+chromium-154.0.8037.98_windows64_minimal`): compila `cef-dll-sys` (wrapper con `clang-cl` y Ninja) y la DLL con `+crt-static`; recompilar solo `nautaz` + empaquetar: ~4 min (LZMA del instalador ~2,5 min).

| Artefacto | Tamaño | sha256 |
| --- | --- | --- |
| `nautaz.dll` (= `nautaz-cli.dll`) | 30 213 632 B | `a234429027be993d54d4ba129f9177224fbc8210b335000b4cc7c9a3415991fc` |
| `nautaz-0.2.0-windows-x64.zip` (245 ficheros, 496 434 326 B sin comprimir) | 210 745 150 B | `aa7f9d81cd1b4f58ae2b72b4a7857895bf7bdb170b377929465879919c2a82a9` |
| `Nautaz-0.2.0-Setup-x64.exe` (NSIS, LZMA sólido) | 146 803 526 B | `94c3158fd185c6086fe3f80728637e52c947d3d14069c7003acef5327d0b85d5` |
| `bootstrap.exe` / `bootstrapc.exe` de CEF (originales) | 4 315 648 / 4 318 208 B | `0b6c80b6…8cc4fec` / `bd0d6dcf…e164c9` |

- **Exports PE** (`llvm-readobj --coff-exports nautaz.dll`, LLVM 20): `RunConsoleMain` (ordinal 1, RVA `0x387C00`) y `RunWinMain` (ordinal 2, RVA `0x387C40`), nada más. Máquina `AMD64`.
- **Imports** (`llvm-readobj --coff-imports`): `libcef.dll` (16 símbolos: `cef_browser_host_create_browser_sync`, `cef_do_message_loop_work`, `cef_request_context_create_context`…), más `USER32`, `KERNEL32`, `GDI32`, `shell32`, `shlwapi`, `ole32`, `oleaut32`, `advapi32`, `ntdll`, `bcrypt`, `bcryptprimitives`, `dwmapi`, `imm32`, `uxtheme`, `ws2_32`, `opengl32`, `api-ms-win-core-synch-l1-2-0`. Ningún `vcruntime`/`ucrtbase`/`api-ms-win-crt`: CRT estático confirmado.
- **`check_package.py` sobre el zip:** `OK: 21 required files, 6 optional, exports and imports checked`; opcionales presentes: `d3dcompiler_47.dll`, `dxcompiler.dll`, `dxil.dll`, `vk_swiftshader.dll`, `vk_swiftshader_icd.json`, `vulkan-1.dll` (sin `libEGL`/`libGLESv2`, como se esperaba en CEF 154). `nautaz.exe` subsistema GUI, `nautaz-cli.exe` consola, las dos DLL idénticas.
- **Recurso de versión** de `nautaz.exe` tras `rcedit` (extraído con `7z`): `ProductName`/`FileDescription` «Nautaz Browser», `FileVersion`/`ProductVersion` 0.2.0, `OriginalFilename` `nautaz.exe`, `CompanyName` Nautaz; ya no dice «CEF Bootstrap Application». Icono: grupo 32512 reemplazado por `packaging/windows/nautaz.ico` (16–256 px desde los PNG de marca).
- **Contenido del instalador** (`7z l`): 249 entradas = 25 ficheros de la aplicación (`nautaz.exe`, `nautaz.dll`, `nautaz-cli.exe`, `nautaz-cli.dll`, sus dos `.manifest`, `libcef.dll`, `chrome_elf.dll`, `icudtl.dat`, `resources.pak`, `chrome_100_percent.pak`, `chrome_200_percent.pak`, `v8_context_snapshot.bin`, los 6 opcionales, `VERSION`, `LEEME.txt`, `LICENSE.txt`, `ATTRIBUTION.md`, `THIRD_PARTY_NOTICES.md`, `CREDITS.html`) + 220 `locales/*.pak` + 4 *plugins* de NSIS (`LangDLL.dll`, `nsDialogs.dll`, `System.dll`, `modern-wizard.bmp`); `Uninstall.exe` se escribe al instalar.
- **Instalación en Wine** (solo señal; Wine no es Windows y no cuenta como evidencia de ejecución): `Setup.exe /S` instala 246 ficheros en `%LOCALAPPDATA%\Programs\Nautaz` sin pedir administrador, crea «Nautaz Browser» y «Desinstalar Nautaz Browser» en el menú Inicio y la clave `HKCU\...\Uninstall\Nautaz` (`DisplayVersion` 0.2.0, `QuietUninstallString`); `nautaz-cli.exe serve --headless` llega a `RunConsoleMain` y responde ``UNSUPPORTED_PLATFORM: `serve` needs the browser engine…`` (exit 1); `nautaz-cli.exe cli capabilities --socket \\.\pipe\nautaz-test --connect-timeout 0` da `SOCKET_CONNECT` (exit 2); `update status` da `UNSUPPORTED_PLATFORM` del layout con symlinks; `Uninstall.exe /S` borra la carpeta, los accesos directos y las dos claves y deja intacta una carpeta hermana.
- **Linux sin cambios (L1):** `cargo fmt --all --check` limpio; `cargo test --locked` 643/0 (106 raíz + 2 arquitectura + 3 contrato + 24 import + 72 interfaces + 282 protocolo + 109 runtime + 10 theme + 35 update, igual que antes); `cargo test --locked -p nautaz-desktop` 148/0; `cargo clippy --all-targets --locked -- -D warnings` limpio; `cargo check --locked --features cef-check,desktop` OK; `cargo build --locked --features cef-engine,recording` y `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s2.py target/debug/nautaz --headless` **171/171** (dos corridas, antes y después del último cambio); `scripts/audit.sh`: `advisories ok, bans ok, licenses ok, sources ok`, 194 crates con licencia; `cargo check --target x86_64-apple-darwin -p nautaz-runtime -p nautaz-interfaces` y `--target x86_64-pc-windows-gnu` OK. `cargo xwin clippy --target x86_64-pc-windows-msvc --features desktop -p nautaz -p nautaz-cef --lib` sin avisos en el código nuevo (queda el `large_enum_variant` previo de `nautaz-desktop`, que también sale en Linux con `cef-check,desktop`).
- **Workflows:** `python3 -c 'import yaml'` sobre los 5 workflows y `actionlint` 1.7.12 (contenedor `rhysd/actionlint`, con `shellcheck`) sin errores; `shellcheck` de los scripts nuevos solo con avisos informativos (SC2012 por `ls -t`).

### CI (2026-12-06)

Release [v0.2.0](https://github.com/GustavoGutierrez/nautaz/releases/tag/v0.2.0), run `47693705353` de `release-linux.yml` tras fusionar el PR #4 en `main`: `version`, `package`, `windows`, `macos` y `publish` en verde.

| Artefacto publicado | Tamaño |
| --- | --- |
| `Nautaz-0.2.0-Setup-x64.exe` (+ `.sha256`) | 146 808 398 B |
| `nautaz-0.2.0-windows-x64.zip` (+ `.sha256`) | 210 760 325 B |
| `Nautaz-0.2.0-macos-arm64.dmg` (+ `.sha256`) | 230 382 463 B |
| Linux: `tar.gz`, `.deb`, AppImage, SBOM y licencias | sin cambios respecto a la 004 |

Defectos que destapó el CI y su corrección (todos en `develop` antes del release):

- **`windows`:** en Git Bash, `link` de coreutils tapaba al `link.exe` de MSVC; `packaging/windows/build.sh` fija `CARGO_TARGET_X86_64_PC_WINDOWS_MSVC_LINKER` desde `$VCToolsInstallDir` (`2c53c6d`).
- **`neutral (macos-latest)`:** macOS resuelve `/etc`, `/var` y `/tmp` a `/private/...`; `refused_reason` aceptaba `/private/etc/...` como carpeta de artefactos. Corregido con TDD (`94ca63f`).
- **`quality`:** clippy 1.100 (stable del CI) con lints nuevos frente a la 1.93 local (`463c12d`).
- **`core`/`neutral (windows-latest)`:** pruebas con funciones o rutas solo de Unix (`std::os::unix`, `/x`, `/tmp/a.sock`) ahora con `#[cfg(unix)]` (`049eb09`, `aa787b1`). `aa787b1` llegó a `develop` después de fusionar el PR #4; no cambia el producto y entra en el siguiente release. Comprobado antes en local con `cargo xwin test` bajo Wine: todo verde salvo las 2 pruebas de arquitectura, que Wine no puede ejecutar (`cargo metadata`).

## Riesgos

- **Runners:** `macos-15` puede tardar en asignarse (ya pasó con `ci.yml`); el job macOS no bloquea el release de Linux/Windows si falla (`publish` lo trata como opcional).
- **Tamaño:** dos copias de la DLL; el instalador comprime con LZMA sólido.
- **Sin firma:** SmartScreen y Gatekeeper avisarán; documentado. La firma va a la 034.
- **Sin ejecución:** compilar y empaquetar no prueba que arranque; por eso los gates siguen.
