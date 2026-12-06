# 028 — Windows y macOS: builds y paquetes en el CI de release

> **Estado:** in-progress — 2026-12-06 — alcance redefinido por el usuario (2026-12-06): la spec se cierra cuando Windows x86_64 y macOS Apple Silicon **compilan y se empaquetan en el workflow de release**. La ejecución real, la firma y la notarización pasan a la [spec 034](backlog/034-windows-y-macos-ejecucion-y-firma.md). Pendiente: primera ejecución del CI (job Windows nativo MSVC y job macOS); evidencia local del build cruzado de Windows en [Evidencia](#evidencia).

## Origen

Separada de la [spec 004](004-plataformas-rendimiento-release.md) el 2026-12-06 (regla 6 de [`nautaz-specs`](../.agents/skills/nautaz-specs/SKILL.md)). La versión anterior de esta spec pedía ejecución real, firma, notarización y actualización en máquinas Windows/macOS. El 2026-12-06 el usuario decidió partirla:

- **028 (esta):** builds y paquetes de Windows y macOS en el CI de release, sin firma ni prueba en máquina real.
- **[034](backlog/034-windows-y-macos-ejecucion-y-firma.md):** ejecución real (F40/F41: quitar los gates de `bootstrap.rs` con evidencia), firma, notarización, actualización F46 sin symlinks, workflow `platforms` y render por plataforma.

## Problema

Nautaz solo se compila y se distribuye en Linux. En Windows y macOS no hay build del binario con CEF, ni bundle, ni instalador; los gates de `bootstrap.rs` devuelven un error explícito a propósito. Sin build y paquete reproducibles en CI no se puede empezar la ejecución real (034).

## Resultado esperado

El PR `develop`→`main` compila Nautaz con CEF para `x86_64-pc-windows-msvc` y `aarch64-apple-darwin`, monta los paquetes (`Nautaz-<V>-Setup-x64.exe`, `nautaz-<V>-windows-x64.zip`, `Nautaz-<V>-macos-arm64.dmg`), los comprueba de forma estructural y, al fusionar, el job `publish` los adjunta al release junto a los de Linux. El motor del navegador sigue respondiendo «plataforma no soportada» en Windows/macOS hasta la 034; los clientes puros (`cli`, `mcp`, `gherkin`, `update verify`) sí funcionan.

## Alcance / no alcance

**Alcance:**

- Windows x86_64 MSVC: `nautaz.dll` (cdylib) con `RunWinMain`/`RunConsoleMain`, lanzadores `bootstrap.exe`/`bootstrapc.exe` de CEF renombrados y con icono/versión de Nautaz, runtime CEF, instalador NSIS por usuario y zip portable.
- Build cruzado local desde Linux con `cargo xwin` (para evidencia y depuración) y build nativo MSVC en `windows-2022` (CI).
- macOS Apple Silicon: `.app` con el framework de CEF y los cinco helpers (layout de `cef::build_util::mac`), firma *ad hoc*, `.dmg`.
- Jobs `windows` y `macos` en `release-linux.yml` con cachés de CEF, comprobación de exports PE, ficheros obligatorios y aviso de artefactos sin firmar; `publish` los adjunta.
- Documentación: [`docs/release-windows-macos.md`](../docs/release-windows-macos.md).

**No alcance (a la [034](backlog/034-windows-y-macos-ejecucion-y-firma.md)):**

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
| `nautaz.exe.manifest`, `nautaz-cli.exe.manifest` | `build_util/win/cef-app.exe.manifest` del crate `cef` | Compatibilidad y `asInvoker` |
| `libcef.dll`, `chrome_elf.dll`, `*.pak`, `icudtl.dat`, `v8_context_snapshot.bin`, `locales/`… | distribución CEF 154.0.34 | Runtime |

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
| W1 | DLL de Windows | `nautaz.dll` compila para `x86_64-pc-windows-msvc` con `desktop,recording`; la tabla de exports PE contiene `RunWinMain` y `RunConsoleMain`; importa `libcef.dll` |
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

Pendiente de rellenar con la ejecución local (build cruzado) y del CI.

## Riesgos

- **Runners:** `macos-15` puede tardar en asignarse (ya pasó con `ci.yml`); el job macOS no bloquea el release de Linux/Windows si falla (`publish` lo trata como opcional).
- **Tamaño:** dos copias de la DLL; el instalador comprime con LZMA sólido.
- **Sin firma:** SmartScreen y Gatekeeper avisarán; documentado. La firma va a la 034.
- **Sin ejecución:** compilar y empaquetar no prueba que arranque; por eso los gates siguen.
