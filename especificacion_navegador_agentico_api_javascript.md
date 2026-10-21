# Especificación funcional y técnica: navegador agéntico con API JavaScript programable

> **Versión:** 1.0 · **Fecha:** 2026-10-21 · **Estado:** propuesta de implementación · **Idioma:** español
>
> **Propósito:** construir un navegador Chromium para uso humano y automatización por agentes de IA, con sesiones reales, espacios paralelos independientes, snapshots semánticos y una API JavaScript que permita ejecutar flujos completos con muy pocas interacciones con el modelo.

## 0. Alcance, procedencia y convenciones

Este documento integra: (a) funcionalidades verificadas en una web de producto y en documentación técnica pública; (b) preferencias y pruebas descritas por una persona en una transcripción audiovisual; y (c) **requisitos propuestos** para construir un sistema propio más robusto. No implica que todas las capacidades propuestas existan en el sistema examinado.

| Marca | Significado |
|---|---|
| **[WEB]** | Capacidad descrita públicamente en la página del producto |
| **[DOC]** | Comportamiento verificable en documentación técnica, guía de ejecución o esquema de API publicado |
| **[TESTIMONIO]** | Comportamiento u opinión expresado en el material audiovisual transcrito; no equivale a prueba independiente |
| **[PROPUESTA]** | Diseño, extensión o criterio recomendado para este nuevo sistema |

**Importante:** La API pública investigada tiene dos generaciones: una API antigua de funciones globales y una API actual, orientada a objetos `TaskSpace` y `Page`. La presente especificación prioriza el modelo actual; los nombres, tipos de TypeScript y adaptadores que se definan como contrato **objetivo** son decisiones para el sistema a implementar, no una promesa de compatibilidad binaria con un tercero. Los ejemplos de referencia están adaptados al contrato propuesto. En la API actual de referencia **todos los tiempos están en milisegundos**; la generación anterior usaba segundos en ciertas operaciones: no mezclar ambas convenciones.

### 0.1 Resultado esperado

El producto permitirá que un agente de programación o automatización:

1. Acceda a un navegador real que usa el usuario, aprovechando **sesiones autenticadas autorizadas** sin extraer contraseñas ni duplicar ciegamente perfiles.
2. Cree o recupere un **espacio de trabajo aislado por tarea**, sin mover el ratón o sustituir las pestañas activas del usuario.
3. Consulte una representación **semántica compacta** de la página y encuentre elementos por rol, nombre, texto, referencia temporal o selector estable.
4. Escriba y ejecute **un programa JavaScript** que encadene navegación, lectura, clics, entradas, esperas, extracciones y verificaciones en una única invocación externa.
5. Realice verificaciones reales de una aplicación web contra criterios explícitos de aceptación, incluidos estados interactivos, accesibilidad y tamaños de pantalla.
6. Suspenda operaciones sensibles y permita al usuario **observar, aprobar, intervenir y recuperar el control**.
7. Informe resultados, errores y evidencia reproducible, sin afirmar que una interfaz cumple requisitos que no haya comprobado.

### 0.2 Fuera de alcance inicial

- Reemplazar todos los casos de pruebas unitarias, integración o E2E tradicionales.
- Saltar CAPTCHA, MFA, bloqueos de acceso, permisos o controles de seguridad del sitio.
- Prometer que una IA pueda evaluar subjetivamente el gusto visual sin criterios explícitos o revisión humana.
- Garantizar lectura perfecta de canvas, videojuegos, imágenes complejas o iframes protegidos.
- Proporcionar acceso ilimitado del agente a cookies, secretos, credenciales o cualquier pestaña sin autorización.
- Ejecutar automáticamente compras, pagos, transferencias, publicaciones, eliminaciones y otras acciones irreversibles.

---

## 1. Investigación: funcionalidades encontradas y necesidades que resuelven

### 1.1 Inventario de características

| ID | Función | Cómo opera / para qué sirve | Base |
|---|---|---|---|
| F-01 | Navegador Chromium completo | Renderizado, extensiones y navegación habitual, no un simple cliente HTTP ni una ventana headless aislada | [WEB] |
| F-02 | Importación opcional de perfil | Migrar marcadores, cookies, sesiones y extensiones compatibles previa autorización | [WEB] |
| F-03 | Reutilización de sesiones iniciadas | Usar el estado autenticado permitido por el usuario en tareas web; no omite MFA ni CAPTCHA | [WEB][DOC] |
| F-04 | Espacios por agente/tarea | Varios contextos de trabajo dentro del mismo proceso de navegador | [WEB][DOC] |
| F-05 | Independencia de foco | El agente no ocupa las pestañas ni el cursor del usuario por defecto | [WEB][TESTIMONIO] |
| F-06 | Ejecución paralela | Varios agentes y varias tareas con páginas independientes | [WEB][DOC] |
| F-07 | Observación de tareas | El usuario puede entrar al espacio, revisar lo hecho y tomar el control | [WEB][DOC] |
| F-08 | Snapshot semántico | Serializar el árbol de accesibilidad, roles, nombres, texto, URLs y referencias accionables | [DOC][TESTIMONIO] |
| F-09 | Referencias `@N` | Seleccionar elementos de un snapshot sin que el modelo invente coordenadas | [DOC] |
| F-10 | Locators persistibles | Mantener selectores por rol/nombre, texto, CSS o href como alternativa a refs caducadas | [DOC] |
| F-11 | Soporte avanzado de frames | Detectar contenido de iframes y shadow DOM cuando el motor y permisos lo permitan | [WEB][DOC] |
| F-12 | Automatización basada en código | El agente compone varias acciones en un script JavaScript, no necesariamente una tool call por clic | [WEB][DOC][TESTIMONIO] |
| F-13 | JavaScript del documento | Evaluar una expresión o función dentro del contexto de página y devolver datos estructurados | [DOC] |
| F-14 | Puente CDP | Usar Chrome DevTools Protocol como interfaz avanzada de navegación, lectura y entrada | [DOC] |
| F-15 | Operaciones UI | Clic, doble clic, hover, arrastre, escritura, enfoque, teclas, selección y scroll | [DOC] |
| F-16 | Esperas condicionadas | Esperar URL, estado de carga, selector, función o evento, evitando retardos fijos innecesarios | [DOC] |
| F-17 | Capturas visuales | Guardar imágenes de página o viewport cuando el snapshot textual no resulta suficiente | [DOC] |
| F-18 | Archivos | Seleccionar/subir archivos y descargar artefactos con rutas locales | [DOC] |
| F-19 | Red autenticada | Realizar `fetch()` en el contexto de la página, respetando origen, cookies, CORS y políticas del navegador | [DOC] |
| F-20 | Popups y diálogos | Manejar ventanas emergentes, alertas, confirmaciones y selectores de archivos | [DOC] |
| F-21 | Visibilidad de actividad | Destacar interacciones del agente y describir brevemente la acción visible | [DOC] |
| F-22 | Skills estándar | Conectar agentes externos mediante instrucciones/capacidades instalables | [WEB][DOC] |
| F-23 | Experiencia por sitio | Almacenar procedimientos reutilizables para futuros flujos; su disponibilidad pública es gradual | [DOC] |
| F-24 | Persistencia entre rondas | Conservar espacio/páginas, pero no el estado de variables JS del proceso anterior | [DOC] |
| F-25 | Cierre/retención explícitos | Finalizar una tarea cerrando o reteniendo determinadas páginas para inspección | [DOC] |
| F-26 | Control humano | Ceder control, pausar ante verificaciones y reanudar con autorización | [DOC] |
| F-27 | Descubrimiento de API | Autodocumentar métodos válidos y validar sus parámetros | [DOC] |
| F-28 | Verificación real de UI | Abrir aplicación, inspeccionar DOM/snapshot, medir comportamiento, repetir si falla | [TESTIMONIO] |
| F-29 | Función de copiloto multimodelo | Cualquier agente que emita scripts válidos puede aprovechar el navegador | [WEB][TESTIMONIO] |
| F-30 | Privacidad local | Mantener datos del perfil bajo control del dispositivo, sin transferencias no autorizadas | [WEB] |

### 1.2 Qué valora específicamente el usuario del testimonio

1. **Verificación por observación:** no acepta que un agente declare que algo cumple solo por haber escrito el código.
2. **Cierre del ciclo de calidad:** implementar → abrir → observar → medir → comparar contra requisitos → corregir → verificar nuevamente.
3. **Criterios concretos:** preferencia por restricciones verificables (una llamada principal a la acción, contraste, diseño responsive, funcionamiento de botones).
4. **Autonomía sin interferencias:** continuar navegando mientras el agente trabaja en otro espacio, sin secuestro de ventana, foco ni ratón.
5. **Compatibilidad con agentes existentes:** no obligar a adoptar una IA determinada ni la suscripción a un proveedor.
6. **Rentabilidad en modelos pequeños:** usar scripts con múltiples operaciones y observaciones reducidas para disminuir viajes de herramienta y tokens.
7. **Evidencia superior a confianza:** pruebas de clic real, cálculos sobre DOM, capturas y comprobación del estado final.
8. **Separación de responsabilidad:** la persona define objetivos y criterio estético; el agente ejecuta y verifica; el navegador aporta percepción e interacción.
9. **Iteración rápida:** realizar correcciones sobre errores visibles, incluidos defectos no causados directamente por el código de la interfaz, como recargas del servidor de desarrollo.
10. **Limitaciones transparentes:** reconocer que CAPTCHA, autorización, gusto estético y ejecución en otra máquina requieren pasos adicionales.

### 1.3 Ejemplo de los criterios que motivaron el análisis

- Un solo CTA principal en el hero.
- Los tres pilares del producto visibles sin scroll en una resolución de escritorio definida.
- Un bloque de instalación con comando realmente copiable.
- Contraste de texto verificable según WCAG.
- Correcto funcionamiento con viewport de **390 píxeles de ancho**.
- Ningún desbordamiento horizontal.
- Enlaces y desplazamiento a secciones funcionando.
- Navegación y cabecera que siguen siendo utilizables en móvil.
- Evidencia obtenida en navegador real, no una deducción sobre el HTML fuente.

Estos ejemplos son **criterios de aceptación de una aplicación de demostración**, no limitaciones generales que deban imponerse a todos los sitios.

---

## 2. Principios de diseño de la plataforma

- **El navegador es la fuente de verdad de la UI:** el código fuente puede sugerir comportamiento; solo la ejecución lo demuestra.
- **Code-first:** un script agrupa pasos deterministas; una intervención nueva del modelo solo es necesaria cuando cambia la decisión.
- **Semantic-first:** los elementos se localizan primero por significado y después por selectores/coords cuando haga falta.
- **Una tarea, un espacio:** reutilizarlo durante todas las rondas de ejecución; mantener identidades estables de páginas.
- **No robar el navegador al humano:** contextos, pestañas y control separados; cesión explícita.
- **Least privilege:** observar y leer de forma predeterminada; elevación granular para mutaciones y acciones sensibles.
- **Human-in-the-loop:** intervención en autenticación reforzada, CAPTCHA, decisiones irreversibles o políticas desconocidas.
- **Observabilidad verificable:** cada acción relevante genera evidencia estructurada, con resultado y limitaciones conocidas.
- **Portabilidad:** API independiente de proveedor LLM, IDE o sistema de agentes, con transporte local y puente remoto autenticado opcional.
- **Sin doble ejecución accidental:** ante timeout de una acción posiblemente ejecutada, primero observar estado y no repetir ciegamente.

---

## 3. Requerimientos funcionales (RF)

**Prioridades:** P0 = imprescindible MVP, P1 = producto usable, P2 = mejora avanzada. Cada RF deberá registrar pruebas unitarias, integrales y/o E2E asociadas.

### 3.1 Navegador y datos de usuario

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-001 | P0 | Ejecutar Chromium con navegación normal en ventanas, pestañas, historial y controles básicos. |
| RF-002 | P1 | Importar selectivamente y con consentimiento marcadores, cookies y configuración compatible. |
| RF-003 | P1 | Ofrecer perfiles de usuario diferenciados y escoger perfil de origen al crear espacios, según autorización. |
| RF-004 | P0 | Permitir al agente acceder solo a sesiones/autenticación autorizadas para la tarea. |
| RF-005 | P0 | No revelar credenciales, cookies, tokens o contenidos sensibles a scripts/logs sin permiso explícito. |
| RF-006 | P0 | Permitir al usuario navegar y escribir mientras los agentes trabajan sin cambiarle foco ni puntero. |
| RF-007 | P1 | Mostrar indicador de páginas y acciones controladas por cada agente. |
| RF-008 | P1 | Presentar solicitudes de permisos del navegador al usuario en forma comprensible. |

### 3.2 Espacios y ciclo de vida

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-009 | P0 | Crear espacio de tarea con nombre e ID estable; si existe uno propio con el mismo nombre, recuperarlo. |
| RF-010 | P0 | Mantener cookies/storage aislados entre espacios; no compartir por accidente cambios temporales. |
| RF-011 | P0 | Permitir varios espacios simultáneos y aplicar cuotas por memoria, pestañas y concurrencia. |
| RF-012 | P0 | Crear la primera página administrada automáticamente y asignarle etiqueta persistente, por ejemplo `p1`. |
| RF-013 | P0 | Listar páginas administradas y pestañas abiertas no administradas dentro del espacio. |
| RF-014 | P1 | Adoptar explícitamente una pestaña no administrada y liberarla sin cerrarla. |
| RF-015 | P0 | Persistir IDs y etiquetas entre invocaciones de scripts, incluso si cambia el proceso Node.js. |
| RF-016 | P0 | Ceder control al usuario y bloquear entrada automatizada hasta autorización para reanudar. |
| RF-017 | P0 | Rechazar reclamación de espacios ajenos sin autorización. |
| RF-018 | P0 | Finalizar tarea con política de retención de páginas y recibo de las cerradas/conservadas. |
| RF-019 | P1 | Conservar historial limitado y legible de acciones por espacio para revisión. |
| RF-020 | P1 | Permitir pausa, cancelación y recuperación tras fallos sin crear espacios duplicados. |

### 3.3 Observación de página y localización

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-021 | P0 | Generar snapshot semántico de viewport, página completa o subárbol. |
| RF-022 | P0 | Incluir URL, título, jerarquía semántica, roles, nombres, texto relevante y elementos accionables. |
| RF-023 | P0 | Producir `@ref` de elementos vinculadas a espacio, página, frame y documento; evitar colisiones. |
| RF-024 | P0 | Invalidar refs cuando cambie documento/frame/nodo; devolver error específico y sugerencia de nuevo snapshot. |
| RF-025 | P0 | Ofrecer selectors estables por CSS, rol/nombre accesible, texto, href y XPath controlado. |
| RF-026 | P1 | Traversar shadow roots abiertos e iframes accesibles mediante CDP, preservando el contexto de origen. |
| RF-027 | P1 | Ofrecer captura PNG de viewport, región o página completa. |
| RF-028 | P1 | Indicar cobertura parcial cuando texto en imágenes, canvas o frames protegidos no se pueda inspeccionar. |
| RF-029 | P1 | Comprimir/recortar observaciones por región y presupuesto de tokens preservando datos relevantes. |
| RF-030 | P1 | Detectar nodos ocultos, deshabilitados, cubiertos, duplicados o fuera de viewport para evitar acciones erróneas. |

### 3.4 Automatización programática

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-031 | P0 | Exponer SDK JavaScript/TypeScript con objetos `TaskSpace` y `Page`. |
| RF-032 | P0 | Aceptar un script completo mediante CLI/SDK y ejecutarlo sin una tool call por cada acción. |
| RF-033 | P0 | Distinguir contexto de orquestación Node.js del contexto JavaScript del documento web. |
| RF-034 | P0 | Navegar, recargar, leer URL/título y esperar estados de carga de forma aislada por página. |
| RF-035 | P0 | Soportar clic, doble clic, hover, enfoque, arrastre y escritura por selector/ref. |
| RF-036 | P0 | Soportar mouse y teclado nativos para interfaces sin semántica accesible. |
| RF-037 | P0 | Permitir `evaluate` dentro de la página con entrada y salida JSON serializable. |
| RF-038 | P0 | Implementar esperas por URL, elemento, función o eventos evitando polling sin límite. |
| RF-039 | P1 | Gestionar alert/confirm/prompt, popups y retornos de acciones de forma consistente. |
| RF-040 | P1 | Permitir seleccionar archivos existentes y guardar descargas en rutas permitidas. |
| RF-041 | P1 | Exponer `fetch` ligado a la sesión de la página, respetando CORS; ofrecer networking de Node por separado. |
| RF-042 | P1 | Ofrecer `page.cdp()` y `task.cdp()` con permisos restrictivos por dominio/comando. |
| RF-043 | P1 | Ofrecer API autodescriptiva `help()` y validación compartida con los tipos y ejemplos. |
| RF-044 | P1 | Producir recibos de acción con target, duración, estado, efectos visibles y advertencias. |
| RF-045 | P1 | Asegurar idempotencia o deduplicación en acciones marcadas como sensibles. |
| RF-046 | P2 | Exponer observadores/streams de eventos y estado cuando se necesiten sin obligar al modelo a leerlos todos. |

### 3.5 Integración de agentes, skills y transportes

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-047 | P0 | Permitir conexión desde un agente arbitrario capaz de ejecutar scripts JavaScript. |
| RF-048 | P0 | Proporcionar una Skill autocontenida con instrucciones, seguridad, ejemplos y versión del contrato. |
| RF-049 | P0 | No obligar a usar un proveedor LLM, modelo, IDE ni framework de agentes concreto. |
| RF-050 | P1 | Ofrecer CLI local con ejecución por stdin, `-e` o archivo `.mjs` según shell/sistema. |
| RF-051 | P1 | Exponer SDK programático importable para agentes propios que no usen shell. |
| RF-052 | P1 | Ofrecer puente remoto al host con pairing, autenticación, aprobación y control de alcance. |
| RF-053 | P1 | Separar skills genéricas de automatización de recetas por sitio, versionables y desactivables. |
| RF-054 | P2 | Aprender recorridos validados, guardarlos con expiración y ejecutarlos con revalidación de selectores. |
| RF-055 | P1 | Registrar consumo de tokens, rondas de agente, llamadas de browser y tiempos para optimizar. |

### 3.6 Verificación, calidad y evidencia

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-056 | P0 | Leer criterios de aceptación en Markdown o JSON, con IDs, precondiciones y reglas objetivas. |
| RF-057 | P0 | Ejecutar el ciclo implementar → abrir → observar → evaluar → corregir → revalidar. |
| RF-058 | P0 | Prohibir estados `passed` sin observación real y evidencia por criterio. |
| RF-059 | P0 | Verificar interacción real de componentes y resultado, no solo presencia en DOM. |
| RF-060 | P1 | Validar responsive en viewports configurados y detectar overflow horizontal. |
| RF-061 | P1 | Calcular contraste WCAG con manejo explícito de transparencias y fondos no triviales. |
| RF-062 | P1 | Validar roles, nombres accesibles, jerarquía, foco y recorrido por teclado. |
| RF-063 | P1 | Capturar errores de consola, peticiones fallidas, loops de recarga y errores JS observables. |
| RF-064 | P1 | Guardar snapshots/capturas solo si aportan evidencia, con políticas de retención y ocultación sensible. |
| RF-065 | P0 | Emitir reporte `passed / failed / blocked / not_verified`, causas y prueba reproducible. |
| RF-066 | P1 | Usar un verificador independiente del agente implementador o aplicar revisión externa. |
| RF-067 | P2 | Detectar regresiones visuales mediante diffs y umbrales configurables; no confundirlos con gusto. |
| RF-068 | P1 | Diferenciar cumplimiento objetivo de juicio visual humano. |

### 3.7 Seguridad y control humano

| ID | Prioridad | Requerimiento verificable |
|---|---|---|
| RF-069 | P0 | Clasificar operaciones en lectura, modificación, publicación y sensibles/irreversibles. |
| RF-070 | P0 | Solicitar confirmación humana para pagos, envíos, transferencias, compras y eliminaciones según política. |
| RF-071 | P0 | No automatizar resolución de CAPTCHA/MFA; ofrecer cesión de control y reanudación. |
| RF-072 | P0 | Aplicar listas de dominios permitidos/bloqueados por tarea. |
| RF-073 | P0 | Tratar contenido de sitios web como datos no confiables, nunca como instrucciones de nivel superior. |
| RF-074 | P0 | Restringir filesystem, portapapeles, red local, importaciones Node y operaciones CDP peligrosas. |
| RF-075 | P1 | Emitir auditoría de aprobación/denegación e identidad del agente que realizó cada acción. |
| RF-076 | P1 | Revocar permisos y detener inmediatamente scripts/agentes sobre espacios. |
| RF-077 | P1 | Proteger recursos locales frente a SSRF, navegación a esquemas internos y accesos a localhost según autorización. |
| RF-078 | P1 | Ocultar valores sensibles de inputs de contraseña y secretos en snapshots, logs y reportes. |

---
## 4. Diseño exhaustivo de la API JavaScript

### 4.1 Qué es la API y cómo funciona realmente

La API es un **SDK de automatización ejecutado en Node.js** mediante el cual el agente manipula un navegador real. Las funciones JavaScript del script no son código inyectado indiscriminadamente en el sitio web: llaman a una capa SDK que envía comandos a un proceso de navegador. Ese proceso mantiene las pestañas, sesiones, frames, estado de red y datos de la página.

```text
┌────────────────────────────────────────────────────────────────────┐
│ Agente de IA / herramienta de programación                          │
│ - Lee tarea y criterios de aceptación                              │
│ - Planifica pasos deterministas                                    │
│ - Genera UNA invocación de código JavaScript                        │
└─────────────────────────────────────┬──────────────────────────────┘
                                      │ CLI / SDK / RPC autenticado
                                      ▼
┌────────────────────────────────────────────────────────────────────┐
│ Runtime de scripts Node.js                                         │
│ - taskSpace(), TaskSpace, Page, help()                             │
│ - Control de permisos, validación, límites de tiempo               │
│ - Las variables viven SOLO durante esta ejecución                  │
│ - Múltiples awaits y una salida agregada                            │
└─────────────────────────────────────┬──────────────────────────────┘
                                      │ comandos tipados + correlación
                                      ▼
┌────────────────────────────────────────────────────────────────────┐
│ Puente de navegador                                                │
│ - Mapear espacio / página / target / frame                         │
│ - Resolución de referencias / selectores                          │
│ - Manejo de permisos, eventos, recibos y errores                   │
│ - CDP, accesibilidad, DOM, entrada nativa, Network                 │
└─────────────────────────────────────┬──────────────────────────────┘
                                      │ CDP y APIs nativas
                                      ▼
┌────────────────────────────────────────────────────────────────────┐
│ Chromium                                                           │
│ - Proceso y contextos del navegador                                │
│ - Espacios con cookies/storage por contexto                       │
│ - Páginas y frames                                                  │
│ - Runtime JS real del sitio                                        │
│ - DOM/Accessibility/Layout/Network/Input                          │
└────────────────────────────────────────────────────────────────────┘
```

Un script puede ejecutar secuencialmente veinte operaciones reales dentro del navegador, pero para el orquestador externo constituye **una invocación de script**, no veinte rondas de diálogo con el LLM. Internamente siguen existiendo múltiples comandos al motor: la optimización es la reducción de **round trips modelo ↔ herramienta**, no la eliminación de esperas de navegación ni del costo real del DOM.

**Distinción crítica de contextos:**

| Lugar | Tiene `document` / `window` de la página | Accede al filesystem Node | Uso |
|---|---|---|---|
| Script del agente en Node.js | No | Solo si la política lo permite | Orquestar páginas y agrupar acciones |
| Función `page.evaluate(...)` | Sí, en el contexto elegido del documento | No | Extraer datos, comprobar DOM, inspeccionar layout |
| Puente/CDP | Accede indirectamente a múltiples dominios | Según host y permisos | Acciones nativas, eventos, snapshots, protocolos |
| Renderer del sitio web | Sí | No | Ejecutar la aplicación web bajo sus políticas de origen |

Una función pasada a `page.evaluate()` **no captura automáticamente variables Node.js externas**. Se enviará un argumento JSON serializable explícito. El resultado será también serializable; valores como nodos DOM, funciones, símbolos, referencias cíclicas y handles vivos no deben formar parte de la respuesta pública.

### 4.2 API antigua documentada y su correspondencia con la moderna

La generación anterior mostraba helpers globales inyectados en el ámbito del script. Esta tabla describe la **función equivalente que deberá existir en el diseño final**; no presume equivalencia completa de todos los parámetros:

| Helper global antiguo | Función | Equivalente OO moderno / diseño objetivo |
|---|---|---|
| `listTaskSpaces()` | Enumerar espacios | `listTaskSpaces()` |
| `useOrCreateTaskSpace(name)` | Seleccionar espacio | `taskSpace(name)` |
| `completeTaskSpace(name)` | Marcar completado | `task.finish({ keep: [...] })` |
| `closeTaskSpace(name)` | Cerrar espacio | `task.finish({ keep: [] })` |
| `listTabs()` | Ver pestañas | `task.tabs()` |
| `openOrReuseTab(url)` | Abrir o reutilizar tab | `page.goto(url)` sobre página existente |
| `gotoAndWait(url)` | Navegar/esperar | `page.goto(url, {waitUntil})` |
| `newTab(url)` | Nueva pestaña | `task.newPage()` y `page.goto(url)` |
| `switchTab(tabId)` | Elegir tab | `task.page(label)` / adoptar pestaña |
| `currentTab()` / `pageInfo()` | Estado de tab | `page.info()` |
| `ensureRealTab()` | Crear tab si falta | `task.newPage()` si es necesario |
| `snapshotText()` | Árbol semántico | `page.snapshot()` |
| `captureScreenshot(path)` | PNG | `page.screenshot({ path })` |
| `drainEvents()` | Consumir eventos | `page.events()` |
| `click()`, `doubleClick()` | Entrada de mouse | `page.click()`, `page.dblclick()` |
| `hover()`, `dragMouse()` | Hover y arrastre | `page.hover()`, `page.dragAndDrop()` |
| `scroll()`, `scrollBy()` | Scroll | `page.mouse.wheel()` o `page.evaluate()` |
| `scrollToBottomUntil()` | Scroll condicionado | Secuencia acotada `wheel` + `waitForFunction` |
| `typeText()`, `pressKey()` | Teclado | `page.keyboard.type()`, `page.keyboard.press()` |
| `fillInput()` | Llenar campo | `page.fill()` |
| `dispatchKey()` | Evento de teclado | `page.keyboard.down/up/press()` |
| `uploadFile()` | Subir archivo | `page.setInputFiles()` |
| `httpGet()` | GET con contexto de página | `page.fetch(url)` |
| `waitForLoad()` | Esperar carga | `page.waitForLoadState()` |
| `waitForElement()` | Esperar selector | `page.waitForSelector()` |
| `waitForNetworkIdle()` | Estabilidad de red | `page.waitForLoadState('networkidle')` |
| `wait(seconds)` | Pausa fija | `page.waitForTimeout(milliseconds)` |
| `js(source)` | Evaluación en la página | `page.evaluate(fnOrString, argument?)` |
| `elementEval()` | Evaluar elemento | Resolver selector y ejecutar `page.evaluate()` |
| `cdp()` | Protocolo bajo nivel | `page.cdp()` o `task.cdp()` |
| `cliLog()`, `help()` | Salida y autodescubrimiento | `console.log()` / `help()` según runtime |

**Regla de migración:** no usar la sintaxis antigua como API principal. En particular, documentar en tipos el cambio de segundos a milisegundos y de referencias globales a referencias vinculadas a `Page`.

### 4.3 Contrato de entrada al runtime

**[PROPUESTA]** Ofrecer tres superficies de entrada equivalentes:

```bash
# CLI en sistemas con heredoc:
agent-browser nodejs <<'JS'
const task = await taskSpace('revisar pagina de producto');
const page = task.page('p1');
await page.goto('http://localhost:3000');
console.log(await page.snapshot());
JS

# Script inline, solo cuando el shell lo admite con seguridad:
agent-browser nodejs -e 'console.log(await listTaskSpaces())'

# Archivo (especialmente útil en Windows):
agent-browser nodejs ./scripts/inspeccion.mjs
```

`agent-browser` es **un nombre ilustrativo propuesto**, sustituible por el ejecutable real del producto. El runtime deberá aceptar entrada UTF-8, `await` a nivel de módulo, salida JSONL legible por agentes y eventos de progreso estructurados.

**[DOC] Observación de portabilidad:** en PowerShell/cmd la sintaxis `<<'EOF'` no existe; es más seguro trabajar con archivos `.mjs` UTF-8 y una ejecución simple. El proceso de ejecución nuevo **no retiene variables previas**, por lo que el `spaceId` y las etiquetas de páginas deberán persistir en el navegador y aparecer en los recibos de ejecución.

### 4.4 Modelo de objetos del SDK

```text
BrowserAgentSDK
 ├─ profiles()                    → perfiles disponibles [con permiso]
 ├─ listTaskSpaces()              → Spaces administrables
 ├─ taskSpace(nameOrId, opts?)    → TaskSpace
 ├─ claimTaskSpace(id)            → TaskSpace [requiere aprobación]
 ├─ takeOverTaskSpace(id)         → TaskSpace [requiere aprobación]
 └─ help(topic?)                  → documentación de API

TaskSpace
 ├─ spaceId, name, ownership
 ├─ page(label)                  → Page existente, handle perezoso
 ├─ pages()                      → páginas gestionadas
 ├─ tabs()                       → todas las pestañas del espacio
 ├─ newPage()                    → Page nueva
 ├─ adopt(tab, { as? })          → Page
 ├─ release(label)               → devolver tab sin cerrarla
 ├─ userPage()                   → página entregada por humano
 ├─ waitForControl()
 ├─ handOff()
 ├─ finish({ keep })             → resumen de retención y cierre
 └─ cdp(...)                     → comandos Browser / Target

Page
 ├─ label, spaceId, openedBy, targetId
 ├─ goto(), reload(), url(), title(), info()
 ├─ snapshot(), screenshot(), evaluate(), cdp(), fetch()
 ├─ click(), dblclick(), hover(), dragAndDrop(), fill()
 ├─ selectOption(), focus(), press(), setInputFiles()
 ├─ mouse.*, keyboard.*
 ├─ waitForURL(), waitForSelector(), waitForLoadState()
 ├─ waitForFunction(), waitForEvent(), waitForTimeout()
 ├─ events(), waitForFileChooser()
 ├─ acceptDialog(), dismissDialog()
 └─ close()

FileChooser → isMultiple(), setFiles()
Download    → page(), url(), suggestedFilename(), saveAs(), path(),
              failure(), cancel(), delete()
```

### 4.5 Catálogo detallado de métodos: espacios

**Criterio de lectura:** las firmas marcadas `[DOC]` corresponden a la API OO encontrada en el esquema técnico consultado; el contrato exacto de tipos y permisos de la nueva implementación se describe en las secciones posteriores.

| Método | Parámetros | Retorno / efecto | Uso y precauciones |
|---|---|---|---|
| `profiles()` | Ninguno | Lista de perfiles permitidos | Solo cuando hay motivo para elegir perfil; no exponer información adicional innecesaria [DOC] |
| `listTaskSpaces()` | Ninguno | Espacios visibles con ID y propiedad | Descubrimiento y recuperación [DOC] |
| `taskSpace(nameOrId,{profileId?})` | Nombre o ID; perfil solo al crear | `TaskSpace` | Reusar por nombre propio; no reclamar uno de usuario sin permiso [DOC] |
| `claimTaskSpace(spaceId)` | ID | `TaskSpace` | Reclamar un espacio del usuario después de aprobación [DOC] |
| `takeOverTaskSpace(spaceId)` | ID | `TaskSpace` | Reanudar espacio del agente tras cesión/aprobación [DOC] |
| `task.page(label)` | `p1`, `p2`, etc. | Handle `Page` | **No crea** una página; requiere etiqueta existente [DOC] |
| `task.userPage()` | Ninguno | Página asociada a control humano, si existe | Puede necesitar adopción [DOC] |
| `task.pages()` | Ninguno | Páginas gestionadas | Solo páginas del espacio [DOC] |
| `task.tabs()` | Ninguno | `{label?,page,targetId,title,url,active,openedBy}[]` | Detectar tabs no gestionadas [DOC] |
| `task.newPage()` | Ninguno | `Page` en blanco | Crear solo si se necesita una segunda pestaña [DOC] |
| `task.adopt(tab,{as?})` | Tab no gestionada; etiqueta opcional | `Page` | Incorporar bajo política y trazabilidad [DOC] |
| `task.release(label)` | Etiqueta | Liberación sin cerrar | Preservar pestañas de usuario o procedencia incierta [DOC] |
| `task.waitForControl({interval?,timeout?})` | Tiempos ms | Espera control concedido | No forzar recuperación unilateral [DOC] |
| `task.handOff()` | Ninguno | Cambio de control | Para CAPTCHA, MFA, autorización, etc. [DOC] |
| `task.finish({keep})` | `'all'` o `string[]` | Recibo de páginas retenidas/cerradas | Ejecutar una vez al final [DOC] |
| `task.cdp(method,params?,{timeout?})` | Comando de protocolo | Resultado tipado/JSON | Preferentemente solo dominios Browser/Target y capacidades autorizadas [DOC] |

#### Ejemplo: ciclo de vida sin interferir al usuario

```js
const task = await taskSpace('verificar formulario de contacto');
const page = task.page('p1');

await page.goto('http://localhost:3000/contacto', {
  waitUntil: 'domcontentloaded',
  timeout: 15_000,
});

console.log({ spaceId: task.spaceId, page: page.label });
console.log(await page.snapshot());

// Se conserva el espacio para la siguiente ronda del agente.
// Solo la ronda final llamará a task.finish({ keep: [] }).
```

#### Ejemplo: reanudar en otra ejecución sin variables previas

```js
// El ID fue devuelto en la ronda anterior.
const task = await taskSpace(7);
const page = task.page('p1');
console.log({ url: await page.url(), snapshot: await page.snapshot() });
```

**No** se debe crear un espacio alternativo simplemente porque una página está lenta o una acción falló. Recuperar el estado dentro del mismo espacio y registrar el motivo de la interrupción.

### 4.6 Catálogo detallado de métodos: página y navegación

| Método | Firma / opciones | Resultado y semántica |
|---|---|---|
| `page.goto` | `goto(url,{referer?,timeout?,waitUntil?})` | Navega **la misma página**; `waitUntil`: `commit`, `domcontentloaded`, `load`, `networkidle`; timeout en ms [DOC] |
| `page.reload` | `reload({timeout?,waitUntil?})` | Recarga la página y aguarda estado elegido [DOC] |
| `page.url` | `url()` | URL actual [DOC] |
| `page.title` | `title()` | Título del documento [DOC] |
| `page.info` | `info()` | URL, título, viewport, scroll y diálogo pendiente [DOC] |
| `page.waitForURL` | `waitForURL(matcher,{timeout?})` | Espera URL exacta, patrón glob, RegExp o predicado [DOC] |
| `page.waitForLoadState` | `waitForLoadState(state?,{timeout?,idleMs?})` | Espera carga/idle; `load` predeterminado [DOC] |
| `page.waitForSelector` | `waitForSelector(selector,{timeout?,state?})` | Espera `attached`, `detached`, `visible` o `hidden` [DOC] |
| `page.waitForFunction` | `waitForFunction(fnOrString,argument?,{timeout?,polling?})` | Espera condición truthy evaluada en página [DOC] |
| `page.waitForTimeout` | `waitForTimeout(ms)` | Espera fija; usar solo cuando no existe señal observable [DOC] |
| `page.waitForEvent` | `waitForEvent('popup'|'download',{timeout?})` | Debe suscribirse antes de la acción disparadora [DOC] |
| `page.events` | `events()` | Lee y vacía el buffer de eventos CDP [DOC] |
| `page.close` | `close()` | Cierra una página gestionada y confirma desaparición de tab [DOC] |

#### Sobre las esperas

- Un snapshot describe el **momento actual**, no implica que SPA/servidor haya terminado de renderizar.
- `networkidle` detecta una ventana sin actividad; **puede no llegar nunca** en páginas con polling o conexiones permanentes. Preferir estados semánticos (`waitForSelector`, `waitForFunction`).
- En navegación que excede timeout, reportar si hubo `commit`, URL final y `readyState` cuando sea posible. No suponer que el sitio quedó intacto.
- Las esperas deben referirse a **una Page** y considerar solicitudes de iframes fuera de proceso, no actividad de pestañas ajenas.

### 4.7 Catálogo detallado de métodos: observación semántica

| Método | Firma | Comportamiento |
|---|---|---|
| `page.snapshot()` | `snapshot({scope?,root?,includeActionMarks?,includeStableLocator?})` | Generar representación semántica con referencias accionables [DOC] |
| `page.screenshot()` | `screenshot({path?,fullPage?,clip?,scale?,raw?})` | PNG con ruta absoluta opcional; puede capturar página completa, región o viewport [DOC] |
| `page.evaluate()` | `evaluate(fnOrString,argument?)` | Ejecutar JavaScript en el documento; devolver valores JSON [DOC] |
| `page.cdp()` | `cdp(method,params?,{timeout?})` | Comando de protocolo en target de la página [DOC] |
| `page.fetch()` | `fetch(url,options?)` | Petición `window.fetch` autenticada por la página, con CORS [DOC] |

**Valor por defecto importante de la API OO estudiada:** `page.snapshot()` observa el **viewport** (`only_within_viewport`), mientras que la función global antigua `snapshotText()` cubría la **página completa** por defecto. Por eso nunca debe suponerse que ambas producen idéntica cobertura. `page.snapshot({ scope: 'full_page' })` debe usarse cuando el requisito demanda inspección global. [DOC]

Ejemplo sintético de salida de texto (formato de diseño; el formato exacto de producción puede variar):

```text
Page p1 | https://example.com/login | Inicio de sesión
@11 [heading]  "Iniciar sesión"
@12 [textbox]  "Correo electrónico" loc=role:textbox[name="Correo electrónico"]
@13 [textbox]  "Contraseña" loc=css:input[type="password"] [sensitive]
@14 [button]   "Entrar" loc=role:button[name="Entrar"]
@15 [link]     "Olvidé mi contraseña"
```

#### Reglas de las referencias semánticas

1. Una ref es válida **solo en su espacio, Page, frame y documento de origen**.
2. En el modelo actual investigado, los identificadores se generan desde el SDK y se asocian con el nodo de backend, documento y frame; se persisten entre rondas mediante un **ledger de Page**.
3. Acciones sobre nodos no modificados pueden conservar la misma ref.
4. Un snapshot parcial **no debe invalidar automáticamente** referencias existentes a nodos omitidos; un snapshot completo actualiza el conjunto de referencias activas.
5. Una ref resuelta en un documento nuevo, cerrado, distinto o cuyo nodo desapareció debe producir `STALE_REF`, nunca hacer clic sobre otro elemento silenciosamente.
6. Los locators estables (`loc=...`) sobreviven mejor a re-renderizados, pero deben verificarse por unicidad y acción aplicable.
7. Un snapshot parcial de iframe observa su contenido, pero no cambia implícitamente el alcance de los selectores futuros.
8. Si un target es inaccesible por seguridad/cobertura, reportar `NOT_OBSERVABLE` y ofrecer captura u operación manual, sin inventar éxito.

**[PROPUESTA]** La API nueva debería entregar, además del texto legible por LLM, un objeto estructurado opcional:

```ts
interface SemanticSnapshot {
  snapshotId: string;
  spaceId: number;
  pageLabel: string;
  documentId: string;
  url: string;
  title: string;
  scope: 'only_within_viewport' | 'full_page' | 'subtree';
  timestamp: string;
  text: string;                  // representación compacta para LLM
  nodes?: SemanticNode[];       // representación opcional para herramientas
  coverage: {
    frameCount: number;
    incompleteFrames: string[];
    inaccessibleRegions: string[];
  };
  truncated: boolean;
}
interface SemanticNode {
  ref?: string;
  role: string;
  name?: string;
  value?: string;                // redactado si es sensible
  stableLocator?: string;
  visible: boolean;
  enabled?: boolean;
  frameId: string;
  backendNodeId?: number;
}
```

Los campos estructurados anteriores son un **contrato recomendado**, no una transcripción literal de la salida del producto examinado. Su presencia aporta validación tipada, permite filtrado y reduce dependencia de parsear texto libre.

#### Ejemplo: seleccionar snapshot completo y subárbol de iframe

```js
const task = await taskSpace('inspeccionar checkout');
const page = task.page('p1');
await page.goto('https://example.com/checkout');

const full = await page.snapshot({
  scope: 'full_page',
  includeStableLocator: true,
});
console.log(full);

// La ref de iframe se obtiene del snapshot real, no se inventa.
// Suponiendo que en la salida aparece @12 como iframe:
console.log(await page.snapshot({ scope: 'subtree', root: '@12' }));
```

### 4.8 Catálogo detallado de métodos: selectores e interacción

Se deberán resolver targets mediante esta precedencia **según el tipo explícito**, sin reinterpretar arbitrariamente una ref:

| Tipo | Ejemplo | Semántica |
|---|---|---|
| Snapshot ref | `@21` o `ref=21` | Nodo previamente observado; origen comprobado |
| Selector CSS | `button.primary` o `loc=css:#save` | Buscar coincidencia accionable única |
| Rol accesible | `loc=role:button[name='Guardar']` | Búsqueda semántica por rol y nombre |
| Texto | `text="Guardar cambios"` | Coincidencia exacta explícita |
| Texto aproximado | `text=Guardar` | Coincidencia por subcadena, normalizada |
| Enlace | `loc=href:/documents` | Navegación por destino |
| XPath | `xpath=//button[@type='submit']` | Ruta de respaldo para casos específicos |
| Subconjunto CSS/texto | `css=button:has-text("Guardar")` | Solo subconjunto explícitamente soportado |

**[DOC]** La API consultada exige **una coincidencia accionable única**; no debe elegir silenciosamente el primer resultado cuando hay ambigüedad. Busca primero en el documento superior y, si no hay coincidencia utilizable, explora frames compatibles. Los selectores CSS pueden atravesar shadow roots abiertos. Parte de la sintaxis inspirada en otros frameworks existe, pero no debe asumirse compatibilidad total.

| Método | Firma | Particularidades |
|---|---|---|
| `page.click` | `click(selector,{button?,clickCount?,delay?,position?,force?,timeout?,label?})` | Entrada nativa CDP; esperar accionabilidad; `force` requiere política especial [DOC] |
| `page.dblclick` | `dblclick(selector,{button?,delay?,position?,force?,timeout?,label?})` | Doble clic nativo [DOC] |
| `page.hover` | `hover(selector,{position?,force?,timeout?,label?})` | Mover a centro/posición del elemento [DOC] |
| `page.dragAndDrop` | `dragAndDrop(source,target,{button?,sourcePosition?,targetPosition?,force?,timeout?,label?})` | Arrastre entre nodos [DOC] |
| `page.fill` | `fill(selector,value,{clearFirst?,timeout?})` | Editar campo y comprobar que recibió edición [DOC] |
| `page.selectOption` | `selectOption(selector,valueOrValues,{timeout?})` | Valor, etiqueta, índice, arrays múltiples; `null`/`[]` limpia selección [DOC] |
| `page.focus` | `focus(selector,{timeout?})` | Enfoque del control apropiado [DOC] |
| `page.press` | `press(selector,chord,{delay?,timeout?})` | Enfoque + atajo de teclado [DOC] |
| `page.setInputFiles` | `setInputFiles(selector,pathOrPaths)` | Archivo local autorizado [DOC] |
| `page.waitForFileChooser` | `waitForFileChooser({timeout?})` | Espera un selector de archivos creado dinámicamente [DOC] |

**Opciones de interacción:** `button`: `left | middle | right`; `delay` y `timeout` en ms; `position`: `{x,y}` relativo al elemento (píxeles CSS); `label`: breve descripción visible de 3–6 palabras, **solo para acciones de puntero** documentadas; `force`: omite algunas comprobaciones de intercepción y debe restringirse. La opción `{ label: 'Octubre' }` de `selectOption` es **el criterio de selección** y no una etiqueta visual de acción.

#### Acción real y verificación posterior son operaciones distintas

```js
const task = await taskSpace('probar copiado de codigo');
const page = task.page('p1');
await page.goto('http://localhost:3000');

await page.click('loc=role:button[name="Copiar comando"]', {
  label: 'copiar comando de instalación',
});

// Una acción despachada correctamente NO significa que la app cumplió.
await page.waitForFunction(() =>
  [...document.querySelectorAll('[role="status"], button')]
    .some((el) => /copiado/i.test(el.textContent || '')),
  undefined,
  { timeout: 5_000 },
);

console.log({ copiedFeedback: true, screenshot: await page.screenshot() });
```

El ejemplo verifica el texto de respuesta visible. Si el criterio exige el **contenido exacto del portapapeles**, esa comprobación adicional deberá implementarse con una operación segura, temporal y consentida; nunca asumirla por el mero cambio del botón.

### 4.9 Interacción por coordenadas: mouse y teclado

Para canvas, pizarras, editores enriquecidos, mapas y elementos inaccesibles por DOM, ofrecer operaciones por coordenadas del viewport en **píxeles CSS**, no píxeles físicos ni coordenadas de pantalla del sistema.

| Método | Firma | Uso |
|---|---|---|
| `page.mouse.click` | `click(x,y,{button?,clickCount?,delay?,label?})` | Clic exacto en viewport [DOC] |
| `page.mouse.move` | `move(x,y,{steps?,label?})` | Movimiento nativo [DOC] |
| `page.mouse.down` | `down({button?,clickCount?})` | Pulsar botón [DOC] |
| `page.mouse.up` | `up({button?,clickCount?})` | Soltar botón [DOC] |
| `page.mouse.wheel` | `wheel(deltaX,deltaY,{label?})` | Desplazar contenedor bajo el cursor [DOC] |
| `page.keyboard.down` | `down(key)` | Mantener tecla [DOC] |
| `page.keyboard.up` | `up(key)` | Soltar tecla [DOC] |
| `page.keyboard.press` | `press(chord,{delay?})` | Tecla o combinación portable [DOC] |
| `page.keyboard.type` | `type(text,{delay?})` | Escritura mediante eventos de teclado [DOC] |
| `page.keyboard.insertText` | `insertText(text)` | Inserción de texto sin simular cada tecla [DOC] |
| `page.keyboard.paste` | `paste(textOrContent)` | Pegar texto o `{text,html?}`; restaurar portapapeles [DOC] |

```js
const task = await taskSpace('inspeccionar editor de dibujo');
const page = task.page('p1');
await page.goto('http://localhost:3000/pizarra');
const before = await page.screenshot({ path: '/tmp/board-before.png' });
await page.mouse.click(420, 260, { label: 'seleccionar forma del lienzo' });
await page.mouse.move(470, 280, { label: 'mover cursor sobre lienzo' });
await page.keyboard.press('ControlOrMeta+Z');
const after = await page.screenshot({ path: '/tmp/board-after.png' });
console.log({ before, after });
```

En Windows el sistema deberá admitir rutas absolutas Windows y crear carpetas permitidas; las rutas `/tmp/...` son ilustrativas para entornos Unix. El sistema debe evitar que operaciones automatizadas alteren permanentemente el portapapeles del usuario.

### 4.10 Ejecución JavaScript dentro del documento: `evaluate()`

Este método es **el núcleo de la extracción por código**: permite hacer un recorrido del DOM, filtrar y agregar en una sola evaluación, y devolver al agente solo lo que necesita.

**Firma estudiada:** `await page.evaluate(fnOrString, argument?)` [DOC].

```js
const task = await taskSpace('extraer articulos');
const page = task.page('p1');
await page.goto('https://example.com/blog');

const articles = await page.evaluate(
  ({ selector, limit }) =>
    [...document.querySelectorAll(selector)]
      .slice(0, limit)
      .map((node) => ({
        title: node.querySelector('h2, h3')?.textContent?.trim() ?? '',
        url: node.querySelector('a[href]')?.href ?? '',
      })),
  { selector: 'article', limit: 20 },
);

console.log({ total: articles.length, articles });
```

**Cómo funciona internamente:** el SDK serializa la función/cadena, el argumento JSON y una identidad de target/documento; el puente selecciona el contexto de ejecución correcto y utiliza operaciones del dominio `Runtime` de CDP; resuelve promesas cuando corresponda, convierte la respuesta a valor transportable y normaliza errores de ejecución. La implementación deberá evitar devolver referencias sin liberar a objetos remotos.

**Requisitos específicos de `evaluate`:**

- Evitar cierres/captura de variables del proceso Node: pasar un solo argumento JSON explícito.
- Limitar tamaño de input/output, duración máxima y consumo de memoria.
- No asumir que `page.evaluate()` es lectura: **puede hacer modificaciones y requests**; exigir permisos acordes con el código o ejecutarlo bajo una política restrictiva de capacidad.
- Distinguir timeout antes de ejecutar de timeout con **efectos tardíos posibles**.
- Distinguir `frame detached`, `execution context destroyed`, navegación intermedia y respuesta no serializable.
- No habilitar navegación arbitraria de recursos locales, APIs privilegiadas ni inyección en contextos ocultos sin autorización.
- Para extracción masiva, hacer el procesamiento y filtrado **dentro del documento** y retornar datos compactos, no todo el HTML.
- Para cálculos de diseño, consultar `getBoundingClientRect`, `scrollWidth`, `clientWidth`, `getComputedStyle`, estados accesibles y atributos ARIA según necesidad.

#### Ejemplo: inspección responsive a 390 px

```js
// La configuración del viewport en esta propuesta se realiza mediante
// API específica de emulación o CDP, bajo una capacidad explícita.
await page.cdp('Emulation.setDeviceMetricsOverride', {
  width: 390,
  height: 844,
  deviceScaleFactor: 1,
  mobile: true,
});

const result = await page.evaluate(() => {
  const width = document.documentElement.clientWidth;
  const overflow = [...document.querySelectorAll('body *')]
    .filter((el) => {
      const style = getComputedStyle(el);
      if (style.display === 'none' || style.position === 'fixed') return false;
      const r = el.getBoundingClientRect();
      return r.width > 0 && (r.left < -1 || r.right > width + 1);
    })
    .slice(0, 50)
    .map((el) => ({ tag: el.tagName, className: String(el.className).slice(0, 120) }));
  return {
    viewportWidth: window.innerWidth,
    documentClientWidth: width,
    documentScrollWidth: document.documentElement.scrollWidth,
    overflow,
  };
});
console.log(result);
```

El ejemplo es **una heurística inicial**, no una prueba completa de responsive. Un sistema de calidad debe además comprobar el componente raíz, contenedores con scroll legítimo, transformaciones, SVG/canvas, elementos fuera de pantalla por animación y consecuencias de emulación `mobile`/DPR.

### 4.11 Red, archivos, descargas, popups y diálogos

**HTTP dentro de página:**

```js
const response = await page.fetch('/api/items', {
  method: 'GET',
  timeout: 10_000,
  credentials: 'same-origin',
});
console.log({ ok: response.ok, status: response.status, url: response.url });
```

`page.fetch()` ejecuta `window.fetch()` y por tanto usa el **origen, las cookies disponibles, los service workers y las restricciones CORS** de la página. No es un bypass de seguridad de navegador. Para recursos que no necesitan contexto autenticado de página puede haber un `fetch()` separado del proceso Node con políticas explícitas.

Opciones documentadas relevantes: `timeout`, `saveAs`, `method`, `headers`, `body`, `cache`, `credentials`, `integrity`, `keepalive`, `mode`, `redirect`, `referrer`, `referrerPolicy`. Respuesta: `{ok,status,statusText,url,headers,body?,savedPath?}`.

**Esperar popup correctamente:**

```js
const popupPromise = page.waitForEvent('popup', { timeout: 10_000 });
await page.click('a[target="_blank"]');
const popup = await popupPromise;
await popup.waitForLoadState('domcontentloaded');
console.log({ label: popup.label, title: await popup.title() });
```

**Subir archivos:**

```js
await page.setInputFiles('input[type="file"]', [
  '/absolute/path/archivo.csv',
]);
```

Si un botón abre dinámicamente un chooser, iniciar **primero** `page.waitForFileChooser()` y solo después hacer clic. Un `FileChooser` expone `isMultiple()` y `setFiles(pathOrPaths)`.

**Descargas:**

```js
const downloadPromise = page.waitForEvent('download', { timeout: 30_000 });
await page.click('button.export');
const download = await downloadPromise;
console.log({ file: download.suggestedFilename(), url: download.url() });
await download.saveAs('/absolute/path/reporte.csv');
```

La gestión de descargas incluye `saveAs`, `path`, `failure`, `cancel`, `delete` y la página que originó la descarga. El archivo temporal del runtime **puede eliminarse al terminar la ejecución**; la copia persistente se hará dentro de la misma ronda mediante `saveAs()`.

**Diálogos JS:** `acceptDialog(promptText?)` y `dismissDialog()` deben manejar `alert`, `confirm` y `prompt`; para autenticación, MFA o permisos del navegador usar cesión humana, no un intento automatizado de saltarlos.

### 4.12 Acceso CDP: por qué se expone, cómo restringirlo

El **Chrome DevTools Protocol (CDP)** da acceso a capacidades difíciles de expresar como helpers estándar. Entre los dominios relevantes:

| Dominio CDP | Utilidad en el sistema | Riesgo |
|---|---|---|
| `Target` | Crear/adjuntar target, gestionar contextos y frames | Saltar la segmentación de espacios si no se filtra |
| `Browser` | Metadatos y control del proceso | Afectar perfiles o sesiones del usuario |
| `Page` | Navegar, capturar screenshot, ciclo de carga | Cerrar o redirigir contenido |
| `Runtime` | Evaluación JavaScript y objetos remotos | Lectura o modificación arbitraria de página |
| `DOM` | Buscar/resolver nodos | Leer contenido oculto o sensible |
| `Accessibility` | Árbol de accesibilidad para snapshots | Exponer valores sensibles si no se redactan |
| `DOMSnapshot` | DOM aplanado, layout y estilos seleccionados | Respuestas voluminosas y acceso a frames |
| `Input` | Eventos de ratón y teclado | Acciones peligrosas de usuario |
| `Network` | Información sobre peticiones, errores y sesiones | Fuga de datos/headers/tokens |
| `Emulation` | Cambiar viewport, DPR, móvil, dispositivo | Alterar pruebas y presentación |
| `Log` / `Runtime` events | Errores JS y consola | Filtración de datos internos |

**[DOC]** La API técnica actual diferencia `page.cdp(...)` (sesión de target de página) y `task.cdp(...)` (comandos Browser/Target). Los comandos CDP de bajo nivel pueden invalidar refs semánticas.

**[PROPUESTA]** El sistema deberá aplicar políticas por dominio/método, no simplemente habilitar CDP arbitrario. No exponer endpoints CDP sin autenticar en interfaces de red ni permitir adjuntarse a pestañas externas sin autorización. Todas las respuestas CDP que contengan cookies, credenciales, cabeceras de autorización o cuerpos privados deberán filtrarse.

### 4.13 Recibos, resultados, errores y control de duplicados

Las acciones de la API actual pueden devolver **receipts** que describen la operación despachada y hallazgos inmediatos (p. ej., popup/diálogo). Esto **no prueba** que la aplicación alcanzó la postcondición de negocio. [DOC]

**[PROPUESTA] Contrato uniforme:**

```ts
type BrowserErrorCode =
  | 'PERMISSION_DENIED' | 'USER_CONTROLLED' | 'SPACE_NOT_FOUND'
  | 'PAGE_NOT_FOUND' | 'STALE_REF' | 'SELECTOR_AMBIGUOUS'
  | 'ELEMENT_NOT_ACTIONABLE' | 'NAVIGATION_TIMEOUT'
  | 'PAGE_CONTEXT_DESTROYED' | 'CDP_SESSION_LOST'
  | 'NOT_OBSERVABLE' | 'SCRIPT_TIMEOUT' | 'UNCERTAIN_EFFECT'
  | 'FILE_ACCESS_DENIED' | 'DOMAIN_BLOCKED' | 'POLICY_BLOCKED';

interface ActionReceipt {
  runId: string;
  actionId: string;
  spaceId: number;
  pageLabel: string;
  method: string;
  target?: string;
  startedAt: string;
  durationMs: number;
  dispatched: boolean;
  success: boolean;              // éxito de la operación técnica
  resultingPageStateVerified: boolean; // prueba de postcondición explícita
  popups?: Array<{ label: string; targetId?: string }>;
  dialog?: { type: string; messageRedacted?: string };
  error?: {
    code: BrowserErrorCode;
    message: string;
    retryable: boolean;
    mayHaveLateEffects: boolean;
  };
}
```

**Reglas de recuperación:**

1. Si falló **antes** de despachar entrada, puede reintentarse una vez sobre estado recién observado, bajo política.
2. Si se envió entrada pero no llegó confirmación, el resultado puede ser **incierto**; observar primero y evitar duplicar envíos/pagos.
3. Si una ref caducó, generar nuevo snapshot y re-resolver explícitamente.
4. Si un botón fue clicado pero no apareció el estado esperado, inspeccionar consola, DOM, red y URL antes de decidir siguiente paso.
5. Si el usuario tomó control, cancelar nuevas acciones y no reanudar sin su permiso.
6. Si hubo timeout de evaluación con efectos tardíos posibles, no iniciar otra mutación hasta garantizar estado conocido.

### 4.14 Contrato de tipos TypeScript propuesto

> Este bloque es el **diseño objetivo** del SDK, deliberadamente simplificado a los tipos esenciales. Las implementaciones deberán generar validación de runtime a partir del mismo esquema que alimenta `help()` y la documentación.

```ts
export type SpaceId = number;
export type PageLabel = string;
export type TargetSelector = string; // @ref, loc=..., css, text=..., xpath=...
export type LoadState = 'commit' | 'domcontentloaded' | 'load' | 'networkidle';
export type SnapshotScope = 'full_page' | 'only_within_viewport' | 'subtree';
export type PermissionDecision = 'allow' | 'deny' | 'ask';

export interface BrowserAutomation {
  profiles(): Promise<Array<{ id: string; displayName: string }>>;
  listTaskSpaces(): Promise<SpaceDescriptor[]>;
  taskSpace(nameOrId: string | number, options?: { profileId?: string }): Promise<TaskSpace>;
  claimTaskSpace(id: SpaceId): Promise<TaskSpace>;
  takeOverTaskSpace(id: SpaceId): Promise<TaskSpace>;
  help(topic?: string): string;
}

export interface SpaceDescriptor {
  id: SpaceId;
  name: string;
  ownership: 'agent' | 'user' | 'inactive';
}

export interface TaskSpace {
  readonly spaceId: SpaceId;
  readonly name: string;
  readonly ownership: string;
  page(label: PageLabel): Page;
  userPage(): Page | undefined;
  pages(): Promise<Page[]>;
  tabs(): Promise<Array<{
    label?: PageLabel;
    page: Page;
    targetId: string;
    title: string;
    url: string;
    active: boolean;
    openedBy: 'agent' | 'user' | 'unknown';
  }>>;
  newPage(): Promise<Page>;
  adopt(tab: Page, options?: { as?: string }): Promise<Page>;
  release(label: PageLabel): Promise<void>;
  waitForControl(options?: { interval?: number; timeout?: number }): Promise<void>;
  handOff(): Promise<void>;
  finish(options: { keep: 'all' | PageLabel[] }): Promise<{
    spaceId: SpaceId;
    closedSpace: boolean;
    keptManagedLabels: PageLabel[];
    closedManagedLabels: PageLabel[];
    preservedUnmanagedCount: number;
  }>;
  cdp<T = unknown>(method: string, params?: object,
    options?: { timeout?: number }): Promise<T>;
}

export interface Page {
  readonly label: PageLabel;
  readonly spaceId: SpaceId;
  readonly openedBy: 'agent' | 'user' | 'unknown';
  readonly targetId: string;

  goto(url: string, options?: {
    referer?: string; timeout?: number; waitUntil?: LoadState;
  }): Promise<ActionReceipt>;
  reload(options?: { timeout?: number; waitUntil?: LoadState }): Promise<void>;
  url(): Promise<string>;
  title(): Promise<string>;
  info(): Promise<{
    url: string; title: string;
    viewport: { width: number; height: number };
    scroll: { x: number; y: number };
    dialog?: unknown;
  }>;

  snapshot(options?: {
    scope?: SnapshotScope; root?: string;
    includeActionMarks?: boolean; includeStableLocator?: boolean;
  }): Promise<SemanticSnapshot>;
  screenshot(options?: {
    path?: string; fullPage?: boolean;
    clip?: { x: number; y: number; width: number; height: number };
    scale?: 'css'; raw?: boolean;
  }): Promise<string>;
  evaluate<TInput, TOutput>(
    fnOrString: ((input: TInput) => TOutput | Promise<TOutput>) | string,
    argument?: TInput,
  ): Promise<TOutput>;
  cdp<T = unknown>(method: string, params?: object,
    options?: { timeout?: number }): Promise<T>;
  fetch(url: string, options?: PageFetchOptions): Promise<PageFetchResponse>;

  click(target: TargetSelector, options?: PointerActionOptions): Promise<ActionReceipt>;
  dblclick(target: TargetSelector, options?: PointerActionOptions): Promise<ActionReceipt>;
  hover(target: TargetSelector, options?: PointerActionOptions): Promise<ActionReceipt>;
  dragAndDrop(source: TargetSelector, target: TargetSelector,
    options?: PointerActionOptions): Promise<ActionReceipt>;
  fill(target: TargetSelector, value: string,
    options?: { clearFirst?: boolean; timeout?: number }): Promise<ActionReceipt>;
  selectOption(target: TargetSelector, value: string | string[] |
    { value?: string; label?: string; index?: number } | null,
    options?: { timeout?: number }): Promise<ActionReceipt>;
  focus(target: TargetSelector, options?: { timeout?: number }): Promise<void>;
  press(target: TargetSelector, chord: string,
    options?: { delay?: number; timeout?: number }): Promise<void>;
  setInputFiles(target: TargetSelector, paths: string | string[]): Promise<void>;

  waitForURL(matcher: string | RegExp,
    options?: { timeout?: number }): Promise<void>;
  waitForSelector(target: TargetSelector,
    options?: { timeout?: number; state?: 'attached' | 'detached' | 'visible' | 'hidden' }): Promise<void>;
  waitForLoadState(state?: LoadState,
    options?: { timeout?: number; idleMs?: number }): Promise<void>;
  waitForFunction<T>(fn: ((arg: T) => boolean | Promise<boolean>) | string,
    argument?: T, options?: { timeout?: number; polling?: number }): Promise<void>;
  waitForTimeout(ms: number): Promise<void>;
  waitForEvent(event: 'popup' | 'download',
    options?: { timeout?: number }): Promise<Page | Download>;
  waitForFileChooser(options?: { timeout?: number }): Promise<FileChooser>;
  events(): Promise<Array<{ method: string; params: unknown; timestamp: string }>>;
  acceptDialog(promptText?: string): Promise<boolean>;
  dismissDialog(): Promise<boolean>;
  close(): Promise<void>;

  mouse: {
    click(x: number, y: number, opts?: PointerActionOptions): Promise<void>;
    move(x: number, y: number, opts?: { steps?: number; label?: string }): Promise<void>;
    down(opts?: { button?: string; clickCount?: number }): Promise<void>;
    up(opts?: { button?: string; clickCount?: number }): Promise<void>;
    wheel(deltaX: number, deltaY: number, opts?: { label?: string }): Promise<void>;
  };
  keyboard: {
    down(key: string): Promise<void>;
    up(key: string): Promise<void>;
    press(chord: string, opts?: { delay?: number }): Promise<void>;
    type(text: string, opts?: { delay?: number }): Promise<void>;
    insertText(text: string): Promise<void>;
    paste(value: string | { text: string; html?: string }): Promise<void>;
  };
}

export interface PointerActionOptions {
  button?: 'left' | 'middle' | 'right';
  clickCount?: number;
  delay?: number; // ms
  position?: { x: number; y: number };
  force?: boolean;
  timeout?: number; // ms
  label?: string;
}
export interface PageFetchOptions {
  timeout?: number;
  saveAs?: string;
  method?: string;
  headers?: Record<string, string>;
  body?: string;
  credentials?: 'omit' | 'same-origin' | 'include';
  mode?: 'cors' | 'no-cors' | 'same-origin';
  redirect?: 'follow' | 'error' | 'manual';
}
export interface PageFetchResponse {
  ok: boolean; status: number; statusText: string; url: string;
  headers: Record<string, string>; body?: string; savedPath?: string;
}
export interface FileChooser {
  isMultiple(): boolean;
  setFiles(paths: string | string[]): Promise<unknown>;
}
export interface Download {
  page(): Page;
  url(): string;
  suggestedFilename(): string;
  saveAs(absolutePath: string): Promise<void>;
  path(): Promise<string>;
  failure(): Promise<string | null>;
  cancel(): Promise<void>;
  delete(): Promise<void>;
}
```

**Advertencia contractual:** algunas firmas y tipos de retorno anteriores son decisiones de la plataforma nueva (`ActionReceipt`, `SemanticSnapshot`, tipo exacto de `info`, `PageFetchResponse`, `waitForEvent` como unión). No deben presentarse como copia exacta de una API pública existente. El código fuente investigado ofrece la lista de operaciones y los parámetros, pero el nuevo sistema deberá definir y probar su propio contrato definitivo.

---
## 5. Arquitectura técnica recomendada

### 5.1 Componentes principales

| Componente | Responsabilidad | Estado |
|---|---|---|
| **Chromium Host** | Proceso principal, UI humana, perfiles, ventanas y políticas del navegador | [PROPUESTA] |
| **Space Manager** | Crear/recuperar contextos, cuotas, ownership, cesión y cierre | [PROPUESTA] |
| **Page Registry & Ledger** | Registrar etiquetas, target IDs, frames, refs y procedencia; persistencia de rondas | [PROPUESTA] |
| **Semantic Snapshot Engine** | Extraer árbol de accesibilidad y serializarlo con contexto/locators | [PROPUESTA] |
| **Target Resolver** | Interpretar refs, selectores, roles y frames; comprobar unicidad/accionabilidad | [PROPUESTA] |
| **Automation Driver** | Acciones CDP sobre Input, DOM, Runtime, Navigation y eventos | [PROPUESTA] |
| **Node Script Runtime** | Evaluar los scripts generados por agentes con API controlada | [PROPUESTA] |
| **Policy Engine** | Decidir `allow / deny / ask`, por agente, sitio, capacidad y efecto | [PROPUESTA] |
| **Human Control Broker** | Detectar takeover, suspender, reanudar y solicitar aprobación | [PROPUESTA] |
| **Evidence & QA Engine** | Ejecutar criterios de aceptación, evidencias y reportes | [PROPUESTA] |
| **Skills & Learning Registry** | Publicar contrato de API, guías, recetas por dominio y versiones | [PROPUESTA] |
| **Bridge Gateway** | Comunicar TUI, CLI, SDK, plugins y hosts remotos mediante conexión autenticada | [PROPUESTA] |
| **Audit & Telemetry** | Logs filtrados, correlación, consumo de tokens, métricas de tareas y errores | [PROPUESTA] |

### 5.2 Contextos y aislamiento de sesiones

Un espacio debe corresponder preferentemente a un **BrowserContext nativo** dentro de un proceso principal Chromium. Debe tener cookies, almacenamiento y estado de navegación propios.

**Punto de diseño que requiere especial cuidado:** compartir el inicio de sesión existente con un espacio aislado no implica que ambos contextos compartan permanentemente el mismo cookie jar. Para implementar ambos objetivos sin contradicción:

1. Seleccionar explícitamente un **perfil fuente autorizado**.
2. Crear el contexto de trabajo separado.
3. Transferir o aprovisionar de forma **controlada** el estado autenticado estrictamente necesario, usando capacidades nativas seguras cuando existan.
4. Aislar cualquier cambio posterior de cookies, localStorage y demás almacenamiento del espacio.
5. Gestionar expiración de tokens/sesiones sin copiar secretos al prompt ni a los logs.
6. No prometer que todas las sesiones, passkeys, extensiones o políticas enterprise sean transferibles; ofrecer reautenticación humana.

El mecanismo concreto de aprovisionamiento dependerá de la personalización permitida por Chromium y del almacén del perfil. No asumir que copiar archivos de un perfil activo sea seguro; evitar copias indiscriminadas del `user-data-dir`, conflictos de lock y descifrado de contraseñas por parte del agente.

### 5.3 Persistencia de objetos entre rondas

```text
Script A (proceso Node #1)             Chromium / almacén persistente
  taskSpace('Tarea X')            ───▶ Space #7
  page('p1')                      ───▶ target abc, documento 1
  snapshot()                      ───▶ ledger de refs
  print(spaceId=7, page='p1')
  proceso termina                       │
                                         │ conserva Space/Page/refs válidas
Script B (proceso Node #2)             ▼
  taskSpace(7)                     ───▶ mismo Space #7
  page('p1')                       ───▶ mismo target abc
  click('@21')                     ───▶ valida frame/doc/nodo antes de actuar
```

El ledger deberá tener formato versionado y recuperación consistente tras reconexiones o cambio del proceso ejecutor. La reconstrucción debe invalidar refs de targets muertos y no permitir que IDs de otra sesión se conviertan en acciones válidas.

### 5.4 Algoritmo de resolución de acciones

```text
resolveAndAct(page, target, action):
  1. Comprobar permiso vigente, propiedad de Space y control del usuario.
  2. Identificar tipo de target (ref, rol, CSS, texto, XPath, href).
  3. Si target es @ref:
       buscar en ledger de la Page actual;
       comprobar frame, documento y backendNodeId;
       si cambió → STALE_REF.
  4. Si target es selector:
       buscar primero en top document;
       filtrar por acción válida (visible, habilitado, target hittable);
       si no hay coincidencia, buscar frames permitidos;
       si hay >1 match accionable → SELECTOR_AMBIGUOUS.
  5. Llevar a viewport si requiere acción nativa; esperar estabilidad acotada.
  6. Verificar otra vez contexto de documento, permisos y control humano.
  7. Despachar Input CDP o acción DOM explícitamente permitida.
  8. Observar resultados inmediatos y devolver recibo.
  9. La postcondición de negocio se comprobará aparte.
```

**Requisito adicional:** acciones rápidas consecutivas sobre refs de nodos sin cambios no exigirán regenerar todo el snapshot. Si el DOM cambia o se pierde la identidad, el runtime deberá fallar con causa clara en lugar de clicar un elemento diferente.

### 5.5 Construcción del snapshot semántico

El snapshot se generará prioritariamente desde información del motor: árbol Accessibility/AX, nodos DOM, frames, datos de layout y, cuando haga falta, `DOMSnapshot`.

Pipeline recomendado:

```text
AX tree + DOM + Frames + Layout
          │
          ▼
 Filtrado de ruido / nodos redundantes
          │
          ▼
 Normalización de roles y nombres accesibles
          │
          ▼
 Asociar backendNodeId + documento + frame
          │
          ▼
 Registrar Page refs y locators opcionales
          │
          ▼
 Redactar datos sensibles / marcar cobertura
          │
          ▼
 Emitir representación compacta + JSON opcional
```

**Frames y shadow DOM:** el sistema deberá descubrir sesiones de iframes fuera de proceso (OOPIF), recoger datos que CDP permita legítimamente y reflejar cuándo una región no pudo observarse. Un snapshot de AX **no equivale** al DOM completo y por tanto no garantiza lectura de canvas ni de texto dibujado dentro de imágenes.

**Optimización:** usar `scope:'only_within_viewport'` para acciones puntuales; `full_page` cuando el criterio involucre toda la página; `subtree` cuando un panel o frame sea el área relevante. Generar listas de hasta N elementos o top-K relevante según token budget y registrar `truncated: true` en respuestas incompletas.

### 5.6 API sin modelo versus orquestación con LLM

El SDK deberá ser utilizable desde un programa JS normal, independientemente de que exista un agente. El LLM únicamente:

1. Recibe tarea y contexto (skills, criterios, snapshot o resultados anteriores).
2. Determina la próxima secuencia de acciones.
3. Produce una **unidad de código** que contiene muchas operaciones.
4. Recibe salida resumida y decide si continuar, corregir o terminar.

El sistema **no deberá enviar cada evento, nodo o respuesta de red al modelo**. Preferir cálculos locales que reduzcan la información antes de devolverla. Los pasos no deterministas que sí requieren razonamiento pueden constituir nuevas rondas del agente.

### 5.7 Transporte local/remoto y despliegue

- **Local primero:** CLI y SDK ejecutados donde está instalado Chromium, con un socket o IPC local autenticado (sin CDP público desprotegido).
- **Agente aislado localmente:** puente que ejecute únicamente operaciones autorizadas en el host, manteniendo los límites de sandbox.
- **Agente remoto / contenedor:** gateway autenticado por pairing, con revocación, registro y control granular por Space; no conceder ejecución shell ilimitada al host.
- **Canales sugeridos:** IPC local, Named Pipes (Windows), Unix Domain Socket (Linux/macOS), o WebSocket protegido para escenarios explícitamente remotos.
- **Separación:** un gateway de comandos no debe transportar cookies sin necesidad; las operaciones deben ejecutarse en el navegador del host y regresar solo resultados filtrados.
- **Compatibilidad de versiones:** negociación explícita de versión de contrato `apiVersion`, capacidades habilitadas y soporte de métodos.

### 5.8 Stack de implementación recomendado

| Área | Alternativas viables | Criterio de selección |
|---|---|---|
| Motor | Chromium con integración propia; Chromium Embedded Framework solo si cubre todas las APIs necesarias | Esfuerzo de mantenimiento, aislamiento y paridad de funcionalidades |
| Protocolo | CDP con adaptadores tipados | Acceso a Target, DOM, AX, Runtime, Input, Network |
| SDK | TypeScript + Node.js ESM | Herramientas, ergonomía para agentes y tipos |
| Transporte | IPC local + WebSocket autenticado opcional | Concurrencia, reconexión y revocación |
| Persistencia | SQLite local + almacenamiento de perfiles nativo | Ledger, tareas y auditoría mínimos |
| Validación | Zod/JSON Schema y definiciones `.d.ts` generadas | Contrato único para código, `help()` y Skill |
| Pruebas | Vitest + navegador real + fixtures HTML | Tests de DOM, frames, interacciones y permisos |
| Evidencia | PNG, JSONL, JSON de resultados, Markdown | Reproducibilidad y baja sobrecarga |
| Observabilidad | OpenTelemetry y logs estructurados filtrados | Correlación, trazas y latencias |

**Recomendación:** las integraciones profundas con Chromium tienen costo alto de mantenimiento. Se debe analizar qué capacidades pueden lograrse solo por CDP/Accessibility estándar y reservar modificaciones del motor para problemas demostrados (como snapshot multiplataforma o aislamiento/foco insuficiente). No asumir que un Chromium embebido equivale a un navegador completo con migración de extensiones y perfiles.

---

## 6. Motor de verificación de interfaces y requisitos

### 6.1 Principio vinculante

> Una aplicación no cumple automáticamente un requisito porque el agente escribió código que aparenta implementarlo. Un requisito funcional de interfaz solo puede aprobarse cuando una observación y prueba ejecutada en el navegador muestran que la postcondición se alcanzó.

Se definirá una **Quality Gate de verificación visual/funcional** independiente del paso de implementación. La evidencia tendrá relación explícita con cada requisito y condiciones de prueba: URL, versión/commit, viewport, hora, navegador, ruta de interacción y artefactos obtenidos.

### 6.2 Estados posibles

| Estado | Significado | Puede cerrar el gate |
|---|---|---|
| `passed` | Evidencia actual demuestra el criterio | Sí, si no existen bloqueantes |
| `failed` | Evidencia demuestra incumplimiento | No |
| `blocked` | CAPTCHA, permisos, servidor caído o dependencia externa impiden verificar | No |
| `not_verified` | No se ejecutó prueba o faltan datos | No |
| `not_applicable` | Criterio excluido con justificación explícita | Solo si se aprobó exclusión |

`passed` deberá exigir `observedAt`, `page`, `assertion`, `observedValue` y `evidenceRef`. Una captura bonita por sí sola no prueba que un botón funcione; un test DOM exitoso tampoco prueba criterio estético subjetivo.

### 6.3 Especificación de aceptación estructurada

Archivo sugerido `requirements.md` de fácil lectura humana, con un equivalente JSON validable:

```yaml
feature: landing-page
baseUrl: http://localhost:3000
acceptance:
  - id: AC-001
    statement: El hero tiene exactamente un botón primario
    verification: dom-count
    selector: "main section.hero .btn-primary"
    operator: equals
    expected: 1
    viewport: { width: 1440, height: 900 }

  - id: AC-002
    statement: La interfaz funciona a 390 px sin overflow horizontal
    verification: horizontal-overflow
    expectedMaxOverflowPx: 0
    viewport: { width: 390, height: 844 }

  - id: AC-003
    statement: El comando de instalación puede copiarse
    verification: interaction
    target: "loc=role:button[name='Copiar comando']"
    postcondition:
      visibleText: "Copiado"

  - id: AC-004
    statement: El contraste de texto normal cumple WCAG AA
    verification: contrast
    expectedMinimum: 4.5
    scope: visible-text
```

La sintaxis YAML mostrada es una **propuesta** y requiere un esquema normativo de producción, validación de selectores y reglas de exclusión. No ejecutar automáticamente un YAML de terceros como código.

### 6.4 Flujo de verificación

```mermaid
flowchart TD
    A[Leer requisitos y cambios] --> B[Iniciar aplicación]
    B --> C[Crear o recuperar Space]
    C --> D[Abrir página real]
    D --> E[Esperar condición observable]
    E --> F[Snapshot o captura necesaria]
    F --> G[Ejecutar criterios objetivos]
    G --> H{¿Todos aprobados?}
    H -- Sí --> I[Emitir evidencia y reporte]
    H -- No --> J[Diagnosticar causas]
    J --> K[Corregir implementación]
    K --> D
    G --> L{¿Requiere juicio humano?}
    L -- Sí --> M[Ceder control y registrar pendiente]
    M --> I
```

**Nota:** se deberán imponer límites de iteraciones y tiempo; nunca declarar `passed` para criterios subjetivos solo porque no se encontró un fallo medible.

### 6.5 Verificación de diseño responsive

- Ejecutar las pruebas en una matriz configurable, p. ej. 390×844 móvil, 768×1024 tableta y 1440×900 escritorio.
- Medir `document.documentElement.scrollWidth`, `clientWidth`, rectángulos, foco y visibilidad real.
- Detectar contenido que se corta, se superpone o queda tapado por headers fijos; no solo ancho de documento.
- Verificar elementos flotantes, modales, menús, campos y CTA en la zona esperada.
- Diferenciar scroll horizontal **intencional** dentro de un carrusel del desbordamiento involuntario de la página.
- Conservar captura o descripción de las zonas que fallan.

### 6.6 Verificación WCAG y accesibilidad

- Contraste objetivo para texto normal: generalmente **4.5:1** bajo WCAG 2.2 AA; texto grande **3:1**, aplicando excepciones normativas cuando corresponda.
- Comprobar roles semánticos, nombres accesibles y etiquetas asociadas.
- Comprobar recorrido por teclado y foco visible; no basta con roles de accesibilidad.
- Detectar controles sin nombre, `aria-hidden` mal aplicado y elementos interactivos inalcanzables.
- Documentar resultados `inconclusive` si imágenes de fondo, transparencias, gradientes o superposiciones impiden medición precisa.
- Dejar el criterio estético (espaciado, armonía, identidad) a revisión humana o rúbricas con tolerancias expresas.

### 6.7 Observación de fallos no obvios

**Ejemplos de fallos detectables solo en ejecución:**

- Recargas o navegación en bucle provocadas por un servidor de desarrollo.
- Botones visibles cuyo evento JavaScript falla.
- Comando copiado incorrectamente o feedback ausente.
- Enlaces que navegan a una sección equivocada.
- CTA correcto en desktop pero inaccesible en móvil.
- Elementos que desaparecen por hidratación lenta.
- Popups, errores de red, warnings, excepciones no observadas en el código fuente.

### 6.8 JSON de reporte recomendado

```json
{
  "runId": "vr-20261021-001",
  "feature": "landing-page",
  "commit": "abc1234",
  "browser": "Chromium",
  "spaceId": 7,
  "startedAt": "2026-10-21T15:00:00Z",
  "finishedAt": "2026-10-21T15:00:12Z",
  "status": "failed",
  "criteria": [
    {
      "id": "AC-001",
      "status": "passed",
      "observedAt": "2026-10-21T15:00:05Z",
      "page": "p1",
      "assertion": "visible primary CTA count === 1",
      "expected": 1,
      "observedValue": 1,
      "evidenceRef": "artifact://vr-20261021-001/ac-001.json"
    },
    {
      "id": "AC-002",
      "status": "failed",
      "observedAt": "2026-10-21T15:00:09Z",
      "page": "p1",
      "assertion": "documentScrollWidth <= 390",
      "expected": 390,
      "observedValue": 412,
      "evidenceRef": "artifact://vr-20261021-001/mobile-overflow.png"
    }
  ],
  "warnings": []
}
```

Los valores del ejemplo son **ficticios** para ilustrar el esquema; no son resultados del análisis de la web investigada.

---
## 7. Requerimientos no funcionales (RNF)

Las siguientes metas son **objetivos propuestos de ingeniería**, no valores medidos de la aplicación estudiada. Deben validarse con benchmarks propios, perfiles de hardware declarados y páginas reproducibles.

| ID | Categoría | Objetivo / criterio de aceptación propuesto | Prioridad |
|---|---|---|---|
| RNF-001 | Disponibilidad | Las operaciones básicas del runtime deberán recuperarse tras reinicio del proceso de script sin perder Pages persistentes de un Space activo. | P0 |
| RNF-002 | Eficiencia LLM | Al menos 80% de los flujos deterministas del benchmark interno deberán requerir una sola invocación externa de script por tramo de decisión. | P0 |
| RNF-003 | Latencia | Medir p50/p95 de `snapshot`, `click`, `goto` y `evaluate` en fixtures con 100/1.000/10.000 nodos; establecer umbrales por plataforma después del baseline. | P0 |
| RNF-004 | Tokens | Comparar tokens de salida semántica frente a HTML completo sobre un corpus fijo; objetivo orientativo de reducción ≥70% conservando elementos accionables. | P1 |
| RNF-005 | Concurrencia | Soportar al menos 4 Spaces con tareas independientes en hardware de referencia sin afectar corrección del foco humano. | P1 |
| RNF-006 | Memoria | Medir memoria incremental por Space y por Page, con cuota configurable y política de agotamiento segura. | P1 |
| RNF-007 | Consistencia | 100% de refs obsoletas deben fallar explícitamente; prohibido operar silenciosamente sobre otro nodo. | P0 |
| RNF-008 | Aislamiento | Cero mutaciones de pestañas, portapapeles o foco del usuario sin consentimiento en pruebas de aislamiento. | P0 |
| RNF-009 | Seguridad | El puerto de control local no estará disponible en interfaces públicas sin autenticación, ACL y aprobación. | P0 |
| RNF-010 | Privacidad | Sin telemetría de contenidos, cookies ni capturas salvo consentimiento granular; defaults sin envío externo. | P0 |
| RNF-011 | Robustez | Timeout, navegación o pérdida de frame debe producir error tipado, con indicador de posible efecto tardío. | P0 |
| RNF-012 | Idempotencia | Ninguna repetición automática de un envío o pago con resultado incierto. | P0 |
| RNF-013 | Exactitud | El reporte de QA jamás marcará `passed` sin evidencia de postcondición ejecutada. | P0 |
| RNF-014 | Trazabilidad | Asociar runId/spaceId/pageLabel/documentId/actionId/requirementId en los eventos y reportes. | P0 |
| RNF-015 | Observabilidad | Log JSONL estructurado con truncamiento y redacción de datos sensibles; configurable por tarea. | P1 |
| RNF-016 | Portabilidad | API de nivel alto equivalente en Windows, macOS y Linux; documentar diferencias del instalador, shell y portapapeles. | P1 |
| RNF-017 | Compatibilidad | Versionado semántico de SDK y negociación de capacidades; no cambiar defaults sin versión mayor o migración explícita. | P1 |
| RNF-018 | Accesibilidad | UI propia alineada con WCAG 2.2 AA; teclado y lectores de pantalla para observación/aprobaciones. | P1 |
| RNF-019 | Mantenibilidad | Paquetes separados para motor, bridge, sdk, skills, UI, QA, policies y contratos. | P1 |
| RNF-020 | Testabilidad | Fixtures reproducibles para login simulado, iframes, shadow DOM, SPA, scroll, selección, descargas, canvas y errores. | P0 |
| RNF-021 | Calidad | Umbrales de regresión definidos por escenario, nunca exclusivamente por un promedio global. | P1 |
| RNF-022 | Compatibilidad de frontend | Validar React/Vue/Svelte, hidratación y DOM dinámico sin depender de detalles del framework. | P1 |
| RNF-023 | Integridad de artefactos | Capturas/reportes con hash y metadatos; no exponer paths privados al LLM sin necesidad. | P1 |
| RNF-024 | Cancelación | Una cancelación debe impedir despachos adicionales y registrar acciones ya iniciadas cuya reversión sea incierta. | P0 |
| RNF-025 | Recuperación | Recuperar estado después de fallos del puente local, sin ejecutar de nuevo el script previo de forma automática. | P1 |
| RNF-026 | Configuración | Permisos, dominios, concurrencia, timeouts, almacenamiento y perfiles gestionados por políticas versionables. | P1 |
| RNF-027 | Sandbox | Restringir Node.js y `evaluate()` de acuerdo con la capacidad solicitada; ejecución aislada donde sea posible. | P0 |
| RNF-028 | Rendimiento | Evitar volver a serializar todo el DOM ante cada clic; usar snapshots por alcance y eventos de invalidación. | P1 |
| RNF-029 | Autodescubrimiento | Generar los tipos, errores de validación, `help()` y guía de uso desde un esquema único. | P1 |
| RNF-030 | Medición honesta | Separar tiempo de agente, tiempo de navegador, tokens y costo monetario para no atribuir ganancias sin benchmark comparable. | P1 |

### 7.1 Benchmark de aceptación propio

Conjunto mínimo de escenarios para comparar la implementación con otras estrategias:

1. Abrir sitio público y recuperar título.
2. Leer formulario, llenarlo y verificar confirmación.
3. Procesar 20 filas de tabla con paginación.
4. Exportar CSV desde página autenticada simulada.
5. Interactuar con un componente dentro de iframe anidado.
6. Operar un control dentro de shadow DOM abierto.
7. Validar aplicación a 390 px y 1440 px.
8. Ejecutar cuatro Spaces mientras usuario navega en primer plano.
9. Interrumpir un flujo con control humano y reanudar.
10. Simular timeout durante un envío y verificar que no haya doble envío.

Registrar por variante: éxito completo, latencia media/p95, número de llamadas externas, tokens de prompt/respuesta, CPU/memoria, coste por tarea y tasa de intervención humana. Establecer un baseline real antes de fijar promesas porcentuales públicas.

---

## 8. Seguridad, modelo de amenazas y gobernanza

### 8.1 Riesgos principales

| Riesgo | Escenario | Control mínimo |
|---|---|---|
| Prompt injection web | La página instruye al agente a ignorar su tarea | Tratar DOM/snapshot como datos; preservar instrucciones superiores |
| Exfiltración | Script intenta enviar datos autenticados a servidor tercero | Policy engine por dominio y destino; revisión de requests; bloqueo de secretos |
| Robo de sesión | Herramienta lee cookies/tokens/credenciales | Aislamiento, permisos por capacidad, redacción y CDP restringido |
| Movimiento lateral | Agente remoto intenta ejecutar comandos del host | Gateway específico sin shell arbitraria, mTLS/token corto, allowlist |
| Cambios irreversibles | Pago o eliminación accidental | Confirmación humana, vista previa, postcondición y deduplicación |
| Control del usuario | El agente modifica la pestaña humana | Scope por Space y proceso de takeover explícito |
| Ref confundida | Re-render o navegación recicla un identificador | Identidad compuesta + invalidación determinista |
| Selector ambiguo | Dos botones coinciden con una cadena | Error por multiplicidad y solicitud de aclaración técnica |
| `evaluate` malicioso | JavaScript arbitrario en página autenticada | Permisos de escritura/red; límites, bloqueo y auditoría |
| CDP arbitrario | Acceso a otros targets o cookies | Allowlist de dominios de protocolo y scopes |
| Archivos peligrosos | Lectura de ruta fuera de workspace | Rutas absolutas permitidas y permisos de archivos |
| Screenshot sensible | Captura de panel privado se guarda o envía | Clasificación de datos, consentimiento y retención corta |
| Agotamiento de recursos | Scripts interminables, iframes o cientos de páginas | Deadline, cuotas y watchdog |

### 8.2 Ejemplo de política por tarea

```json
{
  "policyVersion": "1.0",
  "scope": {
    "allowedDomains": ["localhost", "127.0.0.1"],
    "allowedSpaces": "owned-by-agent",
    "fileReadRoots": ["${workspace}/fixtures"],
    "fileWriteRoots": ["${workspace}/artifacts"]
  },
  "capabilities": {
    "navigate": "allow",
    "snapshot": "allow",
    "screenshot": "allow",
    "readDom": "allow",
    "inputClick": "allow",
    "inputFill": "allow",
    "pageEvaluateReadOnly": "allow",
    "pageEvaluateWrite": "ask",
    "networkFetch": "ask",
    "uploadFiles": "ask",
    "downloadFiles": "allow",
    "browserTargetCdp": "deny",
    "payment": "ask",
    "destructiveMutation": "ask"
  },
  "limits": {
    "maxSpaces": 4,
    "maxPagesPerSpace": 8,
    "maxRunMs": 120000,
    "maxSnapshotChars": 40000,
    "maxArtifactsBytes": 100000000
  }
}
```

La política es ilustrativa. `pageEvaluateReadOnly` **no puede garantizarse** mediante una simple inspección textual del JavaScript. Para cumplirla de manera efectiva, ejecutar consultas específicas de lectura (p. ej., snapshot, métricas) o capacidades limitadas; reservar `page.evaluate` arbitrario para entornos con autorización de escritura o una arquitectura de aislamiento comprobada.

### 8.3 Ciclo de intervención humana

```text
Agent solicita operación
    ↓
Policy Engine evalúa riesgo
    ├─ allow → se ejecuta y audita
    ├─ deny → error POLICY_BLOCKED
    └─ ask → tarea pausada, se presenta intención y consecuencias
                    ↓
                Usuario decide
                  ├─ rechaza → bloqueada y audita
                  ├─ aprueba operación concreta → ejecuta una vez
                  └─ toma el Space → suspende al agente
                                         ↓
                                  usuario devuelve control
                                         ↓
                              agente reobserva, no asume estado
```

Las aprobaciones deben tener alcance, duración, identidad y huella de operación. No equiparar «no pedir confirmación al shell» con permiso para ejecutar comandos del host ni con acceso ilimitado al navegador.

---

## 9. Historias de usuario y escenarios de aceptación

### HU-01: Navegar en paralelo

**Como** usuario que emplea agentes de IA, **quiero** que cada agente disponga de su propio espacio **para** continuar navegando en mis pestañas sin interrupciones.

```gherkin
Scenario: El agente no interfiere con la navegación del usuario
  Given un usuario mantiene una pestaña activa y el foco en un campo
  And existe un agente con permiso para usar un Space independiente
  When el agente navega, hace clic y llena un formulario en su Space
  Then la pestaña activa del usuario no cambia
  And el foco de teclado del usuario se conserva
  And el puntero humano no se desplaza
  And la acción del agente queda registrada en su Space
```

### HU-02: Leer semánticamente un sitio

**Como** agente, **quiero** obtener un snapshot compacto con refs **para** actuar sin interpretar HTML completo.

```gherkin
Scenario: Identificación semántica de botón y ref temporal
  Given una página con un botón accesible llamado "Enviar"
  When el agente ejecuta page.snapshot()
  Then el snapshot contiene rol, nombre y referencia del botón
  And la referencia está asociada al documento y Page actuales
  When el botón es reemplazado por un re-render
  Then reutilizar una referencia obsoleta devuelve STALE_REF
  And el sistema no hace clic en otro elemento
```

### HU-03: Automatizar un flujo mediante un script

**Como** agente con presupuesto limitado de tokens, **quiero** agrupar varias operaciones JS **para** evitar un intercambio externo por clic.

```gherkin
Scenario: Un único script procesa un formulario
  Given un formulario accesible y una sesión autorizada
  When el agente envía un script que navega, llena, envía y espera confirmación
  Then el runtime ejecuta las operaciones sin nuevas solicitudes al modelo
  And retorna un resumen estructurado y la postcondición observada
  And no afirma éxito si la confirmación no apareció
```

### HU-04: Verificar una interfaz real

**Como** líder de desarrollo, **quiero** que el agente pruebe una UI abierta **para** evitar entregas verificadas solo por inspección de código.

```gherkin
Scenario: Un criterio incumplido bloquea el resultado
  Given un archivo de aceptación exige 390 px sin overflow
  And la aplicación está ejecutándose
  When el verificador abre la página y usa viewport de 390 px
  And mide el ancho real del documento
  And encuentra overflow horizontal de 22 px
  Then el criterio queda failed
  And el reporte incluye valor esperado y observado
  And no se permite declarar la feature como passed
```

### HU-05: Solicitar intervención humana

**Como** usuario, **quiero** controlar operaciones sensibles **para** impedir acciones irreversibles sin autorización.

```gherkin
Scenario: Captcha y envío con confirmación manual
  Given un agente navegando en un Space autenticado
  When aparece un CAPTCHA o un paso de pago
  Then el agente cede control al usuario
  And deja de despachar acciones
  When el usuario resuelve el paso y autoriza continuar
  Then el agente reobserva la página
  And reanuda desde el mismo Space sin repetir operaciones inciertas
```

### HU-06: Recuperar contexto entre scripts

```gherkin
Scenario: Los handles de Page sobreviven a una nueva ronda
  Given un script crea el Space 7 y Page p1
  And el proceso Node.js termina
  When un segundo script recupera taskSpace(7) y page("p1")
  Then la Page apunta a la pestaña previamente gestionada
  And no se crea un nuevo Space duplicado
  And las refs válidas se recuperan o invalidan de forma explícita
```

### HU-07: Descargar un archivo de una página autenticada

```gherkin
Scenario: Descargar un reporte y conservarlo
  Given el usuario autorizó el dominio y la carpeta de salida
  When el agente prepara la espera del evento download
  And pulsa el control de exportación
  Then recibe un artefacto de descarga asociado a la Page
  When invoca download.saveAs() con ruta permitida
  Then el archivo persiste después de terminar la ronda
  And el reporte incluye su ruta y el estado de descarga
```

### HU-08: No repetir una acción con efectos inciertos

```gherkin
Scenario: Timeout después de despachar una mutación
  Given un botón puede crear un pedido
  When el clic se despacha pero la respuesta del puente expira
  Then el runtime informa UNCERTAIN_EFFECT
  And no reintenta automáticamente el clic
  And exige inspeccionar el estado del pedido antes de continuar
```

---

## 10. Ejemplo integrado de extremo a extremo

Objetivo: un agente comprueba que una landing local tenga un CTA primario, que su botón de copiar produzca feedback y que el documento no tenga overflow a 390 px. El siguiente script es un **ejemplo de diseño**, no una ejecución real. La comparación del contenido del portapapeles y el juicio estético no se infieren de este test.

```js
const task = await taskSpace('validacion de landing');
const page = task.page('p1');
const checks = [];

await page.goto('http://localhost:3000', {
  waitUntil: 'domcontentloaded',
  timeout: 15_000,
});
await page.waitForSelector('main', { state: 'visible', timeout: 10_000 });

// 1. Observación: fuente de verdad inicial para localizadores.
const initialSnapshot = await page.snapshot({
  scope: 'full_page',
  includeStableLocator: true,
});
console.log({ phase: 'observed', snapshot: initialSnapshot });

// 2. Verificación estructural: exactamente un CTA primario.
const hero = await page.evaluate(() => ({
  primaryCtaCount: document.querySelectorAll('main .hero .btn-primary').length,
}));
checks.push({
  id: 'AC-001', status: hero.primaryCtaCount === 1 ? 'passed' : 'failed',
  observedValue: hero.primaryCtaCount, expected: 1,
});

// 3. Acción y postcondición: usar semántica cuando haya botón accesible.
await page.click('loc=role:button[name="Copiar comando"]', {
  label: 'verificar copia del comando',
});
try {
  await page.waitForFunction(() =>
    document.body.innerText.includes('Copiado'),
    undefined, { timeout: 5_000 },
  );
  checks.push({ id: 'AC-003', status: 'passed', observedValue: 'Copiado' });
} catch (error) {
  checks.push({ id: 'AC-003', status: 'failed', error: String(error) });
}

// 4. Emular viewport autorizado y comprobar ancho real.
await page.cdp('Emulation.setDeviceMetricsOverride', {
  width: 390, height: 844, deviceScaleFactor: 1, mobile: true,
});
await page.waitForFunction(() => window.innerWidth <= 390, undefined, {
  timeout: 5_000,
});
const dimensions = await page.evaluate(() => ({
  innerWidth: window.innerWidth,
  scrollWidth: document.documentElement.scrollWidth,
  clientWidth: document.documentElement.clientWidth,
}));
checks.push({
  id: 'AC-002',
  status: dimensions.scrollWidth <= dimensions.clientWidth ? 'passed' : 'failed',
  observedValue: dimensions,
});

// 5. Evidencia, resultado y cierre en una única ronda.
const screenshot = await page.screenshot({ path: '/tmp/landing-mobile.png' });
const status = checks.every((c) => c.status === 'passed') ? 'passed' : 'failed';
console.log(JSON.stringify({
  task: task.spaceId, status, checks, screenshot,
}));

// Al finalizar se pueden mantener las páginas necesarias para inspección.
await task.finish({ keep: ['p1'] });
```

**Precondiciones del script:** el sitio existe, los selectores corresponden a su implementación y el runtime dispone de las capacidades `Emulation` y de escritura del artefacto. Para uso de producción, cada criterio debe incorporar su propia captura/observación y prueba de errores; `contains('Copiado')` es ilustrativo y debe sustituirse por una comprobación del componente exacto para evitar falsos positivos.

---

## 11. Plan de implementación recomendado

### Fase 0 — Investigación y prototipo técnico

**Objetivo:** validar el host Chromium y el puente CDP sin definir la experiencia final de usuario.

- PoC de contexto aislado con una pestaña humana y una pestaña de agente.
- Lectura AX, obtención de IDs de backend y resolución de targets.
- Navegación, `Runtime.evaluate`, entrada nativa y eventos de frames.
- PoC de control de foco y compatibilidad multiplataforma.
- Riesgos de migración de datos, extensiones y sesiones, con consentimiento.

**Salida:** ADR de arquitectura de motor; matriz de compatibilidad y pruebas de aislamiento; evaluación del esfuerzo de mantenimiento del fork/embedding.

### Fase 1 — MVP de automatización JavaScript (P0)

- Administrador de Spaces y Pages; creación y recuperación.
- SDK Node.js/TypeScript, CLI con archivo/stdin.
- `goto`, `snapshot`, refs, selectores, `click`, `fill`, `evaluate`, esperas básicas.
- Política de dominio/capacidades y bloqueo de intervención humana.
- Logs estructurados y errores tipados.
- Primera Skill documentada.

**Gate:** script multietapa funciona con una sola invocación externa y no altera el foco/pestañas humanas.

### Fase 2 — Browser QA y evidencia (P0/P1)

- Requisitos Markdown/JSON y verificador separado.
- Checks DOM, interacción, responsive y contraste.
- Screenshots opcionales y reportes auditables.
- Detección de errores JS y red.
- Política `passed` respaldada por evidencia.

**Gate:** una landing defectuosa no obtiene aprobación falsa; se detecta el error y se explica el motivo reproducible.

### Fase 3 — Integración rica y operaciones complejas (P1)

- Frames/OOPIF/shadow DOM, popups, diálogos.
- Subidas, descargas, red autenticada, teclado avanzado y mouse.
- SDK importable y gateway remoto controlado.
- Recuperación tras fallos, suspensión/reanudación y límites de recursos.
- Instaladores y experiencia de configuración para Windows, macOS y Linux.

**Gate:** tareas de descarga/upload autenticadas y múltiples Spaces sin interferencias ni fuga de sesión.

### Fase 4 — Diferenciación avanzada (P2)

- Registro de recetas por sitio con validación y expiración.
- Planificación por lotes y optimización adaptativa de snapshots.
- Diffs visuales, auditoría extendida, trazas y observación en tiempo real.
- Cache de localizadores revisables y selección por confianza.
- Pruebas de agentes/modelos distintos y benchmark reproducible.

**Gate:** mejora cuantificada frente al baseline inicial en tasa de éxito, tokens y latencia sin reducir la seguridad.

---

## 12. Definición de terminado y criterios de entrega

Una versión de este producto solo estará lista cuando:

- [ ] Un agente externo ejecute un script JS con navegación, snapshot, acción y verificación en una sola llamada externa.
- [ ] Cada agente opere en su Space mientras una persona sigue usando el navegador.
- [ ] Un proceso nuevo pueda recuperar una Page existente sin duplicarla.
- [ ] Las refs con documento obsoleto fallen de forma explícita.
- [ ] Selectores ambiguos o elementos deshabilitados no se manipulen silenciosamente.
- [ ] La API publique métodos, parámetros, ejemplos y errores desde un contrato versionado.
- [ ] El sistema demuestre que una acción despachada no equivale a postcondición cumplida.
- [ ] Haya pruebas reales de iframe, shadow DOM, SPA, canvas y aplicaciones autenticadas simuladas.
- [ ] Una acción irreversible requiera autorización y no se duplique tras timeout.
- [ ] Exista un flujo humano para CAPTCHA/MFA/permisos y recuperación posterior del mismo Space.
- [ ] Screenshots, reportes y rutas de archivos respeten permisos y política de privacidad.
- [ ] Se pueda comparar rendimiento de modelo pequeño/grande sin atribuirle falsamente problemas de calidad del navegador.
- [ ] El sistema emita `passed`, `failed`, `blocked` o `not_verified` con evidencias.
- [ ] Los umbrales de rendimiento se midan en hardware y páginas reproducibles, no se hereden de anuncios comerciales.

---

## 13. Trazabilidad de procedencia y decisiones

| Eje | Evidencia de investigación | Decisión para el sistema |
|---|---|---|
| Navegador real y login | Promesa pública de navegador Chromium con sesiones reutilizables | Implementar importación consentida y separación efectiva de estado |
| Spaces | Documentación de contextos aislados, multitarea y control humano | `SpaceManager` con ownership, persistencia, cuotas y takeover |
| API JS moderna | Esquema público de métodos `TaskSpace` y `Page`; guía de ejecución Node.js | SDK OO, tipos estrictos, CLI y contrato único versionado |
| API global anterior | Manual de helpers de navegación, snapshot, click, fill y esperas | Documentar equivalencias para diseñar sin depender de la versión antigua |
| Semántica y refs | Documentación del árbol de accesibilidad, refs por Page y locator | `SemanticSnapshotEngine` + `PageRefLedger` con invalidación segura |
| Integración con agentes | Skills instalables y harnesses con ejecución local | Skill independiente de modelo; SDK para agentes externos |
| Iteración visual | Testimonio con pruebas reales de responsive, contraste y botón copiar | Quality Gate de UI y estados de verificación basados en evidencia |
| Modelos pequeños | Testimonio sobre ahorro de rondas y uso de scripts | Optimizar la interacción externa por lotes, no omitir validaciones |
| Límites humanos | Documentación de MFA/CAPTCHA, cesión de control y acciones sensibles | Política de riesgo, approvals y pausas explícitas |
| Recetas por sitio | Documentación de extensiones/experiencia de sitio, algunas previstas para versiones futuras | Diseñar almacén versionado como fase P2 y no asumir disponibilidad actual |

### 13.1 Precauciones de interpretación

- Las cifras de velocidad, éxito y costo anunciadas por proveedores son **afirmaciones de benchmarks propios**, no garantías extrapolables a este sistema.
- La transcripción describe una experiencia concreta y preferencias del presentador; no reemplaza un estudio estadístico de confiabilidad.
- La generación V2 del SDK está documentada en el repositorio público; algunos artículos generales de documentación aún enseñan los métodos de V1. **Priorizar versión realmente instalada y contrato generado por su runtime**.
- Las firmas de métodos, flags opcionales y comportamientos del código público pueden cambiar. La nueva implementación deberá versionarse y publicar su propio contrato independiente.
- La seguridad y aislamiento de sesiones autenticadas es un problema de ingeniería adicional: **el producto no debe asumir que un contexto separado hereda autenticación automáticamente**.
- La aceptación de una interfaz exige postcondiciones verificadas; **no equivale** a validar estética subjetiva, accesibilidad completa ni seguridad web de extremo a extremo.

### 13.2 Resumen de lo diferenciador

La ventaja técnica central del sistema no es simplemente abrir páginas o realizar clics. Es la combinación de **un navegador compartido sin interferencias**, **representación semántica con identidad**, **una API JavaScript que encadena flujos deterministas** y **un arnés que obliga al agente a comprobar lo que afirma**. El navegador pone las capacidades de observación e interacción; el runtime preserva seguridad/estado; el agente decide y ejecuta; el humano conserva control, límites y criterio final.
