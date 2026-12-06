# 039 — Archivos de estado: historial tras `load`, claves, ventana y otras plataformas

> **Estado:** backlog — 2026-12-06 — creada al cerrar la spec 033
> ([`done/033-storage-estado-seguimiento.md`](../done/033-storage-estado-seguimiento.md)) con lo
> que quedó fuera de su alcance.

## Problema

La 033 cerró el cifrado opcional, `state` por nombre (también por MCP), `world:"main"` y la
receta de `route` para terceros. Quedan:

1. **Historial tras `state load`.** La siembra de `localStorage` navega a
   `<origen>/__nautaz_state__` y luego a `about:blank`; la 033 limpia `status.url`, el título y
   los eventos de navegación, pero el historial de Chromium conserva las dos entradas. Medido
   (headless, 2026-12-06): `canGoBack:true` y un `back` deja el espacio en
   `<origen>/__nautaz_state__`; en esa corrida el servidor no recibió ninguna petición
   (probablemente la caché de ida y vuelta), sin garantía de que no ocurra.
2. **Gestión de la clave.** No hay orden para ver, rotar ni borrar el elemento «Nautaz state file
   key» del Secret Service; un archivo cifrado con una clave borrada queda inservible
   (`STATE_KEY_UNAVAILABLE`).
3. **Carpeta de estado en la ventana.** Preferencias no muestra la carpeta `state` (tampoco `har`
   ni `traces`); solo por `artifacts`.
4. **Otras plataformas.** El cifrado solo existe en Linux (Secret Service); en Windows (DPAPI /
   Credential Manager) y macOS (Keychain) responde `STATE_KEY_UNAVAILABLE` (depende de la 034).

## Requisitos

| ID | Requisito | Aceptación |
| --- | --- | --- |
| R1 | Que `back` tras `state load` no vuelva a la página de siembra ni pueda salir a la red | E2E: `canGoBack` y peticiones al servidor tras `back` |
| R2 | Decidir la gestión de la clave del Secret Service | Orden o documentación con su riesgo (borrar = archivos ilegibles) |
| R3 | Decidir si la carpeta `state` aparece en Preferencias | Con la sección de la 019 o razón documentada |
| R4 | Cifrado con el almacén de claves de Windows y macOS | Tras la 034, con E2E en cada plataforma |
