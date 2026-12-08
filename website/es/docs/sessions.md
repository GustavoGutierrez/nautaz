---
title: Sesiones e inicio de sesión
description: Reutiliza una sesión iniciada en un espacio — perfiles de QA, cookies y almacenamiento web importados de un navegador instalado (Linux) y archivos de estado que guardas y cargas, en claro o cifrados.
---

# Sesiones e inicio de sesión

Los agentes nunca deberían escribir tu contraseña. Nautaz les da un espacio con la sesión iniciada
de tres maneras:

| Forma | Ideal para | Plataformas |
| --- | --- | --- |
| [Perfil de QA](/es/docs/supervision#perfiles-de-qa) | Una cuenta de prueba en la que entras una vez a mano y que se reutiliza entre reinicios. | Linux, Windows, macOS |
| Importar cookies | Un sitio en el que ya tienes la sesión iniciada en Chrome, Brave, Chromium, Edge o Vivaldi. | Verificado en Linux |
| Archivo de estado | Una sesión guardada en un archivo y cargada después, en local o en CI. | Linux (el cifrado necesita el Secret Service) |

## Importar las cookies de tu navegador

```bash
nautaz cli cookies '{"action":"sources"}'                                    # navegadores y perfiles encontrados
nautaz cli cookies '{"action":"import","space":"SP","domains":["gumroad.com"]}'
nautaz cli cookies '{"action":"import","space":"SP","from":{"browser":"chrome","profile":"Profile 1"},"domains":["gumroad.com"]}'
nautaz cli cookies '{"action":"list","space":"SP","domains":["gumroad.com"]}'
nautaz cli cookies '{"action":"clear","space":"SP","session":"ID_DE_SESION"}'  # deshace una importación
```

- **Los dominios son obligatorios**: indica los sitios que necesita la tarea (subdominios
  incluidos), o di `allDomains:true` de forma explícita.
- **Los valores nunca salen del motor**: los resultados, `list`, `status`, los errores y la
  evidencia llevan nombres, dominios, atributos y recuentos, nunca valores de cookies.
- El navegador puede seguir abierto: antes se copia su almacén a una carpeta privada.
- Sin `from`, la fuente por defecto es tu navegador del sistema y su último perfil usado;
  `cookies setDefault` (o Ajustes › Sesiones) guarda otro.
- Cada importación es una entrada de `status.cookieSessions`; `clear` con su id de `session`
  quita exactamente lo que puso esa importación. Las cookies importadas viven lo que el espacio.

::: warning Los sitios sensibles se omiten
Las cookies de Google, Microsoft, Apple, redes sociales, correo, proveedores de identidad,
tiendas y pagos y algunos bancos **no se importan**, aunque indiques el dominio, salvo que lo
pidas por categoría con `allowSensitive` (por ejemplo `["google"]`). Google cierra entonces la
sesión en tu navegador (`SOURCE_SIGNOUT_RISK`). Las cookies ligadas al dispositivo de Cloudflare,
`cf_clearance` y `__cf_bm`, nunca se importan.
:::

### Aplicaciones de una sola página que guardan la sesión en el almacenamiento

Algunas aplicaciones guardan la sesión en `localStorage` o `sessionStorage`, así que con las
cookies solas acabas en la página de acceso. Añade `include` (y, si quieres, `origins`) e importa
en un espacio **nuevo**, antes de que navegue:

```bash
nautaz cli cookies '{"action":"import","space":"SP","from":{"browser":"chrome","profile":"Profile 2"},"domains":["localhost"],"include":["cookies","localStorage"],"origins":["http://localhost:4200"]}'
```

Un espacio que ya navegó responde `STORAGE_SPACE_NOT_FRESH`. IndexedDB no se importa.

### Windows y macOS

Nautaz conoce allí las carpetas y las claves de los navegadores, pero `cookies import` responde
`COOKIE_UNSUPPORTED_PLATFORM` hasta que pase una prueba en sistemas reales; usa un
[perfil de QA](/es/docs/supervision#perfiles-de-qa). `nautaz cli capabilities` dice si la
importación funciona (`cookies.import`) y si está verificada (`cookies.importVerified`).

### Desde la ventana

El menú **…** de cada panel tiene una sección **Sesión**: elige el navegador y el perfil, los
dominios y (desmarcadas por defecto) las categorías sensibles, y pulsa **Conectar**. «Todos los
dominios» o una categoría sensible marcada piden confirmación. La cabecera del panel muestra un
distintivo de sesión; **Desconectar** quita lo que puso la importación y nunca toca tu navegador
ni tu perfil.

## Archivos de estado: guardar una sesión y cargarla después

`state save` escribe las cookies y el `localStorage` del espacio en un archivo JSON (modo 0600);
`state load` los pone en un espacio nuevo antes de que navegue.

```bash
# tras iniciar sesión, por nombre en tu carpeta de estado
nautaz cli state '{"space":"SP","action":"save","name":"tienda.json","domains":["shop.example.test"]}'
# más tarde, en un espacio nuevo, antes de navegar
nautaz cli state '{"space":"NUEVO","action":"load","name":"tienda.json","domains":["shop.example.test"]}'
nautaz cli navigate '{"space":"NUEVO","url":"https://shop.example.test/"}'
```

- `name` es un archivo de la carpeta de estado (`<artifacts>/state`, o `--state-dir`,
  `NAUTAZ_STATE_DIR`); `path` es una ruta absoluta que eliges tú, solo desde la CLI.
- Los `domains` son obligatorios en los dos sentidos, y se aplican las mismas reglas de sitios
  sensibles.
- `encrypt:true` escribe un archivo AES-256-GCM cuya clave vive en tu Secret Service. No se puede
  leer en otra máquina (`STATE_KEY_UNAVAILABLE`): para CI, archivos en claro.
- Por MCP, los agentes solo guardan y cargan por `name`. La clave de cifrado es tuya: `state
  keyStatus` lista los ids de las claves desde tu CLI, y borrar una clave deja ilegibles para
  siempre todos los archivos cifrados con ella.
- Un archivo de estado es un conjunto de credenciales: nunca lo subas a un repositorio ni lo
  compartas.
