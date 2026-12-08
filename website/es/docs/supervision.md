---
title: Supervisión y perfiles de QA
description: Ve qué agente actuó en cada espacio, pausa o revoca un cliente, comparte espacios con seguridad mediante leases y conserva un inicio de sesión de prueba entre reinicios con perfiles de QA.
---

# Supervisión y perfiles de QA

Varios agentes pueden compartir un mismo Nautaz. Ves quién hizo qué, puedes parar a cualquiera y
los *leases* evitan que dos agentes se peleen por el mismo espacio. Los perfiles de QA mantienen
iniciada una cuenta de prueba sin darle la contraseña a ningún agente.

## Quién actúa

Cada petición lleva el nombre del cliente que la envió: el nombre del propio anfitrión MCP (por
ejemplo `claude-code` o `codex-mcp-client`) para `nautaz mcp`, `cli` para `nautaz cli` y
`gherkin` para el ejecutor. Un script de la CLI puede ponerse nombre:

```bash
NAUTAZ_CLIENT_NAME=revision-nocturna nautaz cli navigate '{"space":"SP","url":"https://example.com/"}'
```

Dónde se ve:

- **Cabecera del panel**: un distintivo con el cliente que cambió el espacio por última vez, con su marca y un nombre corto (Claude Code, Codex, Cursor); el tooltip lleva el `clientInfo` exacto y su versión.
  «Cliente local» es un cliente sin identidad; «Tú (ventana)» eres tú, con el Control manual.
- Pestaña **Actividad** del inspector, filtrada por cliente.
- `activity` desde la CLI, con `client`, `via` y `connection` en cada entrada y un filtro `from`.

::: warning El nombre es una etiqueta, no un permiso
Los clientes se ponen el nombre ellos mismos, así que se puede falsificar. No concede nada. Los
*leases* (abajo) son la única autoridad sobre un espacio.
:::

## Pausar, reanudar o revocar un cliente

Desde Ajustes › Agentes o desde la CLI:

```bash
nautaz cli connections '{}'                                              # lista, con los ids
nautaz cli connections '{"action":"pause","connection":"mcp-1a2b"}'
nautaz cli connections '{"action":"resume","connection":"mcp-1a2b"}'
nautaz cli connections '{"action":"revoke","connection":"mcp-1a2b"}'
```

| Estado | Efecto |
| --- | --- |
| En pausa | Cada cambio nuevo de ese cliente se rechaza con `CONNECTION_PAUSED` antes de llegar a la página. Las lecturas, `wait`, `cancel` y `space.release` siguen funcionando. Solo tú lo reanudas. |
| Revocado | Cada petición nueva se rechaza con `CONNECTION_REVOKED` hasta que el cliente se vuelva a conectar (una sesión MCP nueva es una conexión nueva). |

Una orden que ya estaba en marcha cuando pausaste termina, o se para con `cancel`. La lista dice
entonces qué aplicó (`afterPause`: `full`, `partial` o `none`, y los pasos hechos de un plan);
Ajustes muestra, por ejemplo, «plan en curso al pausar · aplicado en parte · pasos: 3 de 5». Por
MCP un agente solo puede listar las conexiones: nunca pausa ni revoca a otro agente.

## Leases: un agente por espacio

Cuando varios agentes comparten un daemon, un agente reserva un espacio:

```bash
nautaz cli space.claim '{"space":"SP","owner":"agente-a","ttlMs":60000}'
```

La respuesta trae el token del *lease*, una sola vez. Mientras esté activo, cada orden que cambie
ese espacio debe llevar `"lease":"TOKEN"`; las demás reciben `LEASE_REQUIRED`, `LEASE_MISMATCH` o
`LEASE_BUSY`. Las lecturas no lo necesitan. El token nunca aparece en `status`, la evidencia ni
los registros, y el *lease* caduca tras `ttlMs` (hasta 5 minutos). Por MCP se usa `workspace` con
`action:"claim"` y `action:"release"`. `cancel` no libera un *lease*.

## Perfiles de QA

Un perfil de QA es un perfil de navegador con nombre, con sus propias cookies y su almacenamiento,
que sobrevive a los reinicios. Inicias sesión una vez a mano; después, cualquier espacio abierto
en ese perfil ya tiene la sesión iniciada. El agente nunca ve la contraseña.

1. En la ventana, abre Ajustes › **Perfiles de QA**, crea un perfil (por ejemplo `qa-tienda`) y
   elige **Abrir espacio**.
2. En el menú del espacio (**…**), activa el **Control manual** e inicia sesión tú en el sitio.
   **Esc** sale del control manual.
3. Cierra el espacio: la sesión se guarda en el perfil.
4. A partir de ahora, abre un espacio en él:

```bash
nautaz cli space.create '{"profile":"qa-tienda"}'
```

Por MCP el agente usa `workspace` `create` con `profile`, y `workspace profiles` para listarlos.
Desde la CLI también puedes gestionarlos directamente:

```bash
nautaz cli profiles '{"action":"create","name":"qa-tienda"}'
nautaz cli profiles '{}'
nautaz cli profiles '{"action":"delete","name":"qa-tienda","confirm":true}'
```

- Los nombres llevan minúsculas, dígitos, `-` y `_` (hasta 40 caracteres); hasta 32 perfiles.
- Un perfil está abierto en un solo espacio a la vez, también entre procesos de Nautaz
  (`PROFILE_BUSY`).
- El espacio trabaja sobre una copia que se guarda de vuelta al cerrarlo (también con
  `shutdown`). Las cookies de sesión se conservan 30 días después de cerrar el espacio.
- Un espacio sin `profile` sigue siendo efímero y nunca ve los datos de un perfil.
- Crear y borrar perfiles es cosa tuya: los agentes pueden listarlos y abrir espacios en ellos,
  nada más.
- Los perfiles viven en `~/.local/share/nautaz/qa-profiles` (`%LOCALAPPDATA%\nautaz\qa-profiles`
  en Windows) o en `NAUTAZ_QA_PROFILES_DIR`.

Los perfiles de QA son la forma de reutilizar un inicio de sesión en Windows y macOS, donde
importar las cookies de un navegador instalado todavía no está activado
([Sesiones](/es/docs/sessions)).
