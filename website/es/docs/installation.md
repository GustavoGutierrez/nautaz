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
| `nautaz_<versión>_amd64.deb` | Recomendado en Ubuntu y Debian. Instala en `/opt/nautaz` con `/usr/bin/nautaz`, una entrada en el menú, iconos y el ayudante del sandbox de Chromium. |
| `nautaz-<versión>-linux-x86_64.tar.gz` | Se descomprime donde quieras y se ejecuta `bin/nautaz`, sin root. Es el que usan las actualizaciones firmadas sin red (`nautaz update`). |
| `nautaz-<versión>-x86_64.AppImage` | Un solo archivo para cualquier distribución. Necesita FUSE y user namespaces sin privilegios; en Ubuntu 24.04 o posterior mejor el `.deb`. |

## Comprueba la descarga

Cada paquete tiene al lado un archivo `.sha256`. Descarga los dos en la misma carpeta y comprueba:

```bash
sha256sum -c nautaz_0.7.0_amd64.deb.sha256
# nautaz_0.7.0_amd64.deb: OK
```

La sección de descarga también muestra cada suma, lista para copiar.

## Instala

::: code-group

```bash [.deb]
sudo apt install ./nautaz_0.7.0_amd64.deb
nautaz-healthcheck            # arranque sin pantalla, sandbox y una captura
```

```bash [tar.gz]
tar -xzf nautaz-0.7.0-linux-x86_64.tar.gz
cd nautaz-0.7.0-linux-x86_64
bin/nautaz-healthcheck
```

```bash [AppImage]
chmod +x nautaz-0.7.0-x86_64.AppImage
./nautaz-0.7.0-x86_64.AppImage healthcheck
```

:::

Cambia `0.7.0` por la versión que descargaste. La comprobación se niega a ejecutarse como root,
igual que Nautaz: nunca desactiva el sandbox de Chromium.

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

## Actualizaciones sin red (tar.gz)

Nautaz nunca descarga nada por su cuenta. Con el paquete `tar.gz`, `nautaz update` verifica un
manifiesto firmado con ed25519 que tú dejas en el disco, instala la versión nueva al lado de la
anterior y vuelve atrás si falla la comprobación de salud:

```bash
nautaz update verify nautaz-0.7.0.signed.json nautaz-0.7.0-linux-x86_64.tar.gz --pubkey release.pub.json
nautaz update apply nautaz-0.7.0.signed.json nautaz-0.7.0-linux-x86_64.tar.gz --pubkey release.pub.json --root /opt/nautaz-root
nautaz update status --root /opt/nautaz-root
nautaz update rollback --root /opt/nautaz-root
```

Con el `.deb`, instala el paquete nuevo con `apt` como arriba.

## Siguientes pasos

- [Guía rápida](/es/docs/quick-start): maneja una página desde la CLI.
- [Conectar tu agente](/es/docs/connect): configura Claude Code, Codex o Cursor con una orden.
