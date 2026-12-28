# Release Linux: build, paquete, SBOM, licencias, firma, actualización y rollback

Guía operativa de la Parte B de la [spec 004](../specs/done/004-plataformas-rendimiento-release.md) que se puede ejecutar en Linux x86_64: F39 (bundle Ubuntu), higiene de distribución y el núcleo de F46 (actualizaciones firmadas). Es documentación, no spec. Los requisitos Linux que aún no están verificados se siguen en la [048](../specs/backlog/048-seguimiento-linux-release-y-benchmark.md); esta guía conserva los [pendientes operativos](#pendiente).

## Resumen

| Pieza | Comando | Resultado |
| --- | --- | --- |
| Build local para instalar | `scripts/build-local-linux.sh` | En `dist/`: el paquete completo, el `.deb` sin navegador y Chromium firmado con una clave local desechable; imprime las dos órdenes de instalación ([flujo](#flujo-de-ramas-y-releases)) |
| Build + paquete completo | `scripts/package-linux.sh` (por defecto `--features desktop,recording`) | `dist/nautaz-<V>-linux-x86_64.tar.gz` y su `.sha256` |
| `.deb`, base y motores | `scripts/package_linux_engines.py --out-dir dist` | `dist/nautaz_<V>_amd64.deb`, `nautaz-base-*` y `nautaz-engine-*` ([detalle](#deb-sin-navegador-spec-055)) |
| Build de release (Ubuntu 20.04+) | `scripts/package-linux-container.sh [--image ubuntu:20.04] [--cache-dir target/ubuntu2004] <opciones de package-linux.sh>` | Lo mismo, compilado dentro de `ubuntu:20.04` ([compatibilidad](#compatibilidad-ubuntu-2004-y-posterior)) |
| glibc máxima | `scripts/check-glibc.sh [--max 2.31] <tar.gz\|deb\|AppImage\|dir>...` | Falla si algún ELF pide más de `GLIBC_2.31` |
| AppImage | `APPIMAGETOOL=<appimagetool> APPIMAGE_RUNTIME=<runtime-x86_64> scripts/package-linux.sh` (o `scripts/package-appimage.sh <bundle\|tar.gz> --out F`) | `dist/nautaz-<V>-x86_64.AppImage` y `.sha256` |
| Smoke del paquete | `env -u DISPLAY -u WAYLAND_DISPLAY scripts/smoke-linux-package.sh dist/nautaz-<V>-linux-x86_64.tar.gz` | Extrae en un directorio temporal y prueba headless con entorno vacío |
| Contenedores limpios | `scripts/smoke-linux-docker.sh <tar.gz> <deb> [--firefox-archive F] [--image ubuntu:24.04] [--seccomp default\|unconfined]` | `.deb` con y sin las bibliotecas recomendadas, instalación de motores y `tar.gz`, usuario sin privilegios |
| Sandbox y actualización del `.deb` | `python3 examples/e2e_s3_deb_vm055.py OLD NEW --firefox-archive F` | Máquinas virtuales de Ubuntu 24.04 y 22.04 ([antes de publicar](#sandbox)) |
| SBOM | `python3 scripts/third_party.py sbom --features cef-engine,recording --cef-dir <CEF> --out sbom.cdx.json` | CycloneDX 1.5 determinista |
| Licencias | `python3 scripts/third_party.py licenses ... --out THIRD_PARTY_LICENSES.md` | Informe con todos los textos de licencia |
| CVE / licencias / fuentes | `scripts/audit.sh` (`--offline` con la base en caché) | `cargo deny` con `deny.toml` |
| Actualización | `nautaz update keygen\|manifest\|sign\|verify\|apply\|rollback\|status` | Sin red; ver [Actualización firmada](#actualización-firmada-f46) |
| Notas de versión EN/ES | `python3 scripts/release_notes.py <V> [--check]` | Cuerpo bilingüe del release desde `CHANGELOG.md` + `CHANGELOG.es.md` ([notas](#notas-de-versión-en-y-es)) |
| Índice de descargas | `python3 scripts/release_manifest.py build\|github\|check ...` | `latest.json` (`nautaz.latest/v1`), público y sin firmar ([latest.json](#latestjson-índice-público-de-descargas)) |
| E2E de actualización | `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_update.py <tar.gz>` | verify/apply/rollback con bundles reales y claves desechables |

## Build

```bash
cargo build --release --locked --features cef-engine             # motor real
cargo build --release --locked --features cef-engine,recording   # + grabación F31 (libvpx prebuilt)
cargo build --release --locked --features cef-engine,recording-source-build   # libvpx desde fuente (nasm, libclang)
```

- CEF está fijado (`cef = "=154.5.0"`, distribución `cef_binary_154.0.34+g14c5a08+chromium-154.0.8037.98_linux64_minimal`); `cef-dll-sys` la descarga en el build. Con `CEF_PATH=<dir>` se reutiliza una copia ya descargada (CI la cachea así).
- El perfil `release` ya usa `lto = "thin"`, `codegen-units = 1` y `strip = "debuginfo"`.
- El paquete usa por defecto `desktop,recording` (ambas implican `cef-engine`): `nautaz` sin argumentos abre la ventana egui/wgpu (X11 o Wayland) y `serve`/`cli`/`mcp`/`gherkin`/`--service` siguen en el mismo binario. `--features cef-engine,recording` da un bundle solo headless.
- Ajustes de la ventana (tema e idioma): `$XDG_CONFIG_HOME/nautaz/desktop.json`, o `~/.config/nautaz/desktop.json` si no está definido (`%APPDATA%\nautaz\desktop.json` si solo existe `APPDATA`). Fichero 0600 en directorio 0700, escritura atómica; el paquete no lo instala ni lo borra al desinstalar.
- Maximizar un espacio en la ventana (botón del tile, doble clic en la cabecera, Esc o `layout` por protocolo) solo cambia la presentación: los demás espacios siguen funcionando sin pausa. `layout` sin ventana (`serve`, `--service`, headless) es un no-op `NO_DESKTOP`.

### Compatibilidad: Ubuntu 20.04 y posterior

Los paquetes publicados apuntan a glibc 2.31 (Ubuntu 20.04). Solo el binario Rust dependía de la glibc del sistema de build (compilado en 22.04 pedía `GLIBC_2.35`); `libcef.so` pide 2.25, `chrome-sandbox` 2.4, `libvulkan.so.1` 2.16 y SwiftShader 2.17. Como GitHub ya no ofrece runners `ubuntu-20.04`, `scripts/package-linux-container.sh` ejecuta `package-linux.sh` dentro de un contenedor `ubuntu:20.04` (docker o podman):

- Como root solo `apt-get` (gcc-10/g++-10, porque el wrapper de CEF es C++20 y el gcc 9 de focal no acepta `-std=c++20`; ninja, python3 3.8, dpkg-dev y las bibliotecas que enlaza `libcef.so`). Cargo y el empaquetado corren con el uid/gid del llamante, así que los ficheros del bind mount son suyos.
- Descargas fijadas por sha256: `rustup-init` 1.28.2 (toolchain 1.93.1) y cmake 3.31.6 de Kitware (el `CMakeLists.txt` de CEF exige ≥ 3.21; focal trae 3.16).
- `LIBVPX_TARGET=ubuntu-22.04_x86_64`: `shiguredo_libvpx` solo publica prebuilts para 22.04/24.04; su `libvpx.a` estático solo usa símbolos básicos de glibc (sin `__isoc23_*`).
- El repositorio se monta en su misma ruta absoluta: `--out-dir`, `--cef-dir`, `APPIMAGETOOL` y `APPIMAGE_RUNTIME` deben estar dentro del repo. La caché (`target/ubuntu2004`: rustup, cargo, target, CEF, cmake) no toca el `target/` del host; `package-linux.sh` respeta `CARGO_TARGET_DIR`.
- `BUNDLE-MANIFEST.json` registra el sistema de build en `build.os`.
- `scripts/check-glibc.sh` comprueba con `objdump -T` todos los ELF del `tar.gz`, el `.deb` y el AppImage.
- Sin verificar todavía (lo verá el primer PR `develop`→`main`): el build completo en el contenedor y el smoke en `ubuntu:20.04`.

## Paquete (F39)

`scripts/package-linux.sh` compila (salvo `--no-build`) y monta `nautaz-<V>-linux-x86_64/`:

```text
VERSION                  versión del bundle (la comprueba `nautaz update apply`)
BUNDLE-MANIFEST.json     build (comando, features, commit, rustc), CEF (versión, sha1 del archivo,
                         sha256 de libcef.so original), sandbox y lista de ficheros con sha256/modo
SHA256SUMS               formato `sha256sum -c`
install-sandbox.sh       opcional, solo administrador: chrome-sandbox setuid root
bin/nautaz               lanzador: resuelve symlinks, antepone lib/nautaz a LD_LIBRARY_PATH y hace exec
bin/nautaz-healthcheck   daemon headless + capabilities (engine cef, sandbox on) + espacio + PNG
lib/nautaz/              binario `nautaz` y runtime CEF (libcef.so, chrome-sandbox, *.pak, icudtl.dat,
                         v8_context_snapshot.bin, SwiftShader/Vulkan, locales/)
share/doc/nautaz/        LEEME.md, THIRD_PARTY_NOTICES.md, THIRD_PARTY_LICENSES.md, CREDITS.html (Chromium)
share/nautaz/            sbom.cdx.json, cef-archive.json, perfil AppArmor
share/applications/      nautaz.desktop (Icon=nautaz, Exec=nautaz)
share/icons/hicolor/     nautaz.svg (scalable) y PNG 16–512 renderizados desde el SVG maestro
```

- Iconos: `docs/manual-marca/assets/nautaz-icono.svg` es el maestro; los `nautaz-icono-<N>.png` (16, 20, 22, 24, 32, 48, 64, 128, 256, 512, 1024) son renders exactos con `inkscape nautaz-icono.svg --export-type=png -w N -h N`. La ventana usa el de 256.
- Artefactos: sin `NAUTAZ_ARTIFACTS`, un bundle instalado (lanzador `bin/nautaz`) escribe en `$XDG_DATA_HOME/nautaz/artifacts` (o `~/.local/share/nautaz/artifacts`, directorios 0700); solo un build de fuente ejecutado desde `target/` de Cargo usa `./artifacts`. `capabilities.artifacts.dir` muestra la ruta.
- Clientes: `cli`/`mcp`/`gherkin` reintentan la conexión hasta 10 s mientras el daemon arranca (`--connect-timeout`, `NAUTAZ_CONNECT_TIMEOUT`, `0` = sin reintento).

- `libcef.so` se reduce con `strip --strip-debug` (1,45 GB → 465 MB; `--no-strip` lo evita). El hash del original queda en `BUNDLE-MANIFEST.json`.
- Reproducible: entradas ordenadas, uid/gid 0, `mtime = SOURCE_DATE_EPOCH` (por defecto, la fecha del último commit), `gzip -n`. Reempaquetar el mismo binario da los mismos bytes en el `tar.gz` y en el `.deb` (con el mismo `dpkg-deb`). El binario Rust en sí no se ha comprobado bit a bit entre máquinas: incluye rutas absolutas del registro de Cargo (`--remap-path-prefix` pendiente).
- El `.deb` no sale de aquí: es la base, sin navegador ([detalle](#deb-sin-navegador-spec-055)).
- `--sign-key KEY.json --min-compatible V [--url-base URL]` genera además el manifiesto F46 firmado del `tar.gz`.

### AppImage

`package-linux.sh` genera además `nautaz-<V>-x86_64.AppImage` si encuentra `appimagetool` (`APPIMAGETOOL` o `PATH`; `--no-appimage` lo omite). El script nunca descarga nada: con `APPIMAGE_RUNTIME=<runtime-x86_64>` (type2-runtime) el build es offline. El CI descarga y verifica (sha256 en `release-linux.yml`) [`appimagetool` 1.9.1](https://github.com/AppImage/appimagetool/releases/tag/1.9.1) (`ed4ce84f…384eb0`) y [`runtime-x86_64` 20251108](https://github.com/AppImage/type2-runtime/releases/tag/20251108) (`2fca8b44…a47ec260d`), ambos estáticos; en el contenedor `appimagetool` corre con `APPIMAGE_EXTRACT_AND_RUN=1` (sin FUSE). El AppImage es obligatorio en el release.

- Contenido: el mismo bundle (lanzador, runtime CEF, licencias, SBOM) + `AppRun`, `nautaz.desktop`, `nautaz.svg` y `.DirIcon` (PNG 256 del SVG maestro).
- Uso: `chmod +x nautaz-<V>-x86_64.AppImage && ./nautaz-<V>-x86_64.AppImage` abre la ventana; `... serve --headless`, `... cli ...`, `... mcp` funcionan igual; `... healthcheck` ejecuta `nautaz-healthcheck`. Necesita FUSE (`libfuse2`/`fusermount3`); sin FUSE, `--appimage-extract-and-run`.
- Sandbox: el montaje es `nosuid`, así que `chrome-sandbox` no puede ser setuid. Necesita user namespaces sin privilegios (Ubuntu 22.04 por defecto). En Ubuntu 24.04+ con `kernel.apparmor_restrict_unprivileged_userns=1`, Chromium aborta (nunca se arranca sin sandbox): usar el `.deb`, o un perfil AppArmor con `userns` para la ruta del AppImage. No se integra con `nautaz update` (F46 usa el `tar.gz`).
- Artefactos: igual que el bundle, `~/.local/share/nautaz/artifacts`.
- No verificado: reproducibilidad bit a bit del AppImage y arranque en una distro distinta de Ubuntu 22.04 (el CI ejecuta `healthcheck` con `APPIMAGE_EXTRACT_AND_RUN=1` en el host 22.04).

### Sandbox

Nautaz nunca pasa `--no-sandbox`, nunca desactiva el sandbox de Firefox y no corre como root (`nautaz-healthcheck` se niega a correr como root). El aislamiento de los dos navegadores se apoya en los *user namespaces* sin privilegios del sistema:

| Copia | Ubuntu 22.04 y anteriores | Ubuntu 24.04 (`kernel.apparmor_restrict_unprivileged_userns=1`) |
| --- | --- | --- |
| `.deb` | Chromium y Firefox con todo su sandbox | Igual, gracias al perfil de AppArmor del paquete |
| `tar.gz` ligero, en la carpeta del usuario | Chromium y Firefox con todo su sandbox | Chromium no se instala ni se abre (`ENGINE_SANDBOX_UNAVAILABLE`). Firefox funciona sin *namespaces* propios, solo con su filtro de llamadas; se avisa al instalarlo y al abrirlo. **Solución: usar el `.deb`** |
| `tar.gz` completo | Chromium con todo su sandbox | Chromium aborta. Solución: `sudo ./install-sandbox.sh` (helper setuid) |
| AppImage | Chromium con todo su sandbox | Chromium aborta. Solución: usar el `.deb` |

**Qué concede el perfil del `.deb`.** `/etc/apparmor.d/opt.nautaz.lib.nautaz.nautaz` contiene `profile nautaz /opt/nautaz/bin/nautaz flags=(unconfined) { userns, }`. El `postinst` solo lo instala si existe `/etc/apparmor.d/abi/4.0`.

- Da el permiso `userns` a un programa que solo root puede cambiar y a todo lo que ese programa abre: el permiso se hereda por `exec`, y así llega a los motores de la carpeta de cada usuario. No confina nada más ni quita ninguna otra restricción.
- No nombra ninguna ruta que un usuario pueda escribir. Esa alternativa se midió y se descartó: daba `userns` a cualquier programa que se dejara en esa ruta.
- Quien ya puede ejecutar programas como ese usuario puede usar Nautaz para obtener `userns`, por ejemplo instalando un motor firmado con su propia clave (`--pubkey`). No es un poder nuevo: el perfil de la 0.11.0 lo permitía igual, y en una 24.04 recién instalada basta `aa-exec -p chrome -- unshare -Urn`.
- No se cambia ningún `sysctl`. Un administrador puede ampliar el perfil en `/etc/apparmor.d/local/opt.nautaz.lib.nautaz.nautaz`.
- El `.deb` ya no lleva el helper setuid `chrome-sandbox`. En un sistema que desactive los *user namespaces* del todo (`kernel.unprivileged_userns_clone=0`), Chromium no se instala (`ENGINE_SANDBOX_UNAVAILABLE`); queda el `tar.gz` completo con `install-sandbox.sh`.

**Prueba antes de publicar.** Un contenedor comparte el kernel del equipo y no reproduce la restricción de 24.04. Si cambian el `.deb`, su perfil, los motores o la actualización, hay que ejecutar:

```bash
python3 examples/e2e_s3_deb_vm055.py OLD NEW --firefox-archive <archivo de Mozilla> \
    --full nautaz_0.10.0_amd64.deb --full nautaz_0.11.0_amd64.deb [--release 24.04] [--folder DIR]
```

- `OLD` y `NEW` son carpetas con los paquetes de dos versiones que acepten claves de prueba: `CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true` y `scripts/package_linux_engines.py` en cada una. `--full` son los `.deb` publicados con Chromium dentro.
- Necesita Docker y `/dev/kvm`, unos 8 GB de disco y 6 GB de memoria. QEMU corre dentro de un contenedor y no se instala ni se cambia nada en el equipo. Descarga la imagen oficial de Ubuntu y comprueba su SHA-256; con `--folder` la conserva en `DIR/images`.
- Quedan sin probar el diálogo de contraseña de `pkexec` (una regla de polkit lo sustituye) y una sesión de escritorio completa.

En contenedores Docker, el seccomp por defecto bloquea el `clone` con user namespace y el contenedor no tiene `CAP_SYS_ADMIN` para el helper setuid. Con `--seccomp default` el smoke falla (medido: el `tar.gz` aborta con el mensaje del helper SUID; el `.deb` sale con `Zygote process exited prematurely`). Con `--security-opt seccomp=unconfined` solo se relaja el filtro del contenedor y Chromium usa su sandbox de namespaces.

## Paquete base y motores aparte (specs 047, 055 y 056)

En Linux x86_64, Nautaz se distribuye también sin CEF, con Chromium aparte y firmado: `nautaz-base` desde la 0.11.0 y el `.deb` desde la 0.12.0. Chromium va en dos piezas para que actualizar Nautaz no obligue a bajar CEF otra vez. El `tar.gz` completo y el AppImage no cambian. Firefox es un segundo motor, opcional y solo sin ventana ([abajo](#firefox-spec-047)).

```bash
scripts/package_linux_engines.py --out-dir <dir> [--sign-key KEY.json]     # compila base y completo
scripts/package_linux_engines.py --out-dir <dir> --base-binary <nautaz sin CEF> --full-bundle <nautaz-<V>-linux-x86_64.tar.gz>
  # + Firefox: --firefox-archive <archivo de Mozilla> [--firefox-executor <nautaz-firefox-executor>]
scripts/package_linux_engines.py --out-dir <dir> --base-only [--base-binary <nautaz sin CEF>]   # solo la base y el .deb
```

| Archivo | Contenido | Descarga | En disco |
| --- | --- | --- | --- |
| `nautaz_<V>_amd64.deb` | los mismos archivos que la base, en `/opt/nautaz` | 18,6 MB | 48 MB |
| `nautaz-base-<V>-linux-x86_64.tar.gz` | `bin/nautaz` con la ventana y sin CEF (`--features window`), `nautaz-healthcheck`, `.desktop`, iconos, licencias y SBOM propios | 18,6 MB | 47,8 MB |
| `nautaz-engine-chromium-adapter-<V>-linux-x86_64.tar.gz` | adaptador: el binario de Nautaz enlazado con CEF, licencias y SBOM propios. Cambia con cada versión | 24,0 MB | 60,8 MB |
| `nautaz-engine-chromium-runtime-<CEF>-<contenido>-linux-x86_64.tar.gz` | *runtime*: archivos de CEF, `CREDITS.html`, licencia y SBOM propios. Cambia solo con CEF | 182,8 MB | 576,8 MB |
| `nautaz-engine-chromium-<V>-linux-x86_64.engine.json` / `.signed.json` | descriptor `nautaz.engine/v1` y su sobre firmado `nautaz.engine.signed/v1` | — | — |

Actualizar solo Nautaz son la base y el adaptador: 42,6 MB de descarga, frente a 225,3 MB con el *runtime*.

Las dos piezas salen del bundle completo, así que el binario con CEF se compila una sola vez. El *runtime* no lleva versión, commit ni fecha de Nautaz: con el mismo CEF, cada versión genera el mismo archivo. El descriptor firmado nombra la pareja exacta (`components[]`: `runtime` y `adapter`) por el sha256 de su contenido. Sin `--sign-key` solo se escribe el descriptor, y se firma después con `nautaz engines sign <descriptor> --key KEY.json --out F`. Nautaz confía en su clave de release (id `e4a40da3b243f467`); un paquete firmado con otra exige `--pubkey`, y no existe ninguna opción para aceptar uno sin firma.

**Instalación.** `nautaz engines install chromium` descarga el de la versión en uso, tras confirmar el tamaño ([spec 059](#latestjson-lo-que-instala-nautaz-spec-059)). `nautaz engines install --from F.signed.json [--pubkey K]` lo instala sin red: busca los archivos junto al descriptor y solo necesita los de las piezas que falten. Una pieza ya instalada se comprueba entera contra la lista firmada y se usa donde está, sin reescribirla. De las demás comprueba tamaño y sha256, las extrae en una carpeta privada del mismo volumen, comprueba cada archivo y las deja en solo lectura. Después abre una página local con esa pareja exacta y solo entonces sustituye `registry.json`. Un fallo o un corte en cualquier punto conserva la pareja anterior. Si falta el *runtime* que pide el adaptador, el error es `ENGINE_RUNTIME_MISSING` y nombra el archivo; otro *runtime* de la misma versión no sirve, aunque lo firme la misma clave. Si al sistema le falta una biblioteca, el error es `ENGINE_DEPENDENCY_MISSING` y la nombra. Los motores van en `$XDG_DATA_HOME/nautaz/engines` (`NAUTAZ_ENGINES_DIR` la cambia; se rechaza si es de otro usuario o si otros pueden escribir en ella).

**Actualización.** `nautaz update install` actualiza base y adaptador juntos. Si solo se cambia la base a mano, el adaptador antiguo da `ENGINE_VERSION_MISMATCH`, que avisa cuando basta con instalar el adaptador nuevo. Se conservan la pareja activa y la anterior. `nautaz engines rollback chromium` vuelve a la anterior si es de la misma versión de Nautaz, y la prueba antes. Si se vuelve a una base anterior, esta encuentra sola su pareja.

**Limpieza.** Un *runtime* se guarda una sola vez y se borra con el último build que lo usa. Lo que deja un corte, o lo que seguía en uso, lo borra la siguiente instalación, reversión o borrado. Las carpetas `/tmp/nautaz-eh-*` de una comprobación interrumpida con `kill -9` las borra la siguiente comprobación, si son de este usuario y ya no las usa ningún proceso.

**Ejecución.** `nautaz serve`, `--service` y la ventana hacen `exec` del binario del adaptador con la carpeta del *runtime* al principio de `LD_LIBRARY_PATH`: mismo PID, sin proceso intermedio. Mientras corre, mantiene un `flock` compartido sobre su build y las dos piezas, y por eso `engines remove` responde `ENGINE_IN_USE`. El adaptador debe ser de la misma versión de Nautaz.

**Ventana.** Sin motor, `nautaz` abre la ventana y dice qué falta. Ajustes › «Motores web» hace lo mismo que `nautaz engines` sobre la misma carpeta: revisar el paquete, instalar, comprobar, elegir predeterminado, revertir y borrar. Un motor solo se carga al arrancar, así que después ofrece «Reiniciar Nautaz»: cierra la ventana y el socket, y el mismo proceso vuelve a ejecutar la base con los mismos argumentos. Si el motor instalado no puede arrancar, la ventana se abre sin él y explica el motivo.

**Servidor.** El ejecutable base solo enlaza `libc`, `libm` y `libgcc_s`: las bibliotecas gráficas se cargan al abrir la ventana. Sin pantalla funcionan `serve`, `cli`, `mcp` y `engines`; sin subcomando termina con `DISPLAY_REQUIRED` y salida 1. El build por defecto (`cargo build`, sin ventana) conserva el bucle de diagnóstico por stdin, que usa `check_examples.py`.

**Sandbox.** Medido en Ubuntu 22.04: los renderers tienen seccomp (modo 2), `NoNewPrivs` y namespaces propios de usuario, PID y red, igual que en el paquete completo. Con las dos piezas en carpetas distintas, Chromium lee sus recursos y busca `chrome-sandbox` junto a `libcef.so`; no hacen falta enlaces. En una carpeta del usuario `chrome-sandbox` nunca es setuid: hacen falta user namespaces y, sin ellos, Chromium aborta en vez de arrancar sin sandbox. En 24.04 depende de la copia: [Sandbox](#sandbox).

**Carpeta `extensions`.** Chromium intenta crearla junto a su ejecutable al arrancar (`mkdir`, visto con `strace`, también en el paquete completo). Como lo instalado es de solo lectura, el `mkdir` falla sin consecuencias y la carpeta no cambia.

### `.deb` sin navegador (spec 055)

`nautaz_<V>_amd64.deb` contiene la base: ventana, `serve`, `cli`, `mcp`, `gherkin`, `engines` y `update`. Cada usuario instala después sus motores, sin root, en su propia carpeta. `scripts/check-light-deb.sh` comprueba en el CI que pesa ≤ 35 MB, que no contiene archivos de un navegador y que nada es setuid. Conserva `/opt/nautaz`, `/usr/bin/nautaz`, `/usr/bin/nautaz-healthcheck`, la entrada del menú y los iconos.

**Dependencias.** `Depends` tiene solo lo que la base usa (C y X11/Wayland/xkb); `Recommends` (`packaging/linux/deb/recommends`), los controladores gráficos de la ventana y las bibliotecas de Chromium y de Firefox. Un `apt install` normal instala también las recomendadas. Con `--no-install-recommends`, `engines install` se detiene con `ENGINE_DEPENDENCY_MISSING` y nombra todas las que faltan, y la ventana sin controladores termina con `WINDOW_GRAPHICS_UNAVAILABLE` y la orden de `apt`. Medido en contenedores limpios:

| Descarga total (paquete y dependencias) | 20.04 | 22.04 | 24.04 |
| --- | --- | --- | --- |
| Completo 0.11.0, `apt install` | 266 MB | 293 MB | 309 MB |
| Ligero, `apt install` | 101 MB | 117 MB | 131 MB |
| Ligero, `--no-install-recommends` | 20 MB | 20 MB | 20 MB |

**Instalar los motores.** `nautaz engines install chromium` (y `firefox`), o el botón de la ventana. Como root se rechaza (`ENGINE_AS_ITS_USER`): `/root` no es la carpeta de nadie que use el navegador.

**Venir de un `.deb` con Chromium dentro (0.11.0 o anterior).** `apt` y el actualizador de la 0.11.0 lo sustituyen sin dejar archivos de CEF en `/opt/nautaz` y sin tocar configuración, perfiles ni rutas. Hasta instalar Chromium, abrir una página da `ENGINE_NOT_INSTALLED` con la orden exacta. El `preinst` guarda la versión anterior en `/var/lib/nautaz/replaced-full-package`, y la ventana lo usa para explicarlo. La tarjeta de actualización de la 0.11.0 ya está publicada y no puede avisar antes: lo hacen las notas de la versión.

**Actualizar con motores.** El paquete es de root y los motores, de cada usuario, así que `nautaz update install` se ejecuta sin `sudo` y pide permiso solo al final:

1. Descarga y verifica todo: el `.deb` y las piezas de los motores que cambien.
2. Extrae el `.deb` en la carpeta de descargas del usuario. Esa versión nueva pasa su comprobación de salud e instala y prueba sus motores. La versión en uso sigue encontrando los suyos.
3. Pide permiso (`sudo` en una terminal, `pkexec` en la ventana) para `/usr/bin/nautaz update install-deb`, que recibe el paquete por una tubería, lo verifica otra vez y llama a `apt-get`.

Un fallo o un corte antes del paso 3 no cambia nada de lo que se usa, y basta repetir la orden. Root nunca lee, escribe ni ejecuta nada en la carpeta de un usuario. Sin terminal ni forma de pedir permiso, `UPDATE_NEEDS_ROOT` lo dice antes de descargar. `sudo nautaz update install` y `apt install ./nautaz_<V>_amd64.deb` cambian solo el paquete. Entonces cada usuario con motores recibe `ENGINE_VERSION_MISMATCH` con las dos versiones y la orden `nautaz engines install chromium`, que baja solo el adaptador si CEF no cambió.

**Desinstalar.** `apt remove` y `apt purge` quitan el paquete, su perfil de AppArmor y `/var/lib/nautaz*`. Nunca borran lo que hay en las carpetas de los usuarios, tampoco los motores: antes de desinstalar, `nautaz engines remove chromium`.

### Firefox (spec 047)

Firefox no se aloja, no se reempaqueta y no va en nuestro release: el *runtime* **es** el archivo oficial de Mozilla, sin modificar, y cada usuario lo descarga de `archive.mozilla.org`. Nuestro es solo lo demás:

| Archivo | Quién lo sirve | Descarga | En disco |
| --- | --- | --- | --- |
| `firefox-162.0.2.tar.xz` | Mozilla | 93,1 MB | 347,7 MB |
| `nautaz-engine-firefox-adapter-<V>-linux-x86_64.tar.gz`: `nautaz-firefox-executor`, aviso, licencias, SBOM y la ficha de Firefox | release de Nautaz | 0,7 MB | 1,9 MB |
| `nautaz-engine-firefox-<V>-linux-x86_64.engine.json` / `.signed.json` | release de Nautaz (solo el firmado) | — | — |

Nuestra firma también cubre el archivo de Mozilla: `latest.json` lleva su URL, tamaño y SHA-256, y el descriptor, cada archivo extraído con su hash. `packaging/engines/firefox.json` es la única fuente de esos datos, y `package_linux_engines.py`, `update_manifest.py` y el CI rechazan un archivo que no coincida. El archivo de Mozilla no trae texto de licencia suelto (va dentro de `omni.ja`): el descriptor lleva su dirección en `licenseUrl`, permitida solo en el *runtime* de un ejecutor, y el adaptador incluye el aviso.

**Cambiar la versión de Firefox:**

1. Descargar en una carpeta vacía el `.tar.xz` y, de `https://archive.mozilla.org/pub/firefox/releases/<versión>/`, `SHA256SUMS`, `SHA256SUMS.asc` y `KEY`.
2. Comprobar la firma con un llavero desechable: `gpg --homedir <carpeta 0700 vacía> --import KEY` y `gpg --homedir <la misma> --verify SHA256SUMS.asc SHA256SUMS`. Contrastar la huella con la que publica Mozilla en su [blog de seguridad](https://blog.mozilla.org/security/).
3. Comprobar que el SHA-256 del `.tar.xz` es el de la línea `linux-x86_64/en-US/firefox-<versión>.tar.xz`.
4. Escribir versión, URL, tamaño, SHA-256 y `buildId` (`BuildID` de `firefox/application.ini`) en `packaging/engines/firefox.json`.
5. `python3 -B scripts/firefox_pin.py check <archivo>`, `cargo test --locked -p nautaz-download -- --ignored` (lo descarga de Mozilla con el cliente de Nautaz) y los E2E `e2e_s3_firefox047.py`, `e2e_s3_engines_firefox047.py` y `e2e_s3_engines_firefox_ui.py`.

Firefox necesita GTK 3, ALSA y D-Bus en el sistema, aunque no abra ventana. El `.deb` los recomienda. Con `nautaz-base`, en Ubuntu 24.04 sin escritorio: `apt install libgtk-3-0t64 libasound2t64 libdbus-1-3 libx11-xcb1`.

Un cambio de Firefox solo llega a los usuarios con una versión nueva de Nautaz. Si Mozilla retirara el archivo, no se podría instalar Firefox hasta publicar otra; quien ya lo tiene no lo nota.

Compilada fuera del contenedor `ubuntu:20.04`, la base pide la glibc del equipo.

## SBOM y licencias

`scripts/third_party.py` usa solo `cargo metadata --locked --offline` (o con red si `NAUTAZ_SBOM_OFFLINE=0`) y la biblioteca estándar de Python 3.10:

- Inventario: cierre de dependencias **normales** del paquete `nautaz` para el target y las features; sin dependencias de build ni de desarrollo. Con `cef-engine,recording`: 149 crates.
- Componentes nativos añadidos a mano: CEF (versión de `cef_version.h`, sha1 de `archive.json`, sha256 de `libcef.so`), Chromium (licencias por componente en `CREDITS.html`) y, con `recording`, libvpx 1.16.0 y libwebm.
- `sbom`: CycloneDX 1.5 JSON con purl `pkg:cargo/...`, licencia SPDX, sha256 de `Cargo.lock` y grafo de dependencias; `serialNumber` UUIDv5 del contenido y `timestamp` de `SOURCE_DATE_EPOCH` (determinista: 159 componentes).
- `licenses`: tabla de crates (licencia, repositorio) y todos los ficheros `LICENSE*`/`COPYING*`/`NOTICE*` de cada crate, deduplicados (114 textos distintos; 5 crates no traen fichero y solo tienen el metadato SPDX), más la licencia BSD de CEF extraída de `include/cef_app.h`. Los textos de libvpx/libwebm y la nota MPL-2.0 de `webm`/`webm-sys` siguen en `THIRD_PARTY_NOTICES.md`.
- `check`: falla si un crate enviado no declara licencia (hoy 0).

La licencia del código propio no está definida en el repositorio (proyecto privado, `publish = false`); ver la sección de licencia del `README.md`.

## Política CVE

- Crates: `scripts/audit.sh` ejecuta `cargo deny check` (advisories RustSec, licencias permitidas, `bans`, `sources`) con `deny.toml`; el workflow `supply-chain` lo repite cada semana. Excepciones documentadas en `deny.toml` con motivo: `RUSTSEC-2026-0192` (`ttf-parser` sin mantenimiento, solo en la UI `desktop`, sin versión segura; revisar 2027-02-14) y la licencia `Ubuntu-font-1.0` de las fuentes de egui. `clipboard-win` 5.4.1 (yanked, solo Windows `desktop`) se actualizó a 5.4.3.
- Chromium/CEF: Cargo no ve dentro de `libcef.so`. El seguimiento es manual: avisos de seguridad de Chrome estable y releases de CEF para la rama 154. Propuesta de plazos (a fijar por el equipo): crítica ≤ 7 días, alta ≤ 30 días desde el release de CEF con el parche; cada subida de CEF pasa `cargo test`, `smoke-linux-package.sh`, `e2e_s3_linux.py` y `e2e_s3_update.py`, y se publica como actualización firmada con `minCompatibleVersion` para permitir rollback.

## Actualización firmada (F46)

Esta es la vía local (`update verify`/`apply`): los ficheros ya están en disco y `nautaz update` los verifica. La que descarga es `nautaz update install` ([spec 059](#latestjson-lo-que-instala-nautaz-spec-059)). No hay clave privada en el repositorio: los tests y el E2E generan claves desechables.

### Manifiesto y sobre firmado

```json
{
  "schema": "nautaz.update/v1",
  "product": "nautaz",
  "version": "0.2.0",
  "platform": "linux-x86_64",
  "artifact": { "url": "nautaz-0.2.0-linux-x86_64.tar.gz", "sha256": "<64 hex>", "size": 187605196 },
  "minCompatibleVersion": "0.1.0",
  "releasedAt": "opcional", "notes": "opcional"
}
```

El sobre `nautaz.update.signed/v1` lleva `keyId` (16 hex del sha256 de la clave pública), `payload` (base64 de los bytes exactos del manifiesto, sin canonicalizar JSON) y `signature`: ed25519 (`ed25519-dalek` 3.0.0, BSD-3-Clause, `verify_strict`) sobre `"nautaz.update.signed/v1\0" || payload`. Solo se parsea como manifiesto lo que cubre una firma válida, y con campos estrictos (`deny_unknown_fields`).

### Reglas

| Caso | Resultado |
| --- | --- |
| Firma de una clave no confiable / sobre alterado | `UNKNOWN_KEY` / `BAD_SIGNATURE` / `ENVELOPE_INVALID` |
| Tamaño o sha256 del artefacto distinto | `ARTIFACT_SIZE_MISMATCH` / `ARTIFACT_HASH_MISMATCH` |
| Plataforma distinta | `UPDATE_WRONG_PLATFORM` |
| Misma versión instalada | `upToDate` (no toca nada) |
| Versión más antigua, aunque esté firmada | `UPDATE_DOWNGRADE`: volver atrás solo con `rollback` a la instalación local anterior; un manifiesto viejo repetido no sirve para “actualizar” a una versión vulnerable |
| Instalada < `minCompatibleVersion` | `UPDATE_INCOMPATIBLE` (instalar antes una intermedia) |
| `VERSION` del bundle ≠ versión firmada | `ARTIFACT_VERSION_MISMATCH` |
| Enlaces simbólicos/duros o rutas fuera del bundle en el `tar.gz` | `ARTIFACT_LAYOUT_INVALID`; setuid/setgid nunca se restauran |
| Health check falla, expira o no existe | rollback automático, `UPDATE_ROLLED_BACK` (exit 1) |
| `rollback` manual | `previous` debe ser más antiguo que `current` y ≥ su `minCompatibleVersion` (`ROLLBACK_NOT_OLDER`, `ROLLBACK_INCOMPATIBLE`, `ROLLBACK_UNAVAILABLE`) |

`minCompatibleVersion` es la versión más antigua con la que la release comparte formato de perfil/estado: desde ella se puede actualizar y a ella se puede volver.

### Instalación lado a lado y rollback

```text
<root>/versions/<v>/          bundle extraído + .nautaz-update.json (manifiesto verificado)
<root>/current  -> versions/<v>
<root>/previous -> versions/<anterior>
<root>/.update.lock           un apply/rollback a la vez (UPDATE_BUSY; se recupera si el pid murió)
<root>/.update-journal.json   solo entre el swap y la decisión
```

`apply` verifica firma, artefacto y reglas **antes** de tocar nada; extrae en `versions/.staging-*`, renombra, escribe el diario, mueve `previous` y `current` de forma atómica (symlink + `rename`) y ejecuta el health check: por defecto `current/bin/nautaz-healthcheck` del bundle nuevo (`--health-cmd CMD` lo sustituye; `--no-health-check` lo omite de forma explícita; `--health-timeout-secs`, 120 por defecto, mata el grupo de procesos). Si pasa, borra las versiones que no son `current` ni `previous`; si no, restaura los dos enlaces y borra la versión nueva. Un diario huérfano (proceso muerto a mitad) bloquea `apply` con `UPDATE_INTERRUPTED` hasta `nautaz update rollback`, que lo deshace. El health check se ejecuta sin la entrada de `LD_LIBRARY_PATH` del bundle que lanza el `apply` (`NAUTAZ_LAUNCHER_LIB`), para que la versión nueva nunca cargue el `libcef.so` viejo.

```bash
nautaz update keygen --out ~/keys/nautaz-release                 # .key.json 0600 + .pub.json
nautaz update manifest --artifact dist/nautaz-0.2.0-linux-x86_64.tar.gz --version 0.2.0 \
    --min-compatible 0.1.0 --url https://example.invalid/nautaz-0.2.0-linux-x86_64.tar.gz --out m.json
nautaz update sign m.json --key ~/keys/nautaz-release.key.json --out nautaz-0.2.0.update.json
nautaz update verify nautaz-0.2.0.update.json dist/nautaz-0.2.0-linux-x86_64.tar.gz --pubkey ~/keys/nautaz-release.pub.json
nautaz update apply nautaz-0.2.0.update.json dist/nautaz-0.2.0-linux-x86_64.tar.gz \
    --pubkey ~/keys/nautaz-release.pub.json --root ~/.local/opt/nautaz
~/.local/opt/nautaz/current/bin/nautaz cli capabilities --socket ...
nautaz update rollback --root ~/.local/opt/nautaz
nautaz update status --root ~/.local/opt/nautaz
```

`--pubkey` acepta un fichero o base64 inline y se puede repetir (rotación de claves). Salida: una línea JSON en stdout; exit 0 éxito, 1 rechazo/fallo/rollback, 2 uso. El layout con symlinks es solo Unix (`UNSUPPORTED_PLATFORM` en Windows). Es para el bundle de usuario; el `.deb` se actualiza con apt.

## `latest.json`: lo que instala Nautaz (spec 059)

`https://nautaz.dev/latest.json` es un sobre firmado `nautaz.release.signed/v1` con el manifiesto `nautaz.release/v1`: versión, fecha, novedades, versión mínima compatible y, por archivo, nombre, URL, tamaño y SHA-256, también de los paquetes de Chromium y Firefox. Nautaz lo lee al arrancar y una vez al día, y no descarga nada más hasta que la persona lo aprueba. Solo acepta la firma de una clave compilada en `crates/nautaz-update/src/trusted.rs`. No es el `latest.json` del GitHub Release: ese es el [índice público](#latestjson-índice-público-de-descargas), sin firma, y nunca sirve para instalar. Para no confundirlos, el release adjunta el firmado como `latest.signed.json`, y la web lo publica como `latest.json`.

### Qué escribe cada uno

| Copia | Actualizar | Volver atrás |
| --- | --- | --- |
| Ligera o completa instalada con `update setup` | botón de la ventana o `nautaz update install` | `nautaz update rollback` |
| `.deb` | botón (el sistema pide permiso) o `nautaz update install`, sin `sudo` ([orden](#deb-sin-navegador-spec-055)) | `nautaz update rollback` da la orden exacta de `apt` |
| AppImage | botón o `nautaz update install`; se reemplaza en su sitio | `nautaz update rollback` |
| `tar.gz` extraído a mano | `<carpeta>/bin/nautaz update setup`, una vez | — |
| Windows, macOS o copia no reconocida | página de descarga | — |

```bash
nautaz update check                 # JSON; salida 100 si hay versión nueva, 0 si no, 1 si falla
nautaz update install [--yes]       # pide confirmación en la terminal
nautaz update auto-check off        # o NAUTAZ_NO_UPDATE_CHECK=1; con CI definido tampoco busca
nautaz update status
```

### Servidor con el paquete ligero

Con el usuario del servicio, sin root:

```bash
tar -xzf nautaz-base-<V>-linux-x86_64.tar.gz
nautaz-base-<V>-linux-x86_64/bin/nautaz update setup --yes      # ~/.local/share/nautaz/app y ~/.local/bin/nautaz
~/.local/bin/nautaz engines install chromium --yes
```

```ini
# ~/.config/systemd/user/nautaz.service
[Service]
ExecStart=%h/.local/bin/nautaz serve --headless --require-engine chromium
Restart=on-failure

[Install]
WantedBy=default.target
```

`loginctl enable-linger <usuario>` lo mantiene sin sesión abierta. `serve` anuncia la versión nueva en stderr y en `capabilities.update`, y no se reinicia solo: tras `nautaz update install` sigue con la versión anterior hasta `systemctl --user restart nautaz`. En una copia gestionada, una prueba en curso no se corta. El `.deb` cambia los archivos en disco al momento, así que conviene actualizarlo sin pruebas en marcha.

### Publicarlo

`release-linux.yml` lo hace en este orden:

1. **`package`** (PR y manual, sin la clave): el contenedor `ubuntu:20.04` compila también la base y el ejecutor de Firefox (`package-linux-container.sh --base-binary --firefox-executor`) y `package_linux_engines.py` escribe el `.deb`, la base, los adaptadores, el *runtime* de Chromium y los dos descriptores sin firmar. El archivo de Mozilla se descarga una vez por versión (`scripts/firefox_pin.py fetch`, en caché) y no se sube como artefacto. Comprueba glibc, instala los motores y abre páginas (`e2e_s3_engines055.py` y `e2e_s3_engines_firefox047.py --only local`, claves desechables) y prueba la base y el `.deb`, con y sin las bibliotecas recomendadas, en contenedores limpios 20.04, 22.04 y 24.04. El sandbox en 24.04 no se puede ver en el CI: [se prueba antes](#sandbox).
2. **`signing`** (solo manual sobre `develop`): ensaya la firma con el secreto real y descarta el resultado. Un secreto que no corresponde a la clave compilada falla aquí, antes de fusionar.
3. **`publish`** (solo `main`): `scripts/sign-release.sh` firma los dos descriptores, genera y firma `latest.signed.json`, lo verifica con la clave compilada y compara cada archivo; el de Mozilla, que no está en el release, con la ficha del repositorio. Sin el descriptor de Firefox no hay `latest.signed.json`. Después crea el GitHub Release. El *runtime* se sube siempre, aunque no cambie: su URL es la de esa versión. `.engine.json` no se publica.
4. **Web, a mano, cuando el release ya existe** (skill `nautaz-website`):

   ```bash
   gh release download v<V> -p latest.signed.json -O website/public/latest.json --clobber
   nautaz update verify-release website/public/latest.json
   (cd website && pnpm run deploy)
   ```

   Hasta este paso ninguna copia ve la versión nueva, y así nunca se anuncia un archivo que aún no existe.

El secreto `NAUTAZ_SIGNING_KEY` es el contenido del `.key.json`. Solo lo reciben los pasos de firma, que lo escriben en una carpeta temporal privada y la borran al terminar.

`--min-compatible` es `0.11.0` por defecto, la primera versión que se actualiza sola. **Rotar la clave:** publicar una versión que confíe en la antigua y en la nueva, y firmar con la nueva cuando los usuarios ya la tengan.

## Flujo de ramas y releases

**Push a `develop` no ejecuta nada; abrir PR `develop`→`main` ejecuta toda la validación y empaquetado; al fusionarlo se publica el release.**

1. El desarrollo diario va a `develop` (directo o con ramas de trabajo que se fusionan en `develop`). Ningún workflow se dispara con push a `develop` ni con PR hacia `develop`.
2. Antes de abrir el PR, subir la versión, escribir las notas de la versión en inglés y en español ([Notas de versión](#notas-de-versión-en-y-es)) y probar el paquete en local (abajo).
   - **El PR a `main` es solo para publicar un release.** Para validar en el CI sin publicar (por ejemplo, un arreglo de Windows o macOS), lanzar los workflows a mano sobre `develop`: `gh workflow run release-linux.yml --ref develop` (compila `package`, `windows` y `macos`; `publish` nunca corre fuera de un push a `main`), y `ci.yml` o `supply-chain.yml` igual. Resultado con `gh run list --workflow release-linux.yml -L 1`.
3. Abrir el PR `develop`→`main`. Se ejecutan todos los workflows (tabla de CI). `release-linux` falla si la rama de origen no es `develop` o si el tag `v<versión>` ya existe (versión sin subir). Los `.deb`/`.tar.gz`/`.AppImage` quedan como artefactos del workflow (14 días) para revisarlos; no se publica nada.
4. Al fusionar el PR, el push a `main` vuelve a compilar y empaquetar, y el job `publish` crea el GitHub Release `v<versión>` con el `.deb`, el `.tar.gz`, el `.AppImage`, sus `.sha256`, el SBOM (`nautaz-<V>-sbom.cdx.json`), el informe de licencias (`nautaz-<V>-THIRD_PARTY_LICENSES.md`) y, desde la spec 028, el instalador y el zip de Windows (obligatorios) y el `.dmg` de macOS (si su job terminó bien), sin firmar ([guía](release-windows-macos.md)). También sube `latest.json`, el índice público de descargas ([abajo](#latestjson-índice-público-de-descargas)). Las notas del release son la entrada de la versión en `CHANGELOG.md` (inglés) seguida de la de `CHANGELOG.es.md` (español), más un bloque de descargas, generadas con `scripts/release_notes.py`. Si el tag ya existe, falla sin publicar.

### Subir la versión

- **Qué número subir (convención mientras Nautaz sea 0.x, decidida el 2026-12-06):** funciones nuevas o cambios de comportamiento visibles → número del medio (`0.1.6` → `0.2.0`); solo correcciones → último número (`0.2.0` → `0.2.1`). El paso a `1.0.0` se decide aparte. El commit es `chore(release): bump version to X.Y.Z`. Reglas completas (tabla de decisión, formatos `/vN`, `minCompatibleVersion`, pre-releases): skill `.agents/skills/nautaz-versioning/SKILL.md`.
- La versión del release es la de `[package] version` del crate `nautaz` en el `Cargo.toml` raíz; el workflow la lee con `cargo metadata`, no está escrita en ningún workflow. Los crates de `crates/*` tienen su propia versión interna (`0.1.0`) y no cuentan.
- Tras editar `Cargo.toml`, actualizar `Cargo.lock` (`cargo check` o `cargo update -p nautaz --offline`) y commitear los dos: todo el CI usa `--locked`.

### Notas de versión (EN y ES)

Cada versión lleva notas escritas a mano en dos archivos con el formato [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), las mismas entradas en el mismo orden:

- `CHANGELOG.md`: inglés. `CHANGELOG.es.md`: español.
- Cabecera `## [X.Y.Z] - AAAA-MM-DD`, un párrafo de resumen y secciones `### Added`/`Changed`/`Fixed`/`Removed`/`Notes` (en español `### Añadido`/`Cambiado`/`Corregido`/`Eliminado`/`Notas`). Lo que se va fusionando en `develop` se apunta en `## [Unreleased]`; al subir la versión, esa sección pasa a `## [X.Y.Z] - fecha` y se deja otra `[Unreleased]` vacía.
- Solo lo que está implementado y verificado (specs cerradas, `README.md`, `AGENTS.md`); citar la spec. Windows y macOS siguen como vista previa mientras el motor responda `UNSUPPORTED_PLATFORM` (spec 034).
- Comprobar antes del PR: `python3 scripts/release_notes.py X.Y.Z --check`; vista previa del cuerpo del release: `python3 scripts/release_notes.py X.Y.Z --repo GustavoGutierrez/nautaz --latest-json`.

Es obligatorio: el job `version` de `release-linux` falla en el PR a `main` si falta la entrada `[X.Y.Z]` en cualquiera de los dos archivos (en `workflow_dispatch` solo avisa), y `publish` usa su salida como cuerpo del release (inglés primero, luego `## Español`). Para corregir las notas de un release ya publicado: `python3 scripts/release_notes.py X.Y.Z --repo GustavoGutierrez/nautaz --out /tmp/notes.md` y `gh release edit vX.Y.Z --notes-file /tmp/notes.md`.

### `latest.json`: índice público de descargas

Cada release lleva un asset `latest.json` (esquema `nautaz.latest/v1`), así que `https://github.com/GustavoGutierrez/nautaz/releases/latest/download/latest.json` siempre describe la última versión publicada. Lo escribe `scripts/release_manifest.py build` en el job `publish` a partir de los archivos de `dist/` (tamaño y SHA-256 calculados y contrastados con cada `.sha256`). Es la misma idea que el `latest.json` de Gafira, adaptada a los paquetes de Nautaz:

| Campo | Contenido |
| --- | --- |
| `schema`, `product`, `version`, `tag`, `published` | `nautaz.latest/v1`, `nautaz`, `0.3.0`, `v0.3.0`, fecha UTC ISO 8601 |
| `notes` | `release` (página del release, bilingüe), `en`/`es` (entrada de la versión en `CHANGELOG.md`/`CHANGELOG.es.md`) |
| `page` | `https://nautaz.dev/#download` |
| `platforms` | por sistema: `status` (`stable` en Linux, `preview` en Windows/macOS), `engine` y, en vista previa, `reason: UNSUPPORTED_PLATFORM` |
| `files[]` | `id` (`linux-deb-x86_64`, `linux-appimage-x86_64`, `linux-tar-x86_64`, `windows-setup-x64`, `windows-zip-x64`, `macos-dmg-arm64`), `os`, `arch`, `kind`, `name`, `url`, `size`, `sha256`, `recommended` (uno por sistema: `.deb`, instalador `.exe`, `.dmg`) y `status` |
| `extras[]` | SBOM y licencias, con la misma forma |

Relación con F46: **este `latest.json`, el del GitHub Release, no está firmado y nada se instala a partir de él.** Sirve a la sección de descargas de nautaz.dev y a quien quiera automatizar una descarga (que debe comprobar el SHA-256). Gafira firma su `latest.json` porque su app se actualiza con él; en Nautaz ese papel lo cumple el [`latest.json` firmado de nautaz.dev](#latestjson-lo-que-instala-nautaz-spec-059). El macOS es opcional (si su job falla, el `.dmg` no aparece); Linux y Windows son obligatorios.

Para un release ya publicado (la copia de respaldo de la web, `website/data/latest.fallback.json`): `python3 scripts/release_manifest.py github --tag vX.Y.Z --notes-ref main --repo GustavoGutierrez/nautaz --out website/data/latest.fallback.json` (lee los assets con `gh api`, incluido su `digest`). `python3 scripts/release_manifest.py check <archivo>` valida un `latest.json`. Pruebas: `python3 -B -m unittest discover -s scripts -p 'test_release_tools.py'` (las ejecuta el job `version`).

### Build local para probar antes del PR

```bash
scripts/build-local-linux.sh            # desktop,recording -> dist/, sin tocar git ni la versión
# El script imprime estas dos órdenes exactas y el sha256:
sudo apt install --reinstall ./dist/nautaz_<V>_amd64.deb
nautaz engines install --from dist/nautaz-engine-chromium-<V>-linux-x86_64.signed.json --pubkey target/local-engine-key/local.pub.json --yes
```

El `.deb` no lleva navegador y los motores publicados solo valen para versiones publicadas. Por eso el script empaqueta también Chromium y lo firma con una clave desechable de `target/local-engine-key`, que solo sirve con `--pubkey`.

Es un envoltorio de `scripts/package-linux.sh` y `scripts/package_linux_engines.py`; acepta `--features` y pasa el resto de opciones al primero (`--no-appimage`, `--no-strip`, `--cef-dir DIR`…). Solo se compila cuando se pide; ningún workflow lo ejecuta.

### CI

| Workflow | Disparadores | Jobs (checks) |
| --- | --- | --- |
| `ci.yml` | PR a `main`, manual | `checks` (fmt, clippy, pureza de crates, `cargo test`, `cef-check` + clippy de CEF/desktop, en un solo runner) |
| `supply-chain.yml` | PR a `main`, manual | `audit` (`cargo deny` + SBOM) |
| `libvpx-source-build.yml` | PR a `main` que toca `Cargo.lock`, `crates/nautaz-cef/**` o el propio workflow; manual | `source-build` (~11 min) |
| `release-linux.yml` | PR a `main`, push a `main` (fusión), manual | PR y manual: `version`, `package`, `windows`, `macos` (manual en `develop`: también `signing`; con `cargo test` nativo y smoke del motor; spec 028/034, [guía](release-windows-macos.md)). Push a `main`: solo `version` y `publish` |

- Ya no hay ejecuciones programadas: el escaneo semanal de avisos RustSec (`supply-chain`) y el build semanal de libvpx desde fuente **no se ejecutan solos**. Para ver avisos nuevos sin cambiar código, lanzarlos a mano (`gh workflow run supply-chain.yml --ref main`, o desde la pestaña Actions).
- **Cada release compila una sola vez.** Al fusionar, `publish` no recompila: busca el run `pull_request` de `release-linux` de la cabeza del PR, comprueba que `main` tiene exactamente ese árbol, espera a que termine si sigue en marcha (hasta ~170 min) y publica sus artefactos (retención 14 días). Exige `package` y `windows` en verde; **no cancelar el run de release del PR**: si se cancela o falla, relanzarlo y luego relanzar `publish`. Si `main` difiere de la cabeza del PR, falla sin publicar.
- Ya no existe `platforms.yml`: `cargo test` de Windows y macOS corre en los jobs `windows`/`macos` del release, y el de Linux en `checks`.
- `workflow_dispatch` de `release-linux` valida y empaqueta; solo publica con `prerelease: true` desde `develop` (pre-release `v<versión>-rc.<run>`, sin `latest.json`, y sin el `.deb` ni la base, que necesitan motores firmados de un release).
- Concurrencia: un push nuevo al mismo PR/rama cancela la ejecución anterior. El job `publish` tiene su propio grupo (`release-linux-publish`) sin cancelación: nunca se corta a mitad de publicar.
- Sin bucles: no hay disparador por tags; el tag lo crea `gh release create` con `GITHUB_TOKEN`, cuyos eventos no lanzan workflows. `contents: write` solo lo tiene el job `publish`.
- Features del bundle publicado: `RELEASE_FEATURES` en `release-linux.yml` (`desktop,recording`, igual que el build local).
- Job `package`: compila y empaqueta en `ubuntu:20.04` con `scripts/package-linux-container.sh` (caché `target/ubuntu2004`, aparte de la del host), comprueba `GLIBC_MAX` (2.31) con `scripts/check-glibc.sh` y ejecuta las pruebas en el host 22.04: smoke del paquete, `e2e_s3_linux.py`, `e2e_s3_update.py`, `healthcheck` del AppImage y contenedores 24.04/22.04/20.04. La reproducibilidad reempaqueta el mismo binario: el `tar.gz` en el mismo contenedor (`--no-build`) y el `.deb` con `--base-only`.
- Firma: `publish` y el ensayo `signing` usan el secreto `NAUTAZ_SIGNING_KEY` ([spec 059](#publicarlo)); los jobs de los PR nunca lo reciben. El manifiesto `nautaz.update/v1` (F46) sigue siendo manual con `--sign-key`. Nunca se commitean claves.
- `actionlint` (contenedor `rhysd/actionlint`, 1.7.12, incluye `shellcheck` de los bloques `run`) pasa en local.

### Protección de `main` (pendiente de aplicar; no la cambia ningún script)

Exige PR, los checks de arriba en verde y ninguna fusión ni push directo, también para administradores. `libvpx-source-build` no se incluye porque tiene filtro de rutas (si no se dispara, el check quedaría pendiente para siempre); el job `macos` del release no es obligatorio por el mismo motivo (`publish` no lo exige).

```bash
gh api -X PUT repos/GustavoGutierrez/nautaz/branches/main/protection \
  -H "Accept: application/vnd.github+json" --input - <<'JSON'
{
  "required_status_checks": {
    "strict": true,
    "checks": [
      {"context": "checks"},
      {"context": "audit"},
      {"context": "version"},
      {"context": "package"},
      {"context": "windows"}
    ]
  },
  "enforce_admins": true,
  "required_pull_request_reviews": {"required_approving_review_count": 0},
  "restrictions": null,
  "required_linear_history": false,
  "allow_force_pushes": false,
  "allow_deletions": false
}
JSON
```

Que el PR venga de `develop` lo comprueba el check requerido `version`; la protección de ramas de GitHub no puede restringir la rama de origen.

## Pendiente

- **F39**: sesión de escritorio completa X11 y Wayland en una Ubuntu limpia, con el diálogo real de `pkexec`. El perfil AppArmor, el sandbox y la actualización del `.deb` se prueban en [máquinas virtuales](#sandbox), con pantalla virtual.
- **Releases anteriores a `latest.json`**: la v0.1.5, la v0.2.0 y la v0.3.0 no tienen el asset `latest.json` (se añadió después); `releases/latest/download/latest.json` responde 404 hasta el siguiente release, y la web usa mientras tanto `website/data/latest.fallback.json`.
- **F46**: los manifiestos no caducan, por decisión, con el riesgo descrito en la [spec 059](../specs/059-actualizacion-con-aprobacion.md); migración de perfil entre versiones y equivalentes en Windows/macOS (instalador firmado, sin symlinks).
- **Reproducibilidad** del binario entre máquinas (`--remap-path-prefix`) y del `.deb` con otra versión de `dpkg-deb`.
- **CI**: ninguna ejecución todavía; Windows/macOS, `source-build` de libvpx y el job de release solo tendrán evidencia tras el primer PR `develop`→`main` (y `publish`, tras su fusión).
- Windows/macOS: los paquetes se compilan en el CI de release desde la [spec 028](../specs/done/028-windows-y-macos.md) ([guía](release-windows-macos.md)); ejecución real, firma y notarización (F40/F41) siguen bloqueadas por máquinas y certificados ([spec 034](../specs/backlog/034-windows-y-macos-ejecucion-y-firma.md)).
