# Analítica de nautaz.dev: Google Tag Manager y GA4

El sitio carga el contenedor `GTM-M63636HX` **solo si el visitante acepta** el aviso de cookies
(`.vitepress/theme/consent.ts`). Sin consentimiento no se carga nada de Google y no se envía ningún
evento. Lo que describe la política de privacidad (`privacy.md`, `es/privacy.md`, sección 6.5)
depende de los ajustes de abajo: si cambias alguno, revisa la política.

## Qué envía el sitio

Con consentimiento, al pulsar un enlace de descarga (los botones principales y la lista de
archivos de la sección «Descargar») el sitio añade a `window.dataLayer`:

```js
{
  event: "nautaz_download",
  download_os: "linux",              // linux | windows | macos
  download_kind: "deb",              // deb | appimage | tar.gz | setup | zip | dmg (kind de latest.json)
  download_version: "0.8.0",         // versión del release
  download_file: "nautaz_0.8.0_amd64.deb", // último segmento de la URL
  download_status: "stable",         // stable | preview
  link_location: "primary"           // primary (botón recomendado) | file_list (lista completa)
}
```

El código está en `.vitepress/theme/downloads.ts`. No retrasa ni bloquea la descarga.

`gtm-download-tracking.json` es un contenedor exportado (formato 2) que convierte ese evento en
el evento de GA4 `file_download`:

| Elemento | Nombre | Qué hace |
|---|---|---|
| 6 variables de capa de datos | `DLV - download_os`, `DLV - download_kind`, `DLV - download_version`, `DLV - download_file`, `DLV - download_status`, `DLV - link_location` | Leen cada campo del evento |
| Variable constante | `GA4 Measurement ID` | `G-XXXXXXXXXX`: **hay que sustituirla** por tu ID |
| Activador de evento personalizado | `Event - nautaz_download` | Nombre del evento igual a `nautaz_download` |
| Etiqueta «Evento de Google Analytics: GA4» | `GA4 - file_download` | Envía `file_download` con `file_name`, `file_extension` (= `download_kind`), `os`, `version`, `release_status` y `link_location` |

## 1. Importar el contenedor en Google Tag Manager

1. Entra en <https://tagmanager.google.com> y abre el contenedor **GTM-M63636HX**.
2. **Administrar** → **Importar contenedor**.
3. **Seleccionar archivo de contenedor** → `website/analytics/gtm-download-tracking.json`.
4. **Espacio de trabajo**: **Existente** → el espacio de trabajo por defecto.
5. **Opción de importación**: **Combinar** → **Cambiar el nombre de las etiquetas, los activadores
   y las variables en conflicto**. (Nunca «Sobrescribir»: borraría lo que ya tenga el contenedor.)
6. Revisa la vista previa de cambios (1 etiqueta, 1 activador, 7 variables nuevas) y **Confirmar**.
7. **Variables** → `GA4 Measurement ID` → cambia `G-XXXXXXXXXX` por el ID de medición de tu flujo
   web de GA4 (GA4 → Administrar → Flujos de datos → el flujo de nautaz.dev → «ID de medición»).
   Guarda.

## 2. La etiqueta de Google (configuración de GA4) en todas las páginas

El evento solo llega a GA4 si el contenedor tiene también la **etiqueta de Google** con el mismo
ID:

1. **Etiquetas**: si ya hay una «Etiqueta de Google» con tu ID `G-…` y el activador
   **Initialization - All Pages** (o **All Pages**), no hagas nada.
2. Si no la hay: **Nueva** → **Configuración de la etiqueta** → **Etiqueta de Google** → ID de
   etiqueta `{{GA4 Measurement ID}}` → **Activación** → **Initialization - All Pages** → guarda
   con el nombre `Google tag - GA4`.

La web es una SPA (VitePress cambia de página con el historial del navegador). Para contar esas
páginas, en GA4 → Administrar → Flujos de datos → el flujo web → **Medición mejorada** → engranaje
de **Vistas de página** → deja activado **«Cambios de página basados en eventos del historial del
navegador»**. No hace falta un activador de «Cambio de historial» en GTM ni enviar `page_view` a
mano.

## 3. Probar y publicar

1. **Vista previa** (Tag Assistant) con la URL `https://nautaz.dev` (después de desplegar la web).
2. En la página que se abre, pulsa **Aceptar** en el aviso de cookies. Antes de aceptar, Tag
   Assistant no debe conectar: es lo esperado.
3. Pulsa un enlace de descarga (puedes cancelar la descarga). En Tag Assistant debe aparecer el
   evento `nautaz_download` y, en él, **GA4 - file_download** como «Tags Fired». En la pestaña
   *Variables* comprueba los seis valores.
4. En GA4 → Administrar → **DebugView** verás `file_download` con sus parámetros.
5. **Enviar** → **Publicar**, con un nombre de versión (por ejemplo «Descargas de Nautaz»).

## 4. Preparar GA4 para los informes

1. **Dimensiones personalizadas**: GA4 → Administrar → **Visualización de datos** →
   **Definiciones personalizadas** → **Crear dimensión personalizada**, con ámbito **Evento**, una
   por parámetro:

   | Nombre de la dimensión | Parámetro del evento |
   |---|---|
   | Sistema de la descarga | `os` |
   | Versión | `version` |
   | Estado del release | `release_status` |
   | Ubicación del enlace | `link_location` |

   `file_name` y `file_extension` no hacen falta: GA4 ya los tiene como dimensiones
   predefinidas («Nombre del archivo» y «Extensión del archivo») para `file_download`. Las
   dimensiones nuevas solo muestran datos desde que las creas.
2. **Evento clave**: GA4 → Administrar → Visualización de datos → **Eventos** → marca
   `file_download` como **evento clave** (aparece cuando se haya recibido al menos uno; también
   puedes crearlo desde «Eventos clave» → «Nuevo evento clave» con ese nombre).
3. **Exploración de ejemplo** (descargas por país, sistema y versión): **Explorar** → **Exploración
   de formato libre** → dimensiones *País*, *Sistema de la descarga*, *Versión* (y *Extensión del
   archivo*) → métrica *Número de eventos* → filtro *Nombre del evento* = `file_download` → filas:
   País; columnas: Sistema de la descarga; añade Versión como segunda fila.

## 5. Ajustes que mantienen verdadera la política de privacidad

- **Conservación de datos**: GA4 → Administrar → Recogida y modificación de datos → **Retención de
  datos** → 2 o 14 meses (la política dice «no supera los 14 meses»).
- **Señales de Google**: GA4 → Administrar → Recogida de datos → déjalas **desactivadas** (la
  política dice que los datos no se usan para publicidad).
- **Personalización de anuncios** y **vinculación con Google Ads**: desactivadas / sin vincular.
- **Datos granulares de ubicación y dispositivo**: puedes desactivarlos en Recogida de datos →
  «Configuración avanzada» si no los necesitas.
- **Configuración de uso compartido de datos** (Administrar → Configuración de la cuenta):
  desactiva las opciones que no necesites (productos y servicios de Google, especialistas
  técnicos, etc.).
- **Acuerdo de tratamiento de datos**: acepta en la cuenta de GA4 las «Condiciones de
  tratamiento de datos de Google Ads» (Administrar → Configuración de la cuenta), que sostienen
  que Google actúa como encargado.

## 6. Límites de las cifras

- La **medición mejorada** de GA4 («Descargas de archivos») solo reconoce algunas extensiones
  (entre ellas `exe`, `zip` y `gz`, pero no `.deb`, `.AppImage` ni `.dmg`), por eso existe este
  evento propio. Como ese evento automático también se llama `file_download` y saltaría con los
  enlaces `.exe`, `.zip` y `.tar.gz`, **desactiva «Descargas de archivos»** en la medición mejorada
  del flujo web para no contar dos veces esas descargas (o filtra por `link_location`, que solo
  envía este evento).
- Solo se cuentan las descargas de visitantes que **aceptaron** las cookies y no bloquean Google
  (bloqueadores de anuncios, navegadores con protección de rastreo). Las cifras son un **mínimo**,
  no el total. Las descargas directas desde GitHub (sin pasar por nautaz.dev) tampoco aparecen.
- Un recuento exacto necesitaría un contador propio en el servidor y sin cookies; no forma parte
  de esta configuración.
