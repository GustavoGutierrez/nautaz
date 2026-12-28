---
title: Instalación
description: Instala Nautaz Browser en Linux (.deb, tar.gz, AppImage), Windows (instalador o zip) o macOS (.dmg, solo servicio), comprueba la suma y arranca la ventana o el daemon sin pantalla.
---

# Instalación

Nautaz se publica en [GitHub Releases](https://github.com/GustavoGutierrez/nautaz/releases) y en
la [sección de descarga](/es/#download) de esta web. Los paquetes de Linux se compilan en un
contenedor Ubuntu 20.04 (glibc 2.31), así que funcionan en Ubuntu 20.04 o posterior.

## Elige un paquete

| Paquete | Uso |
| --- | --- |
| `nautaz_<versión>_amd64.deb` | Recomendado en Ubuntu y Debian. Instala en `/opt/nautaz` con `/usr/bin/nautaz`, una entrada en el menú e iconos. Unos 19 MB, sin navegador: [lo añades después](#browser). |
| `nautaz-<versión>-linux-x86_64.tar.gz` | Incluye Chromium. Se descomprime donde quieras y se ejecuta `bin/nautaz`, sin root. `bin/nautaz update setup` lo convierte en una instalación que se actualiza desde el propio Nautaz. |
| `nautaz-base-<versión>-linux-x86_64.tar.gz` | El paquete ligero: unos 19 MB, sin navegador y sin root ([cómo](#light-package)). |
| `nautaz-<versión>-x86_64.AppImage` | Un solo archivo para cualquier distribución, con Chromium. Necesita FUSE y user namespaces sin privilegios; en Ubuntu 24.04 o posterior mejor el `.deb`. |

## Comprueba la descarga

Cada paquete tiene al lado un archivo `.sha256`. Descarga los dos en la misma carpeta y comprueba:

```bash
sha256sum -c nautaz_0.12.0_amd64.deb.sha256
# nautaz_0.12.0_amd64.deb: OK
```

La sección de descarga también muestra cada suma, lista para copiar.

## Instala

::: code-group

```bash [.deb]
sudo apt install ./nautaz_0.12.0_amd64.deb
nautaz engines install chromium   # el navegador, una vez, sin sudo; se prueba con una página real
```

```bash [tar.gz]
tar -xzf nautaz-0.12.0-linux-x86_64.tar.gz
cd nautaz-0.12.0-linux-x86_64
bin/nautaz-healthcheck            # arranque sin pantalla, sandbox y una captura
```

```bash [AppImage]
chmod +x nautaz-0.12.0-x86_64.AppImage
./nautaz-0.12.0-x86_64.AppImage healthcheck
```

:::

Cambia `0.12.0` por la versión que descargaste. Nautaz se niega a ejecutarse como root y nunca
desactiva el sandbox de Chromium.

## Añade un navegador {#browser}

El `.deb` y el `tar.gz` ligero no llevan navegador dentro: tú eliges cuál descargar. Ejecuta esto
una vez con tu propio usuario, sin `sudo`:

```bash
nautaz engines install chromium     # recomendado; unos 207 MB, muestra el tamaño y pregunta antes
nautaz engines install firefox      # opcional; unos 94 MB
```

También puedes hacerlo en la ventana, en **Ajustes › Motores web**. Hasta entonces, Nautaz se abre
y muestra tus proyectos, informes y ajustes, y lo que necesita una página responde
`ENGINE_NOT_INSTALLED`. Cada usuario del equipo instala el suyo. Al actualizar, solo se vuelve a
descargar lo que cambió.

- **Chromium** es el motor recomendado y lo admite todo.
- **Firefox** es para pruebas sin ventana: se pide con `nautaz serve --engine firefox` o
  `nautaz gherkin --engine firefox`. Admite 12 órdenes (navegar, clic, escribir, buscar, comprobar,
  capturar…) y nunca recibe credenciales ni cookies. Se descarga de Mozilla, sin modificar.

Si instalaste el `.deb` con `--no-install-recommends`, la orden nombra las bibliotecas del sistema
que faltan.

Firefox es una marca de la Mozilla Foundation en EE. UU. y otros países; Nautaz no está afiliado a
Mozilla.

## tar.gz ligero {#light-package}

El mismo Nautaz que el `.deb`, para Linux x86_64 y sin root:

```bash
tar -xzf nautaz-base-0.12.0-linux-x86_64.tar.gz
nautaz-base-0.12.0-linux-x86_64/bin/nautaz update setup --yes   # instala ~/.local/bin/nautaz
~/.local/bin/nautaz engines install chromium
```

En Ubuntu 24.04 o posterior usa el `.deb`: el sistema restringe el sandbox de Chromium fuera de
`/opt/nautaz`, y Nautaz nunca arranca Chromium sin él.

## Primer arranque: la ventana

Abre **Nautaz Browser** desde el menú de aplicaciones, o ejecuta:

```bash
nautaz
```

La ventana se abre lista para los agentes. También sirve el socket local, así que cualquier
`nautaz cli` o `nautaz mcp` que lances después maneja la ventana que estás mirando. El recorrido
por la ventana está en [La ventana](/es/docs/window).

## Sin ventana: el daemon

En un servidor, en CI o en un contenedor, arranca el daemon. Sin pantalla arranca solo en modo
sin pantalla; `--headless` lo fuerza:

```bash
nautaz serve --headless &
nautaz cli capabilities        # "engine":"cef"
nautaz cli shutdown
```

## El socket

La ventana y el daemon escuchan en la misma ruta por defecto:

```text
$XDG_RUNTIME_DIR/nautaz/nautaz.sock
```

La carpeta es privada (0700) y el socket 0600. `--socket RUTA` elige otra ruta para `serve`, la
ventana y cada cliente (`cli`, `mcp`, `gherkin`). Solo un proceso puede tener un socket: si la
ventana se abre mientras un daemon lo tiene, la ventana se abre sin servirlo.

Las capturas, los PDF y las grabaciones van a `~/.local/share/nautaz/artifacts` salvo que
`NAUTAZ_ARTIFACTS` diga otra cosa; `nautaz cli capabilities` muestra la carpeta en
`artifacts.dir`.

## Windows

Ejecuta `Nautaz-<versión>-Setup-x64.exe`. No está firmado, así que
SmartScreen avisa: elige «Más información» y luego «Ejecutar de todas formas». Se instala para el
usuario actual, sin permisos de administrador, en `%LOCALAPPDATA%\Programs\Nautaz`, con
«Nautaz Browser» en el menú Inicio (la ventana). El zip portátil es la misma carpeta. Desde una
terminal:

```powershell
$nz = "$env:LOCALAPPDATA\Programs\Nautaz\nautaz-cli.exe"
& $nz serve            # daemon sin pantalla; la ventana también sirve el socket
& $nz cli capabilities # en otra terminal
& $nz mcp              # servidor MCP para un agente
```

Las preferencias van a `%APPDATA%\nautaz` y los artefactos a `%LOCALAPPDATA%\nautaz\artifacts`.
La ruta por defecto es la tubería con nombre `\\.\pipe\nautaz-<usuario>`, accesible solo para tu
usuario.

## macOS (vista previa)

En Apple Silicon, arrastra `Nautaz.app` del `.dmg` a Aplicaciones. Tiene
firma ad hoc y no está notarizado, así que quita la cuarentena una vez:
`xattr -dr com.apple.quarantine /Applications/Nautaz.app`. El motor funciona como servicio; la
ventana todavía no está activada:

```bash
NZ=/Applications/Nautaz.app/Contents/MacOS/Nautaz
"$NZ" serve              # daemon sin pantalla
"$NZ" cli capabilities   # en otra terminal
"$NZ" mcp                # servidor MCP para un agente
```

De momento la ventana de escritorio responde `UNSUPPORTED_PLATFORM` en macOS.

## Actualizaciones

En Linux, la ventana y `nautaz serve` buscan una versión nueva al arrancar y una vez al día. Solo
leen un archivo pequeño y firmado de nautaz.dev: **no se descarga ni se instala nada hasta que tú lo
apruebas**, con el botón de la ventana o desde una terminal. Un agente no puede aprobarlo.

```bash
nautaz update check             # código de salida 100 si hay versión nueva
nautaz update install           # pregunta, descarga, verifica y cambia de versión
nautaz update rollback          # vuelve a la versión anterior
nautaz update auto-check off    # deja de buscar versiones nuevas
```

| Cómo lo instalaste | Para actualizar |
| --- | --- |
| `.deb` | El botón o `nautaz update install`, sin `sudo`: pide tu contraseña solo para sustituir el paquete. `rollback` muestra la orden de `apt` que hay que ejecutar. |
| AppImage | El botón o `nautaz update install`. |
| `tar.gz`, completo o ligero | Una vez: `bin/nautaz update setup`. Después, el botón o `nautaz update install`. |

::: warning Actualizar el .deb desde la 0.11.0 o una anterior
Esas versiones llevaban Chromium dentro y la nueva no. Después de actualizar, ejecuta
`nautaz engines install chromium` una vez por cada usuario (en un servidor, añade `--yes`) o pulsa
«Instalar Chromium» en la ventana. Tus ajustes y perfiles se conservan. En la 0.11.0 la orden de
terminal todavía es `sudo nautaz update install`.
:::

Un servidor en marcha sigue con su versión hasta que lo reinicias. Las versiones anteriores a la
0.11.0 no tienen actualizador: instala la 0.11.0 a mano una vez. En Windows y macOS, descarga la
versión nueva desde esta web.

## Siguientes pasos

- [Guía rápida](/es/docs/quick-start): maneja una página desde la CLI.
- [Conectar tu agente](/es/docs/connect): configura Claude Code, Codex o Cursor con una orden.
