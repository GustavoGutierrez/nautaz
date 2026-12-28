# 055 — Instalador ligero y motor separado

> **Estado:** in-progress — 2026-12-27 — orden aprobado por el usuario; en curso el nivel 1 en Linux: hechos el ejecutable base, que ya abre su propia ventana (E15), y Chromium como paquete instalado desde un archivo local. 2026-12-28 — hecho en Linux el `.deb` ligero (E16–E18) y medido el sandbox en máquinas virtuales de Ubuntu 24.04 y 22.04 ([evidencia](#evidencia-del-deb-ligero-2026-12-28)); con ello quedan la parte (b) de la fase 0 y E09. La parte (c), el nivel 2 y D2 siguen abiertos. Sin publicar. **Publicado en la 0.12.0 (2026-12-28).** Comprobado con los archivos publicados: el `.deb` 0.11.0 pasa a la 0.12.0 con `sudo nautaz update install` en un contenedor de Ubuntu 24.04 y, tras `nautaz engines install chromium firefox`, los dos motores abren una página.

> **Principio (decisión del usuario, 2026-12-27):** los cuatro motores son opcionales y Nautaz se inicia sin ninguno ([057](057-nautaz-sin-motor.md)). Chromium es el recomendado, nunca una dependencia obligatoria del núcleo.

## Problema y resultado esperado

El paquete de Nautaz incluye siempre el runtime de CEF. En la 0.10.0 para Linux, el `tar.gz` pesa 205 MB; el mismo árbol reempaquetado sin los archivos de CEF pesa 22,7 MB (medido el 2026-12-27). Quien solo usa la CLI, MCP o Gherkin contra un Nautaz ya en marcha descarga un motor que no ejecuta, y cada actualización vuelve a bajarlo aunque CEF no cambie.

Resultado esperado: un paquete base ligero, un motor que el usuario instala, elige y borra por separado, y un límite entre Nautaz y su motor que permita añadir otros (Firefox, WebKit y Servo, [047](047-firefox-webkit.md)) mediante el gestor común de la [056](056-gestor-de-motores.md), sin tocar el núcleo. Debe funcionar igual en escritorio y en servidor sin pantalla.

La primera instalación con motor descarga en total un tamaño parecido al actual: el ahorro está en las instalaciones sin motor y en las actualizaciones que no cambian CEF.

## Punto de partida

- El binario con `cef-engine` enlaza `libcef.so` (`NEEDED`): sin ella, el cargador del sistema falla antes de `main` y no se puede mostrar ningún aviso.
- El lanzador `bin/nautaz` de Linux es un script que fija `LD_LIBRARY_PATH` a `lib/nautaz` y ejecuta el binario real.
- El build sin features ya funciona sin CEF: CLI, MCP y Gherkin, y `ENGINE_UNAVAILABLE` para los espacios.
- El daemon depende del puerto `BrowserEngine` (`crates/nautaz-runtime/src/engine.rs`). La ventana no: `nautaz-desktop` nombra `nautaz_cef` en 36 líneas y lee `Surface`/`Shared` en memoria.
- En Windows, `nautaz.exe` y `nautaz-cli.exe` son el bootstrap de CEF renombrado y cargan `nautaz.dll`. En macOS, el framework vive dentro de `Nautaz.app`.
- `nautaz-update` verifica manifiestos ed25519 y no abre conexiones, por diseño. El canal firmado de producción sigue pendiente en la [048](backlog/048-seguimiento-linux-release-y-benchmark.md).

## Alcance / no alcance

**Alcance** (el gestor, el catálogo y la descarga genéricos son de la 056; aquí se exige que funcionen con Chromium): paquete base sin runtime CEF, paquete de motor versionado, comando `nautaz engines`, primer arranque sin motor, actualización por separado, sandbox de Linux con el motor fuera del paquete, ventana independiente de CEF en el código, y el estudio del motor en otro proceso.

**No alcance:** imágenes Docker (aplazadas por decisión del usuario, 2026-12-27; la idea es `core`, una por motor y `all`, y exigiría un perfil seccomp propio porque el de Docker bloquea el sandbox de Chromium); integrar Firefox, WebKit o Servo (047); usar el Chrome instalado en el sistema; firma de código y notarización (034); retirar el paquete completo; `--no-sandbox` o cualquier rebaja de la seguridad de Chromium; descargar un motor sin una acción explícita del usuario.

## Diseño propuesto

La separación se hace en dos niveles independientes, para que el instalador ligero no espere al cambio de mayor riesgo.

**Nivel 1: runtime separado en disco.** Un ejecutable `nautaz` sin CEF atiende CLI, MCP, Gherkin, `doctor` y `engines`. Sin motor, `serve` y la ventana se ejecutan en la propia base. Con Chromium instalado, ejecuta el binario actual, que sigue enlazado con CEF, con ese runtime. El motor continúa en el mismo proceso que la ventana: no cambia el dibujo ni el rendimiento. El binario enlazado con CEF pertenece al paquete de Chromium, no a la base.

La ventana deja de depender de CEF en el código en cualquier caso: `nautaz-desktop` usa un puerto de superficie y el paquete de Chromium aporta su implementación. Así la base abre su propia ventana sin Chromium.

**Nivel 2: motor en otro proceso.** El daemon y la ventana hablan con `nautaz-engine-cef` por un canal local versionado, con los fotogramas en memoria compartida. Es lo que permite mezclar motores en una misma ventana. Solo se implementa si el spike cumple los umbrales de E10.

Un motor instalado ocupa una carpeta por identidad (`<motor>-<versión>-<plataforma>`), con un descriptor `nautaz.engine/v1`, compartido con la 056: motor, versión exacta, plataforma, versión del contrato, lista de archivos con sha256, licencias y procedencia. Las carpetas no se modifican tras instalarse.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| E01 | Paquete base ligero | El `tar.gz` base de Linux no contiene archivos de CEF y pesa ≤ 35 MB. El paquete completo se sigue publicando |
| E02 | La base funciona sin motor | En un sistema limpio sin motor, `nautaz --version`, `cli`, `mcp`, `gherkin --dry-run`, `doctor` y `engines` funcionan. `serve` y la ventana arrancan sin motor (057, N01) y solo fallan las peticiones que lo necesitan, con `ENGINE_NOT_INSTALLED` y el comando que lo resuelve; nunca aparece un error del cargador |
| E03 | Gestión del motor | Chromium se instala, verifica y borra con `nautaz engines` (056, M12 y M13). `install` muestra antes el tamaño de descarga y en disco. `remove` rechaza un motor en uso con `ENGINE_IN_USE` |
| E04 | Integridad | Con el paquete real de Chromium se cumplen M08 y M09 de la 056: se verifican firma, sha256 y tamaño antes de instalar. Una descarga alterada, truncada o con rutas fuera de su carpeta se rechaza sin dejar un motor utilizable. La instalación es atómica |
| E05 | Compatibilidad | Cada Nautaz declara la versión exacta de motor que admite. Otra versión da `ENGINE_VERSION_MISMATCH` con ambas versiones, sin arrancar CEF |
| E06 | Consentimiento | Nada se descarga sin una orden: `engines install` o el botón de la ventana. En servidor o CI nunca se pregunta; `serve --require-engine` falla de inmediato si falta |
| E07 | Sin red | `install --from` funciona sin conexión con el mismo paquete publicado. Se respetan `HTTPS_PROXY`/`NO_PROXY`. Una descarga interrumpida se reanuda o reinicia sin corromper el resultado |
| E08 | Actualización separada | Actualizar Nautaz sin cambiar CEF no descarga el motor. Si cambia, conserva el anterior hasta que el nuevo pasa la comprobación de salud, y el rollback recupera la pareja que funcionaba |
| E09 | Sandbox de Linux | El motor separado arranca con sandbox activo en Ubuntu 22.04 y 24.04, tanto en instalación por usuario como del sistema. Si el sistema lo impide, se explica cómo resolverlo; nunca se arranca sin sandbox |
| E10 | Motor en otro proceso (nivel 2) | Decisión registrada con las medidas de la fase 0. Para implementarlo: con 4 espacios animados, p95 del intervalo entre frames ≤ 10 % peor que en el mismo proceso, latencia de entrada ≤ 1 frame adicional y CPU total ≤ 15 % más |
| E15 | Ventana sin Chromium | `nautaz-desktop` no depende de `nautaz-cef`. La ventana base abre, muestra Ajustes y «Motores web» y gestiona motores sin CEF en el sistema (056, M17). La ventana con Chromium conserva las funciones y el rendimiento actuales |
| E11 | Capacidades por motor | `capabilities` informa motor, versión, origen y comandos admitidos. Un comando no admitido da un error tipado y nunca cambia de motor en silencio |
| E12 | Primer arranque en la ventana | Sin motor, la ventana ofrece «Instalar Chromium (recomendado)», «Elegir otro motor», «Usar un archivo» y «Ahora no», con tamaño, progreso, cancelación y error recuperable, en ES/EN y ambos temas |
| E13 | Servidor | El flujo completo funciona sin `DISPLAY`, sin D-Bus y sin entrada interactiva, con la carpeta de motores configurable. |
| E14 | Licencias | El paquete de motor incluye `CREDITS.html`, avisos y SBOM propios; los de la base describen solo la base |

## Decisiones abiertas

| ID | Decisión | Propuesta |
| --- | --- | --- |
| D1 | Variante por defecto en la web | **Decidida (2026-12-28):** la ligera. El `.deb` principal es el ligero desde la versión que incluya Firefox, y no hay `.deb` completo ([detalle](#deb-ligero-decisión-del-2026-12-28)) |
| D2 | Alojamiento del motor | Publicar el runtime ya recortado en GitHub Releases, con una etiqueta por versión de CEF y reutilizable entre versiones de Nautaz. La distribución oficial de CEF es mucho mayor sin recortar (`libcef.so`: 1,4 GB frente a 465 MB) |
| D3 | Ventana de la base | **Decidida por el principio:** ventana egui sin CEF. Si supera el tamaño de E01, se revisa el límite, no la independencia |
| D5 | Dividir el paquete de Chromium en dos componentes, para cumplir E08 en el nivel 1 | Propuesta: runtime de CEF (~183 MB, cambia solo con la versión de CEF) y ejecutable de Nautaz con CEF (22,6 MB, cambia con cada versión). Una actualización sin cambio de CEF bajaría unos 32 MB con la base, en vez de unos 215 MB (medido el 2026-12-27 con los paquetes 0.10.0). **Decidida por el usuario (2026-12-27): se divide antes de publicar el formato.** Hecho el mismo día: 32,1 MB en vez de 214,9 MB |

## Fases

0. **Spike en Linux, sin publicar nada.** (a) Ejecutar el binario actual con el runtime en otra carpeta y comprobar de dónde lee CEF `icudtl.dat`, los `.pak`, `locales` y `chrome-sandbox`. (b) Repetirlo en Ubuntu 24.04 con la restricción de AppArmor activa. (c) Prototipo de fotogramas por memoria compartida y medición de E10 con `bench/desktop_render.py`. Resultado: seguir, ajustar o descartar cada nivel.
1. **Nivel 1 en Linux** (junto con las fases 2–4 de la 056): ejecutable base, `nautaz engines`, descriptor, `tar.gz` ligero y servidor (E01–E09, E11, E13, E14).
2. **Ventana y `.deb`:** puerto de superficie en `nautaz-desktop` (E15) y primer arranque (E12). El `.deb` ligero no lleva motor: cada usuario lo instala en su carpeta y hereda el perfil de AppArmor del paquete ([evidencia](#evidencia-del-deb-ligero-2026-12-28)).
3. **Windows:** ejecutable base propio y bootstrap de CEF dentro del paquete de motor, manteniendo la comprobación de versión. Requiere prueba en una máquina real.
4. **macOS:** estudiar un `.app` base y un motor aparte. Mientras no se resuelvan firma, notarización y helpers (034), solo se publica el paquete completo.
5. **Nivel 2**, solo si E10 lo aprueba: mover CEF a su proceso detrás del mismo puerto de superficie. Si crece, pasa a una spec propia.

### `.deb` ligero: decisión del 2026-12-28

El usuario decidió que el `.deb` principal sea el ligero, en la misma versión que Firefox, y descartó mantener un `.deb` completo (`nautaz-full`): Nautaz es un navegador para agentes y siempre tiene red. Esto sustituye a la parte de E01 que mantenía el paquete completo, solo para el `.deb`. El `tar.gz` completo, el AppImage, Windows y macOS no cambian en esa versión.

| ID | Requisito | Criterio verificable |
| --- | --- | --- |
| E16 | `.deb` sin motor | `nautaz_<V>_amd64.deb` no contiene archivos de CEF, pesa ≤ 35 MB y sus dependencias no incluyen las que solo necesita Chromium sin avisar al instalar el motor |
| E17 | Actualizar desde un `.deb` completo | Al pasar de la 0.10.0 o la 0.11.0, por `apt` o con el actualizador, se conservan configuración, perfiles y rutas (`/usr/bin/nautaz`, `/opt/nautaz`). La ventana ofrece instalar Chromium y `serve`, `cli` y `mcp` responden `ENGINE_NOT_INSTALLED` con la orden exacta. Las notas de la versión, la web (descarga, instalación, actualizaciones) y la skill `nautaz-browser` lo explican, y se publican con esa versión, no antes |
| E18 | Sandbox con el `.deb` ligero | Chromium instalado aparte arranca con sandbox en Ubuntu 22.04 y 24.04 (E09). Se comprueba en una 24.04 real o en una máquina virtual: un contenedor no reproduce la restricción de AppArmor. No se publica sin esta prueba |

### Resultados del spike

**2026-12-27, parte (a), Ubuntu 22.04, binario de la 0.10.0 sin recompilar.** Con el ejecutable (55 MB) y el runtime de CEF (543 MB en disco) en carpetas distintas y solo `LD_LIBRARY_PATH` apuntando a la segunda:

- Funcionan `serve --headless`, crear espacio, navegar, leer texto, capturar y cerrar (salida 0).
- El proceso principal carga `libcef.so`, `icudtl.dat`, los `.pak` y `locales` desde la carpeta del motor, sin configuración adicional.
- Sin la carpeta del motor, ni `--version` arranca (salida 127, error del cargador): confirma que hace falta un ejecutable base sin CEF.
- Al ejecutarse apareció una carpeta `extensions` junto al ejecutable. Hay que averiguar quién la crea: la carpeta de un motor debe ser inmutable.

**Pendiente:** confirmar el sandbox de los renderers y de dónde se toma `chrome-sandbox`, la ventana, la parte (b) en Ubuntu 24.04 y la parte (c).

**2026-12-27, resto de la parte (a), Ubuntu 22.04, mismo binario en ambos paquetes.** `strace` y `/proc` sobre el paquete completo y sobre el motor instalado aparte:

- **`extensions`:** la crea Chromium al arrancar, con un `mkdir` junto a su ejecutable; ocurre igual en el paquete completo. El build instalado es de solo lectura, así que el `mkdir` falla sin consecuencias.
- **`chrome-sandbox`:** con el ejecutable y `libcef.so` en la misma carpeta no se distinguía cuál de los dos manda. Medido después con carpetas distintas: Chromium lo busca junto a `libcef.so`, igual que los `.pak`, `icudtl.dat` y `locales`, y no mira junto al ejecutable. No hacen falta enlaces. No es setuid y no se ejecuta: usa user namespaces. Sin ellos (simulado con `max_user_namespaces=0`) aborta con el mismo mensaje en los dos repartos; nunca arranca sin sandbox.
- **Renderers:** idénticos en los dos repartos: seccomp en modo 2, `NoNewPrivs`, sin capacidades y namespaces propios de usuario, PID y red.

## Evidencia del nivel 1 (2026-12-27, Ubuntu 22.04)

**Hecho, sin publicar:** E01 (salvo publicar), E02, E04 desde archivo, E05, E08, E13 y E14, y E03 y E07 en lo que no depende de la red. Código en `crates/nautaz-engines`, `src/entry.rs` y `scripts/package_linux_engines.py`; uso en `docs/release-linux.md`.

| Paquete (0.10.0) | Descarga | En disco |
| --- | --- | --- |
| Base (con ventana) | 17,6 MB | 45,5 MB |
| Adaptador (Nautaz enlazado con CEF) | 23,1 MB | 58,6 MB |
| *Runtime* (archivos de CEF) | 182,8 MB | 576,8 MB |
| **Primera instalación** | 223,4 MB | 680,9 MB |
| **Actualizar solo Nautaz** (base y adaptador) | 40,7 MB | 58,6 MB más mientras se conserva el adaptador anterior |

- `cargo test --locked`: 1371 pruebas. `e2e_s3_engines055.py` con paquetes reales y claves desechables: 87/0/0; con la ventana (`--window`): 89/0/0. `e2e_s3_no_engine057.py`: 54/0/0.
- `e2e_s2.py --headless`: 171/171 con el motor aparte y con el paquete completo. En ejecuciones repetidas falló a veces un paso (`focus.after` vacío tras un clic); un bucle dedicado lo reproduce igual en los dos repartos (137 de 600 y 144 de 600), así que no lo causa la separación. Con el motor dividido en dos piezas: 19 de 20 ejecuciones en verde, y 19 de 20 con el paquete completo; las dos fallan en ese mismo paso. Queda como C4 en la [058](058-cierre-motores-opcionales.md).
- El ejecutable base no enlaza `libcef.so` (`ldd`, `readelf`) y su SBOM no contiene CEF ni Chromium.
- Las cifras de esta lista son del ejecutable base sin ventana (9,4 MB de descarga); la tabla ya incluye la ventana.

**Precisiones sobre los requisitos**

- **E08 se cumple en el nivel 1 con el motor dividido (D5).** Lo que no cambia y no se descarga es el *runtime*. El adaptador, de 22,7 MB, sí cambia con cada Nautaz, porque contiene su núcleo enlazado con CEF; evitarlo exige el nivel 2.
- **E02** cita `nautaz --version`, que no existe como opción.

**Evidencia de E08**

- **Una versión posterior real:** Nautaz 0.10.1, compilada desde una copia de este código en la que solo cambian la versión y la fecha. Su *runtime* es el mismo archivo que el de la 0.10.0, byte a byte.
- **Actualización:** con la base 0.10.1 y sin el archivo del *runtime* se instala solo el adaptador, mientras el motor 0.10.0 sigue abierto. Los inodos y las fechas de todos los archivos del *runtime* no cambian, y se guarda una sola vez.
- **Pareja exacta:** el adaptador sin su *runtime* da `ENGINE_RUNTIME_MISSING`. También con otro *runtime* de la misma versión firmado con la misma clave: se compara el contenido, no la versión.
- **Fallos:** un corte al extraer o al probar, y un adaptador que no arranca, conservan la pareja activa.
- **Vuelta atrás:** `engines rollback` vuelve a la pareja anterior de la misma versión de Nautaz. Al volver a la base 0.10.0, esta usa su propia pareja sin más pasos.
- **Límite:** si el CEF cambia entre dos versiones, se conservan dos *runtimes* (unos 577 MB más) mientras la pareja anterior siga guardada.

**Pendiente:** nivel 2 (E10).

### Ventana sin Chromium: E15 (2026-12-27)

- **Límite en el código:** `nautaz-desktop` ya no depende de `nautaz-cef`, tampoco de forma transitiva (`tests/architecture.rs`). Usa el puerto `WindowEngine` de `nautaz-runtime`, que implementan `nautaz-cef` y `NoEngine`. Detalle y motivos en `docs/arquitectura/01-arquitectura-objetivo.md`, §5.
- **Base con ventana:** la feature `window` compila la ventana sin CEF. La descarga sube de 9,4 a 17,6 MB, por debajo de los 35 MB de E01.
- **Servidor:** el ejecutable solo pide `libc`, `libm`, `libgcc_s` y el cargador (`readelf`). `serve`, `cli`, `mcp` y `engines` funcionan sin `DISPLAY` y `strace` no ve abrir ninguna otra biblioteca. Sin subcomando ni pantalla termina con `DISPLAY_REQUIRED` y salida 1. `--service` sin motor conserva el diagnóstico por stdin, igual que el build por defecto.
- **E12, en parte:** instalar desde un archivo, con tamaño, fases y error recuperable. Desde la [059](059-actualizacion-con-aprobacion.md), «Instalar Chromium» lo descarga con progreso y cancelar (E06, E07; una descarga cortada empieza de nuevo).
- **Reinicio:** al reiniciar desde un motor se cierran los procesos auxiliares de Chromium antes del `exec`; sin eso quedaban dos zombis mientras durase la ventana nueva.
- **Coste de pintado:** sin diferencia apreciable. Seis pasadas por binario con `bench/desktop_render.py --animated 4`, antes y después del puerto: 59,9 y 59,5 fps en reposo, 0,92 ms de subida por fotograma en ambos y unas 120 subidas por segundo. Al redimensionar, 45 fps de mediana en ambos, con mucha variación (32–62).
- **Regresiones:** `e2e_s3_engines055.py --window` 74/0/1 (el GAP pide `--next`), `e2e_s3_no_engine057.py` 54/0/0, `e2e_s2.py --headless`, `e2e_s2_mcp.py --headless` y nueve E2E de ventana en verde. Windows, solo comprobación de tipos con `cargo xwin check`: por defecto, `window` y `cef-check,desktop`. macOS no se ha compilado.

## Evidencia del `.deb` ligero (2026-12-28)

Máquinas virtuales con la imagen oficial de Ubuntu (`examples/e2e_s3_deb_vm055.py`): 24.04 con kernel 6.8 y la restricción de AppArmor activa, y 22.04 con kernel 5.15. Paquetes con claves desechables; los `.deb` completos son los publicados de la 0.10.0 y la 0.11.0.

### Sandbox en Ubuntu 24.04: antes y después

Leído de `/proc` en cada proceso, con una página abierta:

| | Antes: motor en la carpeta del usuario, sin perfil | Con el perfil del `.deb` ligero |
| --- | --- | --- |
| Chromium | no arranca: el kernel niega el *user namespace* y Chromium aborta | *namespaces* propios de usuario, PID y red, `chroot`, seccomp en modo 2, `NoNewPrivs`, sin capacidades |
| Firefox | arranca con menos aislamiento y **sin avisar**: seccomp y `NoNewPrivs`, pero sin *namespaces* ni `chroot` (`hasUserNamespaces: false`; el nivel sigue siendo 6) | *namespaces* propios de usuario y red, `chroot` y seccomp |
| Etiqueta de AppArmor | `unconfined` | `nautaz (unconfined)` en todos los procesos |

Con el perfil, el resultado es el mismo que en 22.04, donde no hace falta ninguno.

### Opciones comparadas

| Opción | Resultado |
| --- | --- |
| A. Perfil sobre la ruta de los motores en la carpeta de cada usuario | Funciona. **Descartada:** da `userns` a cualquier programa que se deje en esa ruta |
| **B. Perfil sobre `/opt/nautaz/bin/nautaz`, heredado en el `exec`** | Funciona con los dos motores, también con `apparmor_restrict_unprivileged_unconfined=1`. **Elegida:** es la más estrecha de las que funcionan, porque solo nombra un archivo que únicamente root puede cambiar |
| C. `chrome-sandbox` setuid en `/opt/nautaz` (`CHROME_DEVEL_SANDBOX`) | No funciona con esta versión de CEF, y a Firefox no le sirve |

**Qué concede B:** `userns` a Nautaz y a todo lo que abra, incluido un motor firmado con otra clave que la persona acepte con `--pubkey`. El perfil de la 0.11.0 concedía lo mismo. Una 24.04 recién instalada ya lo permite a cualquier programa con `aa-exec -p chrome -- unshare -Urn`. No se cambia ningún `sysctl` ni se desactiva ningún sandbox.

**Sin perfil** (el `tar.gz` ligero en 24.04): Chromium se rechaza antes de descargar, con `ENGINE_SANDBOX_UNAVAILABLE` y la solución (el `.deb`). Firefox se instala, y un aviso dice que está menos aislado.

### Resultados

| Prueba | Resultado |
| --- | --- |
| `e2e_s3_deb_vm055.py`, 24.04 | 65/0 |
| `e2e_s3_deb_vm055.py`, 22.04 | 66/0 |
| `smoke-linux-docker.sh` en 20.04, 22.04 y 24.04 limpios, con y sin `Recommends`, Chromium y Firefox | 11/0 en cada uno |
| Regresiones: `updates059` (ligera, base, completa y AppImage simulado), `updates_ui`, `engines055`, `engines_firefox047`, `engines_ui`, `no_engine057` | 70/0, 25/0, 88/0, 84/0, 53/0, 54/0 |
| `e2e_s3_updates_deb059.py`: el actualizador de la 0.11.0 pasa al `.deb` ligero | 20/0 |

- **E16.** 18,6 MB frente a 206,6 MB del `.deb` completo 0.11.0. `Depends` son diez bibliotecas (C y X11/Wayland/xkb). Las de Chromium y Firefox van en `Recommends`: ponerlas en `Depends` obligaría a un servidor a instalar hasta 113 MB aunque no use ese motor. Sin ellas, la instalación de cada motor las nombra todas. Cifras por sistema en `docs/release-linux.md`.
- **E17.** Desde la 0.10.0 y la 0.11.0 con `apt`, y desde la 0.11.0 con su propio actualizador: ajustes y perfil idénticos, ningún archivo de CEF en `/opt/nautaz`, un solo perfil de AppArmor, y `serve`, `cli` y `mcp` responden con la orden exacta. Volver al paquete completo funciona. `remove` y `purge` no tocan la carpeta del usuario.
- **Actualizar con motores.** Todo se descarga, se verifica y se prueba antes de pedir permiso, motores incluidos ([orden](../docs/release-linux.md#deb-sin-navegador-spec-055)). Con cortes al probar, al instalar el motor y justo antes de sustituir el paquete, la versión en uso sigue abriendo páginas. Con `apt` a mano, `ENGINE_VERSION_MISMATCH` da la orden, que baja solo el adaptador. Root no escribió nada en la carpeta del usuario.

**Límites**

- El diálogo de contraseña de `pkexec` no se ha visto: en la máquina virtual una regla de polkit lo sustituye, y la ventana corre en una pantalla virtual.
- Sin helper setuid, un sistema con `kernel.unprivileged_userns_clone=0` no puede usar Chromium desde el `.deb`. Allí queda el `tar.gz` completo con `install-sandbox.sh`.
- La ventana de la 0.11.0 no puede avisar del cambio antes de actualizar, porque ya está publicada: lo dicen las notas de la versión.
- La pareja anterior de cada motor ocupa disco hasta la siguiente actualización.

## TDD

Casos que deben fallar primero:

1. Descriptor `nautaz.engine/v1` y selección: ninguno, uno compatible, solo incompatibles y carpeta incompleta (E02, E05).
2. Pareja Nautaz/motor en actualización y rollback; se conservan el motor actual y el anterior (E08).
3. Sin terminal y sin motor: ninguna pregunta ni acceso a red (E06, E13). El arranque con cero motores se prueba en la 057.
4. `tests/architecture.rs`: ni el ejecutable base ni `nautaz-desktop` dependen de `nautaz-cef` (E15).

Firma, catálogo, extracción, cortes y borrado se prueban en la 056.

## Evidencia esperada

- En un sistema limpio y sin red, el paquete completo abre contenido local y el ligero informa de que falta el motor. El inventario de ambos confirma que no llevan Firefox, WebKit ni Servo.
- Tabla de tamaños de descarga y en disco: completa, base y motor, por plataforma.
- E2E nuevo contra un servidor HTTP local: instalar, verificar, arrancar, navegar, actualizar solo la base, rollback y borrar; variantes con archivo alterado y corte a mitad de descarga.
- `e2e_s2.py --headless`, `e2e_s3_linux.py` y `smoke.py` con el motor separado, sin regresiones frente al paquete completo.
- Smoke en contenedores Ubuntu limpios y en una máquina 24.04 real para el sandbox: los contenedores no reproducen la restricción de AppArmor.
- Resultados de E10 con el entorno y todas las corridas.

## Dependencias y riesgos

- **Sandbox (alto):** un motor en la carpeta del usuario no puede llevar `chrome-sandbox` setuid, y el perfil AppArmor actual apunta a `/opt/nautaz`. Resuelto con el perfil del `.deb` ([evidencia](#evidencia-del-deb-ligero-2026-12-28)); sin administrador, en 24.04 Chromium no es viable.
- **Cadena de suministro (alto):** descargar código ejecutable exige una clave de firma de producción y un procedimiento de rotación, resueltos en la [059](059-actualizacion-con-aprobacion.md); falta firmar en CI.
- **Seguridad de Chromium:** el usuario puede quedarse con un motor antiguo. Nautaz solo arranca la versión que declara, por lo que actualizar la base debe avisar de la descarga pendiente.
- **Rendimiento (nivel 2):** un espacio de 1280×800 produce unos 4 MB por fotograma; cuatro a 30 fps son unos 490 MB/s. Hace falta memoria compartida, no copiar por el socket.
- **Más combinaciones que probar:** paquete completo y ligero en tres sistemas. El CI debe reutilizar la misma compilación para ambas variantes.
- **Windows y macOS:** dependen de las máquinas y certificados de la 034.
