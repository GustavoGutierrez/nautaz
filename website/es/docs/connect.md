---
title: Conectar tu agente
description: Configura Claude Code, Codex, Cursor o cualquier cliente MCP para que lance nautaz mcp con nautaz connect o el asistente «Conectar mi agente», y comprueba la conexión con nautaz doctor.
---

# Conectar tu agente

Tu agente llega a Nautaz a través de `nautaz mcp`, un servidor MCP por stdio. `nautaz connect`
escribe esa entrada en la configuración de tu agente y `nautaz doctor` demuestra que funciona.
Arranca antes la ventana (`nautaz`) o el daemon (`nautaz serve --headless &`): `nautaz mcp`
reenvía cada llamada al que tenga el socket.

## Camino rápido

```bash
nautaz connect list                       # clientes detectados, alcances y estado actual
nautaz connect claude-code --scope project --project .   # vista previa: plan + huella, no escribe nada
nautaz connect claude-code --scope project --project . --apply --expect <huella>
nautaz doctor                             # ejecutable, endpoint, MCP, espacio de prueba aislado
```

Reinicia tu agente para que lea la configuración nueva y pídele que abra una página. `nautaz
doctor` marca el cliente como **agente conectado** cuando el anfitrión ha llamado de verdad a
`nautaz mcp`.

## Clientes

| Cliente | Alcances | Dónde va la entrada |
| --- | --- | --- |
| `claude-code` | `project`, `user` | Proyecto: `.mcp.json` en la carpeta del proyecto. Usuario: con `claude mcp add-json -s user`. |
| `codex` | `user` | Con `codex mcp add`. El alcance de proyecto es `SCOPE_UNSUPPORTED`, con la alternativa manual. |
| `cursor` | `user`, `project` | `~/.cursor/mcp.json` o `<proyecto>/.cursor/mcp.json`. |
| `generic` | manual | Imprime la orden, los argumentos y el JSON para pegar en cualquier cliente MCP. |

```bash
nautaz connect codex --apply                     # alcance de usuario
nautaz connect cursor --scope user --apply       # ~/.cursor/mcp.json
nautaz connect generic --manual                  # qué pegar en otro sitio
nautaz connect cursor --scope user --revert      # quita solo la entrada que escribió Nautaz
```

Con `--json` obtienes un objeto JSON en lugar de texto. Códigos de salida: 0 bien, 1 fallo,
2 uso incorrecto.

## Qué toca `connect` y qué no

- Solo escribe la entrada `nautaz`. Cualquier otro servidor del archivo queda byte a byte.
- La vista previa imprime un plan y una **huella**; `--apply --expect <huella>` se niega con
  `CONFIG_CHANGED` si el archivo cambió desde que lo miraste.
- Un segundo `--apply` da `unchanged`.
- Una entrada `nautaz` que no escribió Nautaz es un `CONFLICT` y se queda como está; un JSON no
  válido es `CONFIG_INVALID`.
- `--revert` quita solo la entrada que escribió Nautaz y se niega si la editaste a mano
  (`REVERT_CONFLICT`).
- Las escrituras son atómicas. Probado con Claude Code 2.1.339 y Codex 0.174.0.

## Desde la ventana: «Conectar mi agente»

Sin terminal, la ventana hace lo mismo en tres pasos. Ábrelo desde el espacio de trabajo vacío o
desde Ajustes › Agentes:

1. **Elegir** el agente.
2. **Configurar**: elige el alcance (y la carpeta del proyecto, con el selector de carpetas del
   sistema), revisa el cambio como un diff solo de la entrada `nautaz` (los demás servidores
   solo se cuentan) y luego **Aplicar**, **Copiar** la alternativa manual o **Revertir** un cambio
   que hizo.
3. **Verificar**: las etapas de `doctor` se ejecutan contra el socket de la ventana y muestran tres
   niveles: configurado, servidor comprobado, agente conectado.

Usa el mismo código que `nautaz connect`, así que las entradas y las huellas son idénticas.
Cerrar el asistente no escribe nada.

## Comprobar la conexión: `nautaz doctor`

```bash
nautaz doctor --json
nautaz doctor --client claude-code
nautaz doctor --no-isolated            # sin el espacio de prueba
```

| Etapa | Comprueba |
| --- | --- |
| `executable` | El binario `nautaz` que lanzarán los clientes. |
| `endpoint` | Una ventana o un `serve` en marcha en el socket. |
| `mcp` | Arranca `nautaz mcp`, completa el saludo inicial y lista las cinco herramientas. |
| `isolated` | Abre un espacio temporal, carga una página de prueba local, lee una marca y siempre cierra el espacio. |

Por cliente informa `configured`, `serverVerified` y `agentConnected`. Cada etapa fallida trae un
`code`, un `message` y la `action` que hay que hacer. Sale con 0 si pasan todas las etapas
comprobadas y con 1 si no.

## Configuración manual

Cualquier cliente que acepte `mcpServers` puede lanzar Nautaz directamente:

```json
{
  "mcpServers": {
    "nautaz": {
      "command": "nautaz",
      "args": ["mcp"]
    }
  }
}
```

Añade `"--socket", "/ruta/a/nautaz.sock"` a `args` si la ventana o el daemon usan otro socket.
Con Claude Code también puedes ejecutar `claude mcp add nautaz -- nautaz mcp`.

## Siguiente paso

[Herramientas MCP y skill](/es/docs/agents): qué puede hacer tu agente una vez conectado.
