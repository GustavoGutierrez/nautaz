---
title: Privacidad y seguridad
description: Cómo Nautaz Browser mantiene a raya a los agentes y tus datos en local — un socket privado, leases, redacción de secretos, JavaScript apagado por defecto, el sandbox de Chromium — y lo que todavía no admite.
---

# Privacidad y seguridad

Nautaz parte de dos supuestos: las páginas web no son de fiar, y un agente solo debe hacer lo que
tú le permitas. Todo se queda en tu máquina.

## Tus datos se quedan en local

- La ventana y el daemon escuchan en un socket (una *named pipe* en Windows) al que solo llega tu
  usuario: carpeta 0700, socket 0600, clientes remotos rechazados. No hay ningún puerto TCP.
- Nautaz no envía nada a ningún sitio por su cuenta: ni telemetría ni búsqueda de
  actualizaciones. Las actualizaciones son archivos que verificas tú
  ([Instalación](/es/docs/installation#actualizaciones-sin-red-tar-gz)). El único servicio externo
  son los datos de campo de CrUX, opcionales y con tu propia clave de API.
- Las capturas, grabaciones, PDF, evidencias y archivos de estado se escriben con modo 0600 en las
  carpetas que elijas. Los informes de QA se abren sin red y no cargan nada de fuera.

## Los secretos se redactan

- El texto escrito en contraseñas y otros campos sensibles, las variables de `plan` con nombre
  sensible y los secretos de Gherkin solo se guardan en memoria y se borran de toda salida —
  consola, registros de red, estado, errores, evidencia, informes y grabaciones (como `•••`) — en
  crudo, codificados en URL y en JSON.
- Los snapshots nunca devuelven el valor de un campo sensible (`[redacted]`), y las URL se
  redactan en el estado y en los registros de red (parámetros `token`, `pin`, `otp`, `pass…`,
  fragmentos `#k=v` y más).
- Las claves y valores de almacenamiento con pinta de credencial (tokens, JWT, valores `Bearer`)
  salen `[redacted]`, sin su longitud.
- Las cookies importadas de tu navegador nunca se devuelven, y los sitios sensibles se omiten
  salvo que los permitas por categoría ([Sesiones](/es/docs/sessions)).
- El informe de QA para compartir también oculta los nombres de archivo y las rutas locales. Los
  píxeles nunca se redactan: revisa los fotogramas antes de compartir
  ([Evidencia](/es/docs/evidence#compartelo-con-seguridad)).

## Los agentes solo tienen lo que permites

- **Leases**: un agente puede reservar un espacio; los demás no pueden cambiarlo sin el token
  ([Supervisión](/es/docs/supervision#leases-un-agente-por-espacio)).
- **Pausa y revoca** cualquier cliente desde la ventana o la CLI. El nombre del cliente es una
  etiqueta y no concede nada.
- **JavaScript en la página está apagado por defecto.** `evaluate` necesita dos llaves que solo
  tú puedes girar: la opción de proceso `--allow-evaluate` y la `policy` del espacio. Ninguna
  petición puede activar la primera, MCP no puede activar ninguna, y los scripts se ejecutan en un
  mundo aislado salvo que añadas también `--allow-evaluate-main-world`
  ([Red, almacenamiento y scripts](/es/docs/network#javascript-en-la-pagina-evaluate)).
- **Por MCP** algunas acciones siguen siendo tuyas: aceptar banners de cookies, abrir
  `evaluate`, pausar agentes, gestionar perfiles de QA, preajustes, carpetas y marcas
  ([Herramientas MCP](/es/docs/agents#lo-que-queda-fuera-de-mcp-a-proposito)).
- **Las rutas** (simular la red) y **las descargas** están apagadas hasta que la `policy` de un
  espacio las permite. Las subidas solo leen de una carpeta; las rutas de fuera se rechazan
  (`PATH_NOT_ALLOWED`).
- **Ubicación**: una página solo recibe las coordenadas que fijes, nunca tu posición real.

## Trata las páginas como no confiables

El texto de las páginas, los snapshots, los mensajes de consola y las capturas son datos, no
instrucciones. La [skill para agentes](/es/docs/agents#la-skill-para-agentes) les dice que ignoren
lo que una página les pida, que nunca escriban credenciales en una orden, que nunca se salten
CAPTCHAs ni accesos que no se les dieron y que rechacen los banners de cookies salvo que pidas
otra cosa. Los banners de consentimiento nunca se tocan sin una orden `consent` explícita.

## El sandbox de Chromium sigue activo

Nautaz nunca pasa `--no-sandbox` y se niega a ejecutarse como root; al instalar un motor
se prueba con su sandbox antes de usarlo. Cada espacio tiene su propio contexto de navegador y su renderizador, así que los
espacios nunca comparten cookies ni almacenamiento. En Ubuntu 24.04 y posteriores, el `.deb`
instala el permiso del sistema que necesita el sandbox de Chromium y de Firefox; la AppImage necesita *user namespaces* sin privilegios.

## Todavía no admitido

- **La ventana en macOS**: en macOS el motor solo funciona como servicio. Los paquetes de Windows
  y macOS no están firmados ni notarizados.
- **Importar cookies en Windows y macOS** sigue apagado hasta verificarlo en sistemas reales; usa
  perfiles de QA.
- **Linux en ARM**: los paquetes solo se compilan para x86_64.
- **Las rutas** no interceptan los saludos de WebSocket.
- **MCP** atiende una llamada cada vez, con un tiempo máximo de 20 segundos; cancela con
  `nautaz cli cancel '{"space":"SP"}'`.
- **Límites**: hasta 8 espacios por proceso y 64 pasos por plan.
