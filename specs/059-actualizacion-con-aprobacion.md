# 059 — Actualización de Nautaz con aprobación

> **Estado:** in-progress — 2026-12-27 — hecha y probada en Linux x86_64 con claves y servidor de prueba, en la ventana y sin ella ([Evidencia](#evidencia-2026-12-27)). Entra en la 0.11.0. Cubre la publicación del canal F46 de la [048](backlog/048-seguimiento-linux-release-y-benchmark.md). **A11 cumplido (2026-12-28):** la 0.11.0 y la 0.12.0 se firmaron y publicaron desde el CI, y nautaz.dev sirve su `latest.json`. Actualización real entre dos versiones publicadas: `.deb` (contenedor, `sudo`) y copia ligera gestionada con Chromium (43 MB, solo base y adaptador), con `rollback` y vuelta a la 0.12.0. Sigue sin probarse el diálogo real de `pkexec` y el AppImage real.

## Objetivo

Que Nautaz detecte que hay una versión nueva y la instale cuando el usuario la apruebe, en la ventana y en un servidor sin pantalla, sin perder ajustes, perfiles, motores ni proyectos.

## Punto de partida

- **Gafira (spec 131, probada con AppImage):** manifiesto firmado en `https://gafira.com/latest.json`, clave pública dentro de la app, tarjeta de aviso, descarga verificada e instalación según el tipo de copia. Se toma ese diseño y su experiencia de uso.
- **Nautaz ya tiene** la firma ed25519, las reglas de versión, la comprobación de salud y el rollback en `nautaz-update` (F46), todo sin red, y un `latest.json` **sin firmar** en GitHub Releases que alimenta la web.
- **Falta** el manifiesto firmado y publicado, la descarga, el aviso y la instalación por tipo de copia.
- **Diferencia con Gafira:** Nautaz base y su motor van emparejados. Actualizar solo la base dejaría Chromium sin poder arrancar (`ENGINE_VERSION_MISMATCH`).

## Alcance / no alcance

**Alcance:** comprobar, avisar, aprobar, descargar, instalar, reiniciar y volver atrás; ventana, CLI y servicio; publicación de `latest.json` en nautaz.dev.

**No alcance:** instalar sin aprobación; descargas diferenciales; canal beta; actualizar motores por separado desde un catálogo (056, M10); instalar en Windows y macOS, donde de momento se abre la página de descarga (034); certificados de Windows y notarización de macOS (034).

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| A01 | Manifiesto firmado | `https://nautaz.dev/latest.json`: sobre firmado con versión, fecha, novedades, versión mínima compatible y, por archivo, nombre, URL HTTPS, tamaño y SHA-256. Solo se acepta firmado por una clave incluida en Nautaz. Se rechaza lo alterado, de clave desconocida o con una versión anterior a la ya vista. No hay fecha de caducidad ([Límites](#límites-y-riesgos)). Mismo nombre que en Gafira, decidido por el usuario (2026-12-27). El `latest.json` del GitHub Release es otro archivo, sin firma, y sigue sin servir para instalar |
| A02 | Detección | La ventana comprueba al abrir y una vez al día; `serve`, al arrancar y una vez al día. Sin red, con el servidor caído o con `CI` definido, no falla ni retrasa nada. Se desactiva en Ajustes, con `nautaz update auto-check off` o con `NAUTAZ_NO_UPDATE_CHECK=1` |
| A03 | Privacidad | La petición solo descarga el archivo: sin identificadores, versión instalada ni datos de uso. Se actualizan la página de privacidad y la documentación, que hoy dicen que Nautaz solo usa la red por iniciativa del usuario |
| A04 | Aprobación | Nada se descarga ni instala sin una orden de la persona: botón en la ventana o `nautaz update install` en la terminal local, con confirmación o `--yes`. El socket, MCP y los agentes pueden saber que hay una versión nueva, pero no aprobarla |
| A05 | Ventana | Tarjeta con versión actual y nueva, tamaño, «Actualizar ahora», «Novedades», «Ahora no» y «Omitir esta versión». Progreso y cancelar durante la descarga. Al terminar, «Reiniciar ahora» o «Ahora no», y avisa de espacios abiertos y ejecuciones en curso. ES/EN, ambos temas y teclado |
| A06 | Servidor | `nautaz update check` (JSON, código de salida propio si hay versión nueva) y `nautaz update install`. El servicio anuncia la versión en stderr y en `capabilities`. La instalación no corta una prueba en curso: el servicio se reinicia por orden expresa, y se documenta para systemd |
| A07 | Según el tipo de copia | AppImage: reemplazo atómico en su sitio. `.deb`: `pkexec` en la ventana y, en un servidor, `nautaz update install`, que pide permiso con `sudo` solo al final (hasta la 0.11.0, `sudo nautaz update install`); Nautaz nunca pide ni guarda la contraseña. Carpeta gestionada por `update apply`: intercambio con rollback. Windows y macOS: página de descarga (la instalación, en la 034). Copia no reconocida o sin permisos: página de descarga y comando exacto |
| A08 | Variante y motor | Cada copia se actualiza a su misma variante, ligera o completa. En la ligera, el adaptador de Chromium de la versión nueva se descarga y verifica **antes** de cambiar la base, y el runtime se reutiliza si no cambió. Si algo falla, siguen la base y el motor anteriores |
| A09 | Seguridad de la descarga | Solo HTTPS y los orígenes previstos, también tras redirecciones. Tamaño y hash comprobados antes de instalar, espacio libre comprobado antes de descargar y carpeta privada del usuario. Un proceso con privilegios vuelve a verificar firma y hash sobre su propia copia |
| A10 | Recuperación | Cortes durante la descarga o la instalación dejan la versión anterior utilizable. La comprobación de salud se ejecuta antes de dar por buena la nueva donde el formato lo permite, y se ofrece volver atrás |
| A11 | Publicación | El job de release genera y firma `latest.signed.json` con el secreto de GitHub Actions y lo valida con la clave pública. Desplegar la web lo publica como `nautaz.dev/latest.json`; el orden evita anunciar archivos que aún no existen |

## Diseño

- **`nautaz-update` sigue sin red.** La descarga va en un adaptador aparte tras un puerto, con el `ureq` que ya usa el proyecto. La base se mantiene sin CEF.
- **Un solo formato de firma:** el sobre común de `nautaz-update/src/envelope.rs`, con esquema propio para que una firma de motor o de actualización anterior no sirva aquí.
- **La clave pública se compila en Nautaz**; se admiten varias para poder rotarla. La clave privada la crea y custodia el usuario. Clave de release creada el 2026-12-27: id `e4a40da3b243f467`, pública `LaZLsFWfHBGPZSUmWQ0NsIn5idUEFUnQXMsBbj0Xxpg=`; la privada está en el secreto `NAUTAZ_SIGNING_KEY` de GitHub Actions. La misma clave firma los paquetes de motor y `latest.json`, con esquemas distintos.
- **Caché de `latest.json`:** 5 minutos, como en Gafira (`website/public/_headers`).
- **La descarga** es `nautaz-download`, un crate con `ureq` que implementa el puerto `Fetch` de `nautaz-update`. Acepta cuatro orígenes: `archive.mozilla.org/pub/firefox/releases/` (Firefox, 047), `nautaz.dev/latest.json`, `github.com/GustavoGutierrez/nautaz/releases/download/` y, tras la redirección de GitHub, `release-assets.githubusercontent.com/github-production-release-asset/`. Sigue las redirecciones una a una y comprueba cada destino.
- **La composición** está en `src/updates/`. La ventana la usa por un puerto, como el resto. Ningún comando del protocolo, del socket ni de MCP llega a ella: solo leen `capabilities.update`.

### Copia ligera: orden de la actualización

El adaptador nuevo exige una base de su misma versión, y la base nueva sin él no abre páginas. El orden que lo resuelve:

1. Descargar y verificar todo: base, descriptor firmado y las piezas del motor que falten.
2. Extraer la base nueva junto a la actual, sin activarla, y pasar su comprobación de salud.
3. La **base nueva** instala su adaptador en la carpeta de motores y abre con él una página real. El motor de la base actual se conserva.
4. Un solo `rename` cambia `current` a la base nueva, que encuentra sola su pareja.

Un corte antes del paso 4 deja la base y el motor anteriores funcionando. El paso 3 se repite por cada motor instalado, Chromium o Firefox (`e2e_s3_engines_firefox047.py`, 2026-12-28), y si uno falla no se cambia nada. Si el release no trae uno de los instalados, la actualización se rechaza antes de descargar (`UPDATE_FILE_MISSING`). Si no hay motor instalado, solo se actualiza la base. El tamaño, con el *runtime* si hace falta, se muestra antes de aprobar.

### `.deb` ligero: orden de la actualización (2026-12-28)

El paquete lo sustituye root y los motores son de cada usuario, así que el último paso es otro:

1. Con el usuario, sin privilegios: descargar y verificar el `.deb` y las piezas de los motores que cambien.
2. Extraer el `.deb` en su carpeta de descargas. Esa base nueva pasa su comprobación de salud e instala y prueba **sus** motores; la base en uso sigue encontrando los suyos.
3. Solo entonces, pedir permiso para `/usr/bin/nautaz update install-deb`. Recibe el paquete por una tubería, lo verifica otra vez sobre su copia y llama a `apt-get`.

Un corte antes del paso 3 no cambia lo que se usa, y basta repetir la orden. Root no lee, escribe ni ejecuta nada en la carpeta del usuario. `sudo nautaz update install` y `apt` cambian solo el paquete, y dicen qué orden ejecuta después cada usuario. Evidencia en la [055](055-instalador-ligero-y-motor-separado.md#evidencia-del-deb-ligero-2026-12-28).

### Instalar el paquete ligero

`<carpeta>/bin/nautaz update setup` convierte el `tar.gz` extraído en una copia gestionada del usuario (`~/.local/share/nautaz/app`), con `~/.local/bin/nautaz` y entrada de menú. Es el mismo paso en un servidor, con el usuario del servicio y sin root. Después, `nautaz engines install chromium` descarga Chromium con la misma firma y el mismo camino. Chromium se recomienda, pero nunca se instala solo.

## TDD

Casos que deben fallar primero: firma ajena, bytes alterados y versión anterior a la vista (A01); versión omitida y límite diario (A02); órdenes de instalar por socket o MCP (A04); detección del tipo de copia y de permisos (A07); base nueva con adaptador ausente, dañado o con runtime distinto (A08); redirección a otro origen, tamaño excesivo y archivo cambiado entre verificar e instalar (A09); corte en cada fase (A10).

## Evidencia (2026-12-27)

Versión antigua: el código actual (0.10.0). Versión nueva: una copia con solo el número cambiado a 0.11.0. Son builds de depuración, los únicos que aceptan otra clave, otra URL y otra CA (`NAUTAZ_TEST_RELEASE_*`); un build de release no contiene esas variables. El servidor es HTTPS local con CA y claves desechables.

| Prueba | Resultado |
| --- | --- |
| `e2e_s3_updates059.py`, sin pantalla: copia ligera con motor y sin él, carpeta gestionada completa y AppImage | 70/0 (unos cuatro minutos: hace unas diez instalaciones reales de Chromium) |
| `e2e_s3_updates_ui.py`, ventana en DP-0: tarjeta, progreso, cancelar, fallo, reinicio, omitir y Ajustes; ES/EN, claro/oscuro y ventana estrecha | 25/0, capturas revisadas |
| `e2e_s3_updates_deb059.py`, `.deb` en un contenedor `ubuntu:24.04` limpio: `sudo nautaz update install` y ventana con un `pkexec` de prueba | 18/0 |
| Cortes en cada fase: descarga, verificación, prueba, motor e instalación | la versión y el motor anteriores siguen abriendo páginas |
| `cargo test --locked` y `-p nautaz-desktop` | 1476 y 307 pruebas |
| Regresiones: `e2e_s3_update`, `engines055`, `no_engine057`, `library057`, `engine_router047`, `e2e_s2 --headless`, `e2e_s2_mcp --headless` | 29/0, 88/0, 54/0, 47/0, 74/0, 171/171, 128/128 |
| Regresiones con ventana: `engines_ui`, `library_ui`, `desktop_socket`, `connect_wizard` | 53/0, 55/0, 51/0, 47/0 |
| Pasos del CI ensayados con el build de release y una clave desechable: firmar el motor, `update_manifest.py build`, `sign-release`, `verify-release` y `check` | correctos; la clave compilada rechaza esa firma (`UNKNOWN_KEY`) |

La revisión de capturas encontró un defecto, ya corregido: la tarjeta recordaba su altura anterior y recortaba «Reiniciar» y «Reintentar». El E2E comprueba ahora que ningún estado quede recortado.

**Sin probar:** el AppImage real (no hay `appimagetool` aquí; se usó un ejecutable que hace su papel), el diálogo real de `pkexec`, y Windows y macOS, donde solo se busca la versión y se abre la página de descarga (Windows compila con `cargo xwin`).

**2026-12-28.** `e2e_s3_updates_deb059.py` comprueba ahora el paso del `.deb` completo de la 0.11.0 al ligero con el actualizador de la 0.11.0: 20/0. La actualización de un `.deb` ligero con motores, con `sudo` y `pkexec` reales, está en `e2e_s3_deb_vm055.py`. Corregido un defecto que encontró el E2E de la ventana con un servidor lento: la descarga de un archivo podía fallar con `UPDATE_OFFLINE` porque el cliente reutilizaba la conexión del anterior cuando el servidor la estaba cerrando. Ahora cada archivo abre la suya.

## Evidencia que falta

- Firma y publicación en CI ([pasos](../docs/release-linux.md#latestjson-lo-que-instala-nautaz-spec-059)).
- AppImage real, con el que genera el CI.
- Windows y macOS: compilación y smoke en GitHub Actions; la actualización real queda pendiente de equipos (034).
- Tras publicar la 0.11.0: `latest.json` real verificado con la clave incluida.

## Límites y riesgos

- **La 0.10.0 y las anteriores no se actualizarán solas:** hay que instalar la 0.11.0 a mano una vez. La primera actualización automática real será la siguiente.
- **Pérdida de la clave privada:** las copias instaladas no aceptarían nuevas versiones. Exige copia de seguridad.
- **La web se despliega a mano:** hasta desplegarla, las copias instaladas no ven la versión nueva.
- **Sin caducidad (decidido el 2026-12-27):** un proyecto pequeño no puede volver a firmar cada pocas semanas, y un manifiesto caducado dejaría a todos sin actualizaciones. Riesgo que queda: quien controle nautaz.dev o la conexión TLS puede servir siempre un manifiesto firmado antiguo y ocultar una versión nueva. No puede instalar nada ajeno ni hacer retroceder una copia.
- **Un agente con terminal propia** puede ejecutar `nautaz update install --yes`, porque cuenta como la persona, igual que en la 053. El socket y MCP no pueden.
- **El `.deb` no vuelve atrás solo:** `nautaz update rollback` da la orden exacta de `apt`. `apt` cambia los archivos en disco aunque haya una prueba en curso; el proceso abierto sigue con los suyos, pero conviene actualizar un servidor sin pruebas en marcha.
