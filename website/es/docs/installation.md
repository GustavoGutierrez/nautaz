---
title: Instalación
description: Instala Nautaz Browser en Linux con el paquete .deb, tar.gz o AppImage, comprueba su suma SHA-256 y arranca la ventana o el daemon sin pantalla.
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
sha256sum -c nautaz_0.3.0_amd64.deb.sha256
# nautaz_0.3.0_amd64.deb: OK
```

La sección de descarga también muestra cada suma, lista para copiar.

## Instala

::: code-group

```bash [.deb]
sudo apt install ./nautaz_0.3.0_amd64.deb
nautaz-healthcheck            # arranque sin pantalla, sandbox y una captura
```

```bash [tar.gz]
tar -xzf nautaz-0.3.0-linux-x86_64.tar.gz
cd nautaz-0.3.0-linux-x86_64
bin/nautaz-healthcheck
```

```bash [AppImage]
chmod +x nautaz-0.3.0-x86_64.AppImage
./nautaz-0.3.0-x86_64.AppImage healthcheck
```

:::

Cambia `0.3.0` por la versión que descargaste. La comprobación se niega a ejecutarse como root,
igual que Nautaz: nunca desactiva el sandbox de Chromium.

## Primer arranque: la ventana

Abre **Nautaz Browser** desde el menú de aplicaciones, o ejecuta:

```bash
nautaz
```

La ventana se abre lista para los agentes. También sirve el socket local, así que cualquier
`nautaz cli` o `nautaz mcp` que lances después maneja la ventana que estás mirando.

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

## Windows y macOS

El instalador y el zip de Windows y el `.dmg` de macOS son una vista previa y todavía no se pueden
usar: se instalan, pero el motor del navegador no arranca y responde `UNSUPPORTED_PLATFORM`, así
que no hay ventana, espacios ni páginas que manejar. Tampoco están firmados: Windows SmartScreen
avisa al instalar y Gatekeeper de macOS bloquea la primera apertura. Para usar Nautaz hoy, usa
Linux.
