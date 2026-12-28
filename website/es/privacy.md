---
title: Política de Tratamiento de Datos Personales y Privacidad
description: Cómo trata los datos personales nautaz.dev y qué datos maneja Nautaz Browser en tu equipo, según la Ley 1581 de 2012 de Colombia. Google Analytics solo con tu consentimiento, sin publicidad y sin telemetría en el software.
sidebar: false
prev: false
next: false
pageClass: nz-legal
---

# Política de Tratamiento de Datos Personales y Privacidad

Esta política explica qué datos personales se tratan cuando visitas **nautaz.dev**, cuando
escribes a **contact@nautaz.dev** y cuando usas **Nautaz Browser** (la aplicación de escritorio,
la CLI y el servidor MCP), para qué se tratan y cómo puedes ejercer tus derechos.

En resumen: el sitio solo carga Google Analytics, a través de Google Tag Manager, si lo aceptas
en el aviso de cookies; si no lo aceptas, no instala cookies ni carga nada de Google. No muestra
publicidad. El software funciona en tu equipo, no tiene telemetría ni cuentas y no envía tus datos al
autor.

## 1. Responsable del Tratamiento

- **Nombre:** Gustavo Alberto Gutierrez Mercado, persona natural.
- **Domicilio:** Bogotá D.C., Colombia.
- **Correo electrónico:** [contact@nautaz.dev](mailto:contact@nautaz.dev).
- **Sitio web:** <https://nautaz.dev>.

El correo electrónico es el canal para cualquier consulta, reclamo o pregunta sobre esta política.
El propio Responsable atiende las solicitudes.

## 2. Alcance

Esta política se aplica a los datos personales que el Responsable trata:

- en el sitio web nautaz.dev (en inglés y en español);
- en los mensajes enviados a contact@nautaz.dev;
- y, en lo que corresponde, a la información sobre el software Nautaz Browser, que procesa datos
  en el equipo de quien lo usa y no en servidores del Responsable (sección 8).

No se aplica a los sitios y servicios de terceros enlazados desde nautaz.dev, que tienen sus
propias políticas (sección 10).

## 3. Marco legal

Esta política se basa en el artículo 15 de la [Constitución Política de
Colombia](http://www.secretariasenado.gov.co/senado/basedoc/constitucion_politica_1991.html)
(derecho al hábeas data y a la intimidad) y en su artículo 20, en la [Ley Estatutaria 1581 de
2012](http://www.secretariasenado.gov.co/senado/basedoc/ley_1581_2012.html) y en el [Decreto 1074
de 2015](https://www.funcionpublica.gov.co/eva/gestornormativo/norma.php?i=76608) (Capítulo 25 del
Título 2 de la Parte 2 del Libro 2, que compila el Decreto 1377 de 2013). La autoridad de
protección de datos en Colombia es la [Superintendencia de Industria y Comercio
(SIC)](https://www.sic.gov.co).

## 4. Definiciones

Se usan las definiciones del artículo 3 de la Ley 1581 de 2012. En pocas palabras:

- **Dato personal:** cualquier información vinculada o que pueda asociarse a una persona natural.
- **Titular:** la persona a quien se refieren los datos.
- **Tratamiento:** cualquier operación sobre datos personales (recoger, guardar, usar, circular o
  suprimir).
- **Responsable del Tratamiento:** quien decide sobre la base de datos o el Tratamiento.
- **Encargado del Tratamiento:** quien trata datos por cuenta del Responsable.
- **Autorización:** el consentimiento previo, expreso e informado del Titular.
- **Transmisión:** comunicación de datos a un Encargado para que los trate por cuenta del
  Responsable. **Transferencia:** envío de datos a otro Responsable.

## 5. Principios

El Tratamiento sigue los principios del artículo 4 de la Ley 1581 de 2012: legalidad, finalidad,
libertad, veracidad o calidad, transparencia, acceso y circulación restringida, seguridad y
confidencialidad. En la práctica, eso significa tratar el mínimo de datos, solo para las
finalidades de esta política, y no venderlos ni cederlos.

## 6. Datos que se tratan en el sitio web

### 6.1 Datos técnicos de la visita

El sitio es estático y lo sirve **Cloudflare** (Cloudflare Workers). Para entregar las páginas y
proteger el sitio contra abusos y ataques, Cloudflare trata datos técnicos de cada petición, como
la dirección IP, el agente de usuario (navegador y sistema), la URL pedida, la fecha y la hora.

- **Finalidad:** servir el sitio, mantenerlo disponible y protegerlo.
- El sitio no ejecuta código propio en el servidor y el registro de la aplicación (*observability*
  de Workers) está desactivado.
- El Responsable no usa estos datos para identificar a los visitantes ni para crear perfiles.

### 6.2 Lo que se guarda en tu navegador

- **Preferencia de tema:** si eliges el tema claro u oscuro con el botón de la cabecera, el sitio
  guarda esa elección en el `localStorage` de tu navegador con la clave `nz-theme`. Ese dato no
  sale de tu equipo y puedes borrarlo cuando quieras desde la configuración del navegador.
- **Tu elección sobre las cookies de analítica:** el sitio guarda en `localStorage`, con la clave
  `nz-consent`, si aceptaste o rechazaste Google Analytics, la fecha y la versión del aviso, para
  no volver a preguntarte. Tampoco sale de tu equipo.
- **Sistema para la descarga:** la sección de descarga lee en tu navegador el sistema operativo y
  la arquitectura que este informa, solo para recomendar el paquete adecuado. No se guarda ni se
  envía a ninguna parte.

Mientras no aceptes la analítica (sección 6.5), el sitio **no instala cookies** ni carga nada de
Google. No muestra publicidad. Las fuentes tipográficas se sirven desde el propio sitio, sin
peticiones a terceros.

### 6.3 Vídeo de demostración

El vídeo de la página principal se muestra primero como una imagen alojada en nautaz.dev. Nada de
YouTube se carga hasta que pulsas el botón de reproducir. Al pulsarlo, el reproductor se carga
desde `youtube-nocookie.com`, un servicio de Google/YouTube, que tratará tus datos según sus
propios [Términos](https://www.youtube.com/t/terms) y su [Política de
Privacidad](https://policies.google.com/privacy). Lo mismo ocurre si abres el vídeo en YouTube
desde el enlace.

### 6.4 Descargas y código fuente

Las descargas y el código fuente están alojados en **GitHub**. Cuando visitas GitHub o descargas
un paquete desde allí, se aplican los [Términos de
Servicio](https://docs.github.com/en/site-policy/github-terms/github-terms-of-service) y la
[Declaración de Privacidad](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)
de GitHub.

### 6.5 Google Analytics (solo con tu consentimiento)

El sitio usa **Google Analytics**, cargado mediante **Google Tag Manager**, servicios de Google
LLC (Estados Unidos). **Solo se carga si pulsas «Aceptar»** en el aviso de cookies; si pulsas
«Rechazar», no eliges nada o tienes JavaScript desactivado, tu navegador no hace ninguna petición
a Google por este motivo.

- **Datos que se tratan:** la dirección IP, que Google usa para deducir tu ubicación aproximada
  (país, región, ciudad); el tipo de dispositivo, el sistema operativo, el navegador, el idioma y
  la resolución de pantalla; las páginas que visitas, la página de procedencia y tus interacciones
  con el sitio (por ejemplo, desplazamientos o clics en enlaces externos); si descargas un
  paquete desde la sección de descarga, cuál (sistema, formato, versión, nombre del archivo y si
  pulsaste el botón recomendado o la lista completa); y los
  identificadores de las cookies `_ga` (distingue a los usuarios) y `_ga_<id>` (mantiene el estado
  de la sesión), que por defecto duran **2 años**.
- **Finalidad:** medir de forma agregada la audiencia del sitio (cuántas visitas recibe, desde
  dónde, qué páginas se leen y qué paquetes se descargan) para mejorarlo. No se usa para publicidad ni para identificarte.
- **Base:** tu autorización, que das al pulsar «Aceptar» (sección 9). Puedes retirarla en cualquier
  momento con el enlace **«Preferencias de cookies»** del pie del sitio: desde ese momento no se
  vuelve a cargar Google Analytics y el sitio borra las cookies `_ga` y `_ga_<id>` de nautaz.dev
  que pueda leer. También puedes borrar las cookies de Google en cualquier momento desde la
  configuración de tu navegador.
- Más información: [Política de Privacidad de Google](https://policies.google.com/privacy) y
  [Cómo utiliza Google la información de los sitios que usan sus
  servicios](https://policies.google.com/technologies/partner-sites).

## 7. Mensajes a contact@nautaz.dev

Si escribes a contact@nautaz.dev, el Responsable trata tu nombre, tu dirección de correo y el
contenido del mensaje (y los datos que decidas incluir en él).

- **Finalidad:** responder tu mensaje y conservar un registro de la solicitud y de su respuesta
  (por ejemplo, para atender una consulta o un reclamo sobre tus datos).
- No se usan para enviarte publicidad ni boletines, y no se comparten con terceros, salvo el
  proveedor del servicio de correo que los almacena por cuenta del Responsable o cuando una
  autoridad competente lo exija.
- Te pedimos no enviar datos sensibles (por ejemplo, de salud) ni datos de otras personas que no
  sean necesarios.

## 8. El software Nautaz Browser

Nautaz Browser se ejecuta **en tu equipo**. No tiene telemetría ni cuentas de usuario y no envía
tus datos al Responsable.

- **Tus datos se quedan en tu equipo y bajo tu control:** perfiles de navegación, capturas de
  pantalla, grabaciones, evidencia, informes, las cookies y el `localStorage` que importes desde
  un navegador instalado en tu equipo (solo de los dominios que elijas; los valores nunca se
  muestran en las salidas) y los archivos de estado cifrados, cuya clave se guarda en el llavero
  del sistema operativo.
- **Tráfico de red por iniciativa tuya:** las páginas que abres tú o tu agente; las consultas
  a CrUX de Google con tu propia clave de API (`NAUTAZ_CRUX_API_KEY`), si las usas; las
  actualizaciones o el motor Chromium que le pides descargar de GitHub; y Firefox, si lo pides,
  que se descarga de Mozilla (`archive.mozilla.org`).
- **Una petición automática, que puedes apagar:** desde la versión 0.11.0, al arrancar y una vez
  al día, Nautaz descarga el archivo `https://nautaz.dev/latest.json` para saber si hay una
  versión nueva. La petición no lleva ningún identificador, ni el número de tu versión, ni nada
  sobre ti o tu uso; como cualquier visita a este sitio, llega a Cloudflare con tu dirección IP y
  el nombre del programa, `nautaz` (sección 6). No se descarga ni se instala nada hasta que lo
  apruebas. Se apaga en Ajustes › Actualizaciones, con `nautaz update auto-check off` o con la
  variable de entorno `NAUTAZ_NO_UPDATE_CHECK=1`.
- **Agentes de IA:** los agentes que conectes (Claude Code, Codex, Cursor u otros) son productos de
  terceros sujetos a sus propios términos y políticas. Nautaz no les envía datos por su cuenta: tu
  agente lee lo que tú le permites leer.
- **Datos de terceros:** si usas el software para tratar datos personales de otras personas (por
  ejemplo, en páginas, capturas, grabaciones o cookies), tú decides sobre ese Tratamiento y eres
  responsable de contar con una base legal para hacerlo. El Responsable de esta política no
  accede a esos datos.

## 9. Autorización

El Tratamiento requiere la autorización previa e informada del Titular (artículo 9 de la Ley 1581
de 2012), que puede darse por escrito, de forma oral o mediante conductas inequívocas que
permitan concluir razonablemente que se otorgó; el silencio nunca equivale a autorización
(artículo 2.2.2.25.2.4 del Decreto 1074 de 2015).

- Al pulsar «Aceptar» en el aviso de cookies autorizas, de forma expresa, el Tratamiento descrito
  en la sección 6.5, incluido el envío de esos datos a Google en Estados Unidos. Sin esa acción no
  se carga Google Analytics. Tu elección queda guardada en tu navegador (sección 6.2).
- Al escribir a contact@nautaz.dev después de conocer esta política, autorizas el Tratamiento
  descrito en la sección 7.
- Los datos técnicos de la sección 6.1 son los mínimos necesarios para que tu navegador reciba
  las páginas que pides; esta política te informa de ellos antes de que navegues por el resto del
  sitio.

Puedes revocar tu autorización o pedir la supresión de tus datos en cualquier momento (sección 12),
salvo cuando exista un deber legal o contractual de conservarlos.

## 10. Encargados, terceros y transferencias internacionales

- **Cloudflare, Inc.** (Estados Unidos) presta la infraestructura que sirve el sitio y trata los
  datos técnicos de la sección 6.1 por cuenta del Responsable, como **Encargado**, según sus
  condiciones de servicio y su [anexo de tratamiento de
  datos](https://www.cloudflare.com/cloudflare-customer-dpa/). Esto es una **transmisión**
  internacional (artículo 2.2.2.25.5.1 del Decreto 1074 de 2015). Para algunos fines propios, como
  la seguridad de su red, Cloudflare actúa bajo su [política de
  privacidad](https://www.cloudflare.com/privacypolicy/).
- **Google LLC** (Estados Unidos) presta Google Analytics y Google Tag Manager. Para la
  analítica de la sección 6.5 trata los datos por cuenta del Responsable, como **Encargado**,
  según las condiciones de Google Analytics y sus condiciones de tratamiento de datos: es una
  **transmisión** internacional (artículo 2.2.2.25.5.1 del Decreto 1074 de 2015), que además
  cuenta con tu autorización expresa (artículo 26, literal a, de la Ley 1581 de 2012). Google
  puede tratar estos datos en Estados Unidos y en otros países donde opera.
- **Google/YouTube** (al reproducir el vídeo) y **GitHub** no son Encargados del Responsable:
  actúan como responsables independientes cuando tú decides reproducir el vídeo, visitar GitHub o
  descargar desde allí.
- El Responsable **no vende ni transfiere** datos personales a terceros. Si en el futuro fuera
  necesaria una transferencia internacional, se haría según el artículo 26 de la Ley 1581 de 2012.

## 11. Datos sensibles y de niños, niñas y adolescentes

El Responsable no pide ni trata datos sensibles. El sitio y el software están dirigidos a
profesionales y no a niños, niñas o adolescentes. El artículo 7 de la Ley 1581 de 2012 asegura el
respeto de sus derechos prevalentes; si un menor de edad nos escribe, sus datos solo se usarán
para responder, respetando su interés superior (artículo 2.2.2.25.2.9 del Decreto 1074 de 2015),
y su representante legal puede pedir su supresión.

## 12. Tus derechos

Como Titular tienes derecho, según el artículo 8 de la Ley 1581 de 2012, a:

1. Conocer, actualizar y rectificar tus datos personales.
2. Pedir prueba de la autorización que diste, salvo cuando la ley no la exija.
3. Ser informado, previa solicitud, del uso que se ha dado a tus datos.
4. Presentar quejas ante la Superintendencia de Industria y Comercio por infracciones a la ley,
   después de agotar el trámite de consulta o reclamo ante el Responsable.
5. Revocar la autorización y pedir la supresión de tus datos cuando no se respeten los
   principios, derechos y garantías constitucionales y legales.
6. Acceder gratuitamente a tus datos personales objeto de Tratamiento.

## 13. Cómo ejercer tus derechos

Escribe a [contact@nautaz.dev](mailto:contact@nautaz.dev) indicando tu nombre, la forma de
contactarte, qué pides y, si es un reclamo, los hechos y los documentos que quieras aportar. Para
proteger tus datos, podremos pedirte que confirmes tu identidad antes de entregarlos. Pueden
ejercer los derechos el Titular, sus causahabientes, su representante o apoderado.

### 13.1 Consultas (artículo 14 de la Ley 1581 de 2012)

Para conocer la información que se tiene sobre ti. Se responde en un máximo de **diez (10) días
hábiles** desde que se recibe. Si no es posible en ese plazo, te informaremos el motivo y la
nueva fecha, que no superará **cinco (5) días hábiles** adicionales.

### 13.2 Reclamos (artículo 15 de la Ley 1581 de 2012)

Para corregir, actualizar o suprimir datos, revocar la autorización o señalar un posible
incumplimiento:

- Si el reclamo está incompleto, te pediremos completarlo dentro de los **cinco (5) días**
  siguientes a su recepción. Si pasan **dos (2) meses** desde ese requerimiento sin que lo
  completes, se entenderá que desististe.
- Una vez completo, en un máximo de **dos (2) días hábiles** se marcarán los datos con la leyenda
  «reclamo en trámite» y su motivo, hasta que se decida.
- Se responde en un máximo de **quince (15) días hábiles** desde el día siguiente a su
  recepción. Si no es posible, te informaremos el motivo y la nueva fecha, que no superará
  **ocho (8) días hábiles** adicionales.

### 13.3 Queja ante la SIC

Después de agotar la consulta o el reclamo ante el Responsable (requisito de procedibilidad del
artículo 16 de la Ley 1581 de 2012), puedes presentar una queja ante la [Superintendencia de
Industria y Comercio](https://www.sic.gov.co).

## 14. Seguridad

El Responsable aplica medidas razonables para proteger los datos que trata: el sitio es
estático, sin bases de datos ni formularios, recoge el mínimo de datos y los mensajes recibidos
no se comparten. Ningún
sistema es completamente seguro; si ocurre un incidente que afecte tus datos, se actuará según la
ley, incluido el aviso a la SIC cuando corresponda.

## 15. Conservación y vigencia de la base de datos

- **Datos técnicos de la visita:** los conserva Cloudflare durante el tiempo que fijan sus
  políticas; el Responsable no guarda copias.
- **Datos de Google Analytics:** Google los conserva durante el plazo configurado en la propiedad
  de Google Analytics, que no supera los 14 meses; las cookies `_ga` y `_ga_<id>` duran 2 años en
  tu navegador salvo que las borres o retires tu consentimiento.
- **Mensajes de contacto:** se conservan mientras sea necesario para responder y llevar registro
  de la solicitud, y se suprimen cuando lo pidas, salvo que exista un deber legal de conservarlos.
- **Vigencia:** la base de datos de mensajes de contacto estará vigente mientras el Responsable
  mantenga el sitio nautaz.dev y el proyecto Nautaz Browser, más el tiempo necesario para cumplir
  deberes legales.

## 16. Registro Nacional de Bases de Datos

Según el artículo 2.2.2.26.1.2 del Decreto 1074 de 2015, modificado por el Decreto 090 de 2018,
deben inscribir sus bases de datos en el Registro Nacional de Bases de Datos las sociedades y
entidades sin ánimo de lucro con activos totales superiores a 100 000 UVT y las personas
jurídicas de naturaleza pública. El Responsable es una persona natural, por lo que no está dentro
de esos supuestos. Esto no lo exime de cumplir la Ley 1581 de 2012.

## 17. Cambios a esta política

Los cambios se publicarán en esta página con una nueva versión y fecha. Si un cambio afecta de
forma sustancial a la identificación del Responsable o a las finalidades del Tratamiento, se
avisará en el sitio antes de aplicarlo o al momento de hacerlo y, si hace falta, se pedirá una
nueva autorización.

## 18. Aviso de privacidad

Esta página hace también de aviso de privacidad: identifica al Responsable (sección 1), describe
el Tratamiento y sus finalidades (secciones 6 a 8), tus derechos (sección 12) y cómo conocer esta
política y sus cambios (sección 17). Está enlazada desde el pie del sitio y desde el aviso de
cookies, que resume la analítica antes de que decidas.

## 19. Idioma

Esta política se publica en español y en inglés. La versión en español es la que prevalece.

---

**Versión 1.3** · En vigor desde la publicación de Nautaz Browser 0.12.0, que añade la descarga opcional de Firefox desde Mozilla (versión 1.2: publicación de la 0.11.0, la búsqueda de versiones; versión 1.1: 9 de diciembre de 2026).
