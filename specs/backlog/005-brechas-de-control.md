# Brechas de control detectadas al operar el navegador

> **Estado:** backlog — brechas observadas y priorizadas; ninguna implementada. Pendiente decidir alcance y convertirlas en requisitos/tareas de S2/S3.

Registro de capacidades que faltaron al controlar Nautaz Browser desde un agente en sesiones reales (2026-10-20): DeepL (cambiar idioma y traducir) y Google (buscar y leer resultados). Cada brecha indica la evidencia observada, su impacto y si la especificación ya la cubre. Las columnas "Evidencia" describen lo ocurrido; la causa se marca como no verificada cuando no se investigó.

Los IDs `B01…` son de este documento. `F##` remite a [S2](../003-control-e2e-observabilidad.md) y [S3](004-plataformas-rendimiento-release.md). "No cubierto" significa que ningún requerimiento F lo exige explícitamente: candidato a añadirse a S2.

## Prioridad alta (bloquearon o forzaron rodeos)

| ID | Brecha | Evidencia observada | Impacto | Cobertura |
| --- | --- | --- | --- | --- |
| B01 | **Teclas especiales y atajos** (Enter, Tab, Escape, flechas, Backspace, Ctrl+A…) | En Google, `type` con `"\r"` insertó un salto de línea en el cuadro (el campo creció a dos líneas) y no lanzó la búsqueda; hubo que hacer clic en "Buscar con Google". | No se puede enviar formularios ni navegar por teclado ni cerrar menús. | F23 (`press`) |
| B02 | **URL final y título de la página actual** | Tras buscar, `status.url` siguió en `https://www.google.com/` con la página ya en resultados (guarda la URL *solicitada*). El agente no sabe dónde está. | No se puede verificar una navegación ni detectar redirecciones. | Nota en S1 (`navigationId`); sin F explícito → no cubierto como requerimiento |
| B03 | **Leer texto de la página** (texto visible, AX/DOM acotado) | Los títulos y descripciones de los resultados se leyeron a partir de capturas (visión), no del DOM. Frágil con tipografía pequeña y sin texto copiable. | Lentitud, coste de tokens y riesgo de errores de lectura. | F21 |
| B04 | **Feedback de acierto en `click` / `type`** (qué elemento recibió el evento) | Un clic en (430,397) con el menú ya cerrado devolvió `accepted:true` sin efecto alguno; `type` tampoco informa si había un campo enfocado. | Fallos silenciosos: solo se detectan mirando otra captura. | F23 (hit test, "fallos explicables"); foco actual → no cubierto |
| B05 | **Esperas por condición** (texto, selector, URL, red inactiva) | La traducción de DeepL se esperó con una pausa fija de 5 s. Para las capturas hubo que construir un helper que espera `frameGeneration` nuevo + 1.2 s sin cambios (heurística). | Pausas ciegas o heurísticas locales; no hay forma de esperar "ya apareció X". | F25 (red inactiva no está explícita) |
| B06 | **Referencias a elementos en vez de coordenadas** | Todo el flujo dependió de coordenadas leídas en capturas (p. ej. banner de cookies de DeepL, selector de idioma). Cambian con el layout, el idioma o el banner. | Scripts frágiles; hay que recapturar antes de cada clic. | F22, F23 |
| B07 | **Detección de navegación iniciada por clic** | Al pulsar "Buscar con Google", `status.phase` siguió en `loaded` y `frameGeneration` apenas cambió justo después; la página de resultados llegó segundos más tarde. No hay evento ni `navigationId` que marque "empezó una navegación nueva". | No se sabe cuándo está lista la página siguiente. | Nota en S1 (`navigationId`, `viewportRevision`); F25 |

## Prioridad media

| ID | Brecha | Evidencia observada | Impacto | Cobertura |
| --- | --- | --- | --- | --- |
| B08 | **Reemplazar/borrar texto** (`fill`, `clear`) | `type` solo inserta en el foco y no borra el valor previo (limitación ya documentada). Para cambiar un campo ya escrito no hay forma directa. | Campos con contenido previo quedan mal. | F23 (`fill`) |
| B09 | **Scroll con control** (a un punto, hasta un elemento, hasta el final, leer posición) | `scroll` rueda siempre en el centro del viewport con `delta_y` cuyo signo es el inverso al intuitivo (positivo = arriba). Para llegar al tercer resultado hubo que adivinar -700 y recapturar. No se puede leer el `scrollY` ni el alto total. | Exploración de páginas largas ineficiente. | F23 (scroll-into-view); posición de scroll y ruedas locales → no cubierto |
| B10 | **Capturas de página completa, elemento y recorte; cursor opcional** | `screenshot` solo devuelve el viewport; `cursorIncluded:false`. Para ver más contenido hay que hacer scroll y repetir. | Más capturas/tokens y no se ve dónde cayó el clic. | F30 |
| B11 | **Popups y enlaces `target=_blank`** | `window.open` devuelve `null` y los popups se bloquean por política (verificado en e2e). Un enlace que abre pestaña nueva se pierde sin aviso. | Flujos de login/OAuth o descargas por popup imposibles. | F36 |
| B12 | **Control de tema, idioma y zona** (color-scheme, locale, timezone, DPR, UA) | Los resultados de Google salieron en **tema oscuro** sin pedirlo, y la home en "Colombia"/español sin elegirlo. No se investigó qué lo determina (no verificado). El agente no puede fijarlo para reproducir. | Capturas y comportamiento no reproducibles entre máquinas. | F29 |
| B13 | **Perfil/caché separado por instancia** | `root_cache_path` no está configurado: lanzar una segunda instancia mientras corría otra falló con `CEF initialize failed` ("Se está abriendo en una sesión de navegador existente"). | Imposible ejecutar varios agentes o pruebas en paralelo. | F45/F47 no lo exigen explícitamente → no cubierto |

## Prioridad baja / ergonomía

| ID | Brecha | Evidencia observada | Impacto | Cobertura |
| --- | --- | --- | --- | --- |
| B14 | **Clic derecho, doble clic, modificadores, hover y arrastre** | Solo existe clic izquierdo simple. | Menús contextuales, selección de texto, drag&drop y tooltips inaccesibles. | F23 (hover, drag, touch); doble/derecho/modificadores no explícitos |
| B15 | **Eventos y diálogos de la página** (alert/confirm/beforeunload), consola, errores JS y red | No hay canal de eventos; no se sabe si la página lanzó un diálogo o falló una petición. | Depuración e2e ciega. | F28, F36 |
| B16 | **Cliente/daemon y planes en una llamada** | Para controlar desde un agente sin pipe abierto hubo que escribir `session_driver.py` + `send.sh`, y un helper local (acción → esperar frame fresco y estable → captura) que debería ser una operación del producto. Un error de ids repetidos del helper devolvió respuestas viejas. | Mucha lógica de cliente duplicada y propensa a errores. | F16, F19 |
| B17 | **Banners de cookies y consentimiento** | En DeepL hubo que cerrar el aviso a mano con un clic por coordenadas. | Ruido recurrente en casi cualquier sitio. | No cubierto (candidato a política opt-in o utilidad) |

## Qué haría falta primero (orden sugerido)

1. **B01 + B04** (`press`, y respuesta de `click`/`type` con elemento destino y foco): desbloquean formularios y dan feedback sin capturas.
2. **B02 + B07** (`navigationId`, URL final, título, evento de navegación): permiten saber dónde se está y cuándo terminó de cargar.
3. **B03 + B05** (texto/AX de la página y esperas por condición): sustituyen la lectura por visión y las pausas.
4. **B06** (referencias vinculadas a documento/revisión) una vez exista el snapshot.
5. **B13** (perfil temporal por instancia) antes de cualquier uso con varios agentes.

Estas brechas se alinean con F16–F25 de S2. Las que no estaban cubiertas ya se redactaron como requerimientos **F49–F55** y criterios añadidos en la sección "Ampliación derivada de pruebas reales" de [S2](../003-control-e2e-observabilidad.md) (con casos de uso UC12–UC15). Estado de implementación: ninguno.
