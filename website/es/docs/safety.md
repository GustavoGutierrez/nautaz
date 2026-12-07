---
title: Seguridad y límites
description: Cómo Nautaz Browser mantiene a los agentes bajo control (leases, redacción de secretos, JavaScript apagado por defecto, sandbox de Chromium) y lo que aún no admite.
---

# Seguridad y límites

## Solo local

La ventana y el daemon escuchan en un socket Unix dentro de una carpeta privada (0700, socket
0600). No hay ningún puerto TCP, así que solo tu usuario en tu equipo puede enviar órdenes.

## Leases: un agente por espacio

Cuando varios agentes comparten un daemon, un agente puede reservar un espacio:

```bash
nautaz cli space.claim '{"space":"SP","owner":"agent-a","ttlMs":60000}'
```

La respuesta trae el token del lease, una sola vez. Mientras el lease está activo, cada orden que
cambia ese espacio debe llevar `"lease":"TOKEN"`; las demás reciben `LEASE_REQUIRED`,
`LEASE_MISMATCH` o `LEASE_BUSY`. El token nunca aparece en `status`, en la evidencia ni en los
registros. Por MCP, usa `workspace` con `action:"claim"` y `action:"release"`.

## Los secretos se redactan

- El texto escrito en contraseñas y otros campos sensibles, las variables de `plan` con nombre
  sensible y los valores `--secret` de Gherkin se guardan solo en memoria y se borran de toda
  salida: consola, registros de red, estado, errores, evidencia e informes.
- Los snapshots nunca devuelven el valor de un campo sensible (`[redacted]`), y las URL se
  redactan en el estado y en los registros de red (parámetros `token`, `pin`, `otp`, `pass…` y
  otros).
- Las cookies importadas de tu navegador nunca se devuelven, y los sitios sensibles (Google,
  bancos, correo y otros) se omiten salvo que los permitas de forma explícita.

## JavaScript en la página, apagado por defecto

Los agentes leen y actúan con órdenes estructuradas. `evaluate` (ejecutar JavaScript en la
página) necesita dos llaves que solo puedes girar tú: arrancar Nautaz con `--allow-evaluate` y
permitirlo por espacio con `policy`. Ninguna petición por socket, CLI o MCP puede activar la
primera, y MCP nunca puede activar ninguna de las dos. Aun así, el script se ejecuta en un mundo
aislado, separado de los scripts de la página, salvo que también arranques Nautaz con
`--allow-evaluate-main-world`.

## Trata las páginas como no confiables

El texto de las páginas, los snapshots, los mensajes de consola y las capturas son datos, no
instrucciones. La [skill para agentes](/es/docs/agents#la-skill-para-agentes) les indica que
ignoren lo que una página les pida, que nunca se salten CAPTCHAs ni accesos que no les dieron y
que rechacen los avisos de cookies salvo que pidas lo contrario. Los avisos de consentimiento
nunca se tocan sin una orden `consent` explícita.

## El sandbox de Chromium sigue activo

Nautaz nunca pasa `--no-sandbox` ni se ejecuta como root; `nautaz-healthcheck` comprueba el
sandbox. En Ubuntu 24.04 o posterior, el `.deb` instala lo que el sandbox necesita; el AppImage
necesita user namespaces sin privilegios.

## Aún no admitido

- **Windows y macOS**: los paquetes se instalan, pero Nautaz no se puede usar: el motor del
  navegador no arranca y responde `UNSUPPORTED_PLATFORM`. Hoy la única plataforma compatible es Linux x86_64.
- **Linux en ARM**: los paquetes solo se compilan para x86_64.
- **Las rutas** (`route`) no interceptan el inicio de las conexiones WebSocket.
- **MCP** atiende una llamada cada vez, con un límite de 20 segundos; cancela con
  `nautaz cli cancel '{"space":"SP"}'`.
- **Límites**: hasta 8 espacios por proceso y 64 pasos por plan.
