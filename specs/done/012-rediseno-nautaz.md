# Nautaz — Especificación de rediseño de la interfaz de escritorio

> **Estado:** done — 2026-11-15 — fases A y B (§16 pasos 1–10) implementadas y verificadas en Linux con CEF real; 18 de 18 criterios cumplidos (AC-07 y AC-14 validados manualmente por el usuario con ratón y teclado reales). Evidencia al final del documento.
Versión: 1.0 · Fecha: 15 de noviembre de 2026
Estado: especificación para adaptar e implementar sobre el proyecto existente.

## 1. Instrucción principal para el agente implementador

Actúa como diseñador de producto y desarrollador de interfaces de escritorio. Inspecciona primero el repositorio de Nautaz y después implementa el rediseño descrito en este documento sobre la aplicación existente. Utiliza el mockup de esta conversación como referencia visual de composición, no como una captura que debas reproducir literalmente.

Nautaz es un navegador basado en Chromium controlado por agentes de IA. La interfaz permite al desarrollador observar las páginas, identificar qué hace cada agente y diagnosticar problemas. El agente conserva el control del navegador; seleccionar un espacio, abrir su consola o cambiar su tamaño visual no debe intervenir en su ejecución.

Adapta la solución al framework, motor de renderizado, sistema de estilos, componentes, eventos y almacenamiento que ya tenga el proyecto. No supongas que utiliza Electron, React, Tauri, un framework CSS o una biblioteca de paneles concreta. Evita reescribir el producto o introducir dependencias cuando lo existente resuelva el requisito.

Implementa funciones reales. No sustituyas navegadores por imágenes, iframes arbitrarios o contenido simulado. Si una capacidad necesita datos o soporte del motor que no existen, identifica la limitación y aplica la alternativa indicada en esta especificación.

## 2. Resultado esperado

Transformar la vista actual de tarjetas grandes en un entorno de trabajo compacto, con ventanas de observación redimensionables y una consola compartida por selección.

El desarrollador debe poder responder rápidamente:

- ¿Qué página está abierta en cada espacio?
- ¿Qué agente está conectado y qué está haciendo, cuando esos datos existen?
- ¿El navegador está cargando, disponible, desconectado o en error?
- ¿Qué viewport utiliza, a qué escala lo estoy viendo y cuánta memoria consume?
- ¿Hay errores de consola o peticiones fallidas?
- ¿Puedo ampliar una vista sin modificar la sesión?

Los cuatro espacios del ejemplo no son un límite del producto. Deben conservarse las capacidades y el número de sesiones que soporte actualmente Nautaz.

## 3. Auditoría obligatoria del proyecto

Antes de editar, revisar AGENTS.md y las instrucciones locales aplicables. Localizar y documentar brevemente:

| Área | Qué identificar |
| --- | --- |
| Interfaz | Punto de entrada, componentes de workspace y estilos actuales. |
| Navegadores | Cómo se crean, renderizan, adjuntan, ocultan y destruyen los espacios. |
| Estado | Identificadores estables, selección, navegación, carga y errores. |
| Comunicación | APIs, IPC, CDP, sockets u otros eventos realmente disponibles. |
| Geometría | Viewport real, tamaño del contenedor, escala y densidad de píxeles. |
| Diagnóstico | Fuentes disponibles para memoria, consola, red y actividad. |
| Preferencias | Persistencia, idioma, tema claro/oscuro/automático y atajos. |
| Calidad | Comandos existentes de compilación, lint y validación. |

Crear una correspondencia entre los componentes actuales y los componentes propuestos. Los nombres de componentes de este documento son conceptuales: reutilizar los equivalentes del proyecto.

Continuar con decisiones reversibles dentro del alcance. Consultar solamente si existe una ambigüedad que implique perder funciones, datos o cambiar de forma importante la arquitectura.

## 4. Dirección visual y referencias

La dirección es una herramienta de desarrollo contemporánea: densidad ajustable, jerarquía clara, paneles acoplados, divisores visibles y observación contextual. La innovación debe venir de la organización y del seguimiento de los agentes, sin añadir decoración que reste área a las páginas.

Referencias consultadas para orientar la propuesta:

- VS Code, modernización de interfaz y densidad compacta: https://code.visualstudio.com/blogs/2026/10/15/modern-ui
- VS Code, organización del entorno: https://code.visualstudio.com/docs/configure/custom-layout
- Cloudflare Browser Run, vistas en vivo e inspección por página: https://developers.cloudflare.com/browser-run/features/live-view/
- Browserbase, observabilidad: https://www.browserbase.com/observability

Estas referencias justifican patrones generales; no imponen APIs, proveedores ni dependencias a Nautaz.

### Correcciones respecto del mockup

El mockup es conceptual. En la implementación:

- Todas las superficies propias de Nautaz serán planas, sin degradados ni efectos de vidrio.
- Los estados usarán los tokens de marca y etiqueta/icono; el verde del mockup no se incorpora como token nuevo.
- Los nombres, agentes, métricas y registros provendrán de la aplicación.
- Las escalas se calcularán; los porcentajes del mockup son ilustrativos.
- No se copiarán inconsistencias de recuento de agentes ni la composición interna de las páginas.
- La cantidad de agentes conectados se calculará con identidades únicas disponibles, no a partir del número de espacios.

## 5. Sistema de diseño

### 5.1. Colores

| Token | HEX sRGB | Aplicación |
| --- | --- | --- |
| Abisal | #103E48 | Firma, cabecera y superficies de marca. |
| Canal | #236F7A | Acciones, selección y estados activos. |
| Bruma | #E7EEF0 | Fondo de trabajo y superficies secundarias. |
| Sal | #F6F8F7 | Fondo principal y paneles claros. |
| Tinta | #172A30 | Lectura e iconos principales. |
| Arena | #D6AE60 | Detalles cálidos o superficies con texto Tinta. |
| Borde | #CBD7DB | Separadores decorativos y límites secundarios. |
| Error | #B23C35 | Errores con icono y etiqueta. |
| Aviso | #855A16 | Advertencias con icono y etiqueta. |
| Info | #285F99 | Información con icono y etiqueta. |

Proporción orientativa en tema claro: 70 % Sal/Bruma, 20 % Tinta/Abisal, 8 % Canal y hasta 2 % Arena. No aplicar estas proporciones al contenido de las páginas observadas.

Tinta sobre Sal y Abisal sobre Sal para lectura; Sal sobre Abisal o Canal para controles; Tinta sobre Arena para destacados. Arena sobre Sal no se permite para texto normal o límites esenciales. Borde puede separar superficies, pero no será la única señal de un control o divisor que necesite contraste de 3:1.

Conservar los temas existentes. La propuesta clara es la referencia principal; adaptar el tema oscuro mediante tokens semánticos y contraste verificado, sin inventar una segunda identidad cromática ni teñir páginas. Preservar el modo automático si existe.

### 5.2. Tipografía

Usar Manrope 400, 600 y 700, preferentemente desde los recursos locales de la aplicación. Si falta, integrarla siguiendo el mecanismo existente y su licencia, con fallback del sistema.

| Uso | Tamaño / interlínea | Peso |
| --- | --- | --- |
| Título de vista, cuando sea necesario | 28 / 36 px | 700 |
| Sección | 20 / 28 px | 700 |
| Cuerpo | 14 / 22 px | 400 |
| Controles | 14 / 20 px | 600 |
| Metadatos | 12 / 18 px | 400 |

No usar títulos grandes en la vista de observación por defecto. Para consola e identificadores técnicos, reutilizar la fuente monoespaciada del proyecto y cifras tabulares cuando sea posible.

### 5.3. Geometría

Medidas iniciales orientativas en píxeles lógicos:

| Elemento | Medida |
| --- | --- |
| Cabecera global | 40–44 px |
| Barra de herramientas del workspace | 32–36 px |
| Rail lateral opcional | 40–44 px |
| Lista lateral expandida | 176–220 px |
| Primera fila de cada ventana | 30–32 px |
| Fila de URL | 24–28 px |
| Pie de métricas | 22–24 px |
| Separación entre paneles | 6–8 px |
| Radio de panel | 6 px |
| Barra de estado global | 22–24 px |
| Inspector abierto inicialmente | Aproximadamente 180–240 px, ajustable |

Usar una escala de espaciado coherente de 4/8/12/16 px. Reducir paddings antes de reducir legibilidad. Los iconos pueden medir 16–18 px dentro de objetivos de interacción de 24 px como mínimo, idealmente 32 px.

## 6. Estructura de la interfaz

### 6.1. Cabecera global

Incluir logo existente, Nautaz, workspace actual y estado de conexión. Mantener búsqueda, configuración o controles de ventana solo si existen o son necesarios.

Eliminar el eslogan y el bloque introductorio grande de la pantalla principal. Mover idioma y tema a preferencias o a un menú compacto accesible, conservando sus funciones.

Si la ventana utiliza decoración nativa del sistema, no duplicar minimizar/maximizar/cerrar. Respetar zonas arrastrables y zonas interactivas de la tecnología de escritorio existente.

### 6.2. Navegación lateral plegable

Mostrar una lista compacta de espacios con favicon, título, estado y agente cuando exista. Incluir búsqueda local si la cantidad de espacios lo justifica. Seleccionar una fila enfoca la observación de ese espacio y actualiza el inspector.

El listado expandido debe poder ocultarse para recuperar anchura. Evitar un rail adicional si solo duplica navegación sin destinos reales. No crear pantallas de historial, grabaciones o sesiones ficticias para llenar iconos.

Identificadores largos disponibles en detalles y mediante copiar; no necesitan ocupar siempre la fila principal. En títulos largos usar elipsis y acceso al texto completo.

### 6.3. Barra del workspace

Controles principales:

- Vista general: restaurar el conjunto de espacios visibles.
- Enfocar: ampliar el espacio seleccionado dentro del workspace.
- Distribución: elegir las composiciones realmente implementadas.
- Ajustar vista: adaptar la escala visual a los paneles.
- Indicador de solo observación cuando corresponda.

No añadir controles de navegación manual por página como si el desarrollador fuera su operador.

### 6.4. Mosaico de ventanas

Usar paneles acoplados redimensionables. Evitar ventanas superpuestas como comportamiento inicial. Permitir redistribución por arrastre si el proyecto ya la facilita o puede incorporarse sin comprometer el motor.

Distribuciones objetivo:

| Distribución | Comportamiento |
| --- | --- |
| Mosaico equilibrado | Reparto uniforme para páginas con geometría semejante. |
| Mixta | Una vista principal, secundarias apiladas y una columna vertical para móvil. |
| Enfoque | Una vista ocupa el área principal; las otras sesiones continúan activas. |

No forzar siempre el mosaico mixto de la imagen. Adaptar la composición al número de espacios, geometría, tamaño disponible y preferencia del usuario. Si la distribución mixta requiere una ampliación relevante, entregar primero mosaico y enfoque funcionales y declarar la limitación.

## 7. Ventana de observación por espacio

### 7.1. Anatomía

1. Fila de identidad: favicon, título, estado y acciones de consola, enfoque y menú contextual.
2. Fila de URL: URL de solo lectura, copiable, con información de esquema/seguridad si está disponible.
3. Superficie de observación: página real, sin teñir, deformar ni recortar silenciosamente.
4. Pie técnico: memoria disponible, viewport real y escala visual.

Mostrar una sola señal clara de selección, mediante borde Canal o indicador equivalente con contraste suficiente. No repetir toda la información en badges y cabeceras adicionales.

No mostrar candado de seguridad de forma decorativa o asumir que HTTPS implica una conexión sin errores. Si no se conoce el estado de seguridad, mostrar únicamente la URL.

### 7.2. Información técnica

Ejemplo de formato, no de valores para producción:

`248 MB · 1280 × 800 · Vista 45 %`

| Dato | Regla |
| --- | --- |
| Título | Dato real; fallback al dominio y después a «Espacio» con ID corto. |
| URL | Valor actual; copiable; texto completo accesible aunque se trunque. |
| Memoria | Dato real con unidad, alcance y momento de actualización. |
| Viewport | Dimensiones del viewport del navegador en píxeles CSS. |
| Vista | Escala aplicada a su representación en Nautaz. |
| ID | Estable, disponible en detalles y copiar. |
| Agente | Identidad real, si la conexión la proporciona. |
| Última acción | Solo cuando existe evento fiable asociado al espacio. |

En ventanas estrechas, priorizar título/estado, URL, viewport y escala. Mover memoria e identidad de agente a una segunda línea compacta o a detalles. La memoria debe seguir siendo consultable sin abrir una pantalla distinta.

### 7.3. Estados diferenciados

Separar el estado de página, conexión y actividad del agente. «Página cargada» no significa «agente trabajando».

Estados mínimos según las capacidades reales: sin página, cargando, disponible, desconectado, error y cerrado. Actividad del agente: explorando, navegando, en espera u otra etiqueta solo si el protocolo la informa.

No inferir acciones como «haciendo clic» a partir de un cambio de captura. No convertir cualquier error de consola en estado fallido del navegador.

## 8. Redimensionado, viewport y escala

Esta separación es un requisito central.

| Operación | Modifica | No debe modificar |
| --- | --- | --- |
| Redimensionar panel | Área local disponible para observar. | Viewport, sesión, navegación o zoom de la página. |
| Ajustar vista | Escala de representación local. | Layout responsive de la página. |
| Cambiar viewport | Dimensiones reales de la página del agente. | Identidad de la sesión, salvo limitación documentada del motor. |

### Ajuste visual

Sea W × H el viewport en píxeles CSS y A × B el área útil de previsualización, descontando el chrome del panel:

`escala = min(A / W, B / H)`

Si se decide no ampliar por encima de 100 %, aplicar `min(1, escala)`. Mantener la relación de aspecto y centrar el contenido con fondo neutro cuando sobren márgenes. El porcentaje mostrado se deriva de esa escala.

Si el flujo usa capturas con densidad de píxeles distinta, normalizar primero la geometría entre píxeles físicos y CSS; no confundir devicePixelRatio con escala visual. Adaptar este cálculo al mecanismo real de renderizado.

Ofrecer «Ajustar» y, si es viable, «100 %» con desplazamiento local explícito. El desplazamiento local de una imagen o superficie de observación no enviará scroll a la página.

### Cambio de viewport

Si la función existe, ubicarla en el menú del espacio o sus detalles, claramente separada de «Vista». Identificarla como «Viewport del navegador» y explicar que afecta la página utilizada por el agente.

Si el desarrollador puede modificarlo, sincronizar el cambio con el mecanismo de control existente y evitar carreras con el agente. No introducir una nueva vía de modificación sin coordinación. Si esa capacidad no existe, limitarse a mostrar dimensiones reales.

## 9. Vistas móviles

Soportar simultáneamente espacios de escritorio y móviles. Una vista móvil debe conservar el viewport vertical real; no será una página de escritorio encogida ni una captura deformada.

La distribución puede reservar una columna estrecha y alta para una vista móvil. No añadir marcos de teléfono, notch ni elementos decorativos. Indicar dimensiones reales y escala de observación.

Cambiar únicamente el viewport no equivale a una emulación móvil completa. Mostrar «Viewport móvil» cuando solo se cambian dimensiones; usar «Emulación móvil» únicamente si existen ajustes reales de agente de usuario, touch y otros parámetros del motor.

Al enfocar una vista móvil, mantener su geometría y utilizar márgenes neutros.

## 10. Inspector compartido

Un solo inspector acoplado al borde inferior del workspace, plegable y redimensionable. Cerrado por defecto si no hay una preferencia previa; el mockup lo muestra abierto para explicar su funcionamiento.

Abrir la consola desde una ventana selecciona ese espacio y abre el inspector con su identidad visible. La cabecera debe mostrar título e ID corto del espacio inspeccionado.

Al cambiar de espacio, actualizar el contenido de forma coherente. Suscripciones y registros no se mezclarán entre sesiones. No implementar fijación del inspector a otro espacio en la primera versión, salvo que ya exista y su estado se indique claramente.

### Pestañas

| Pestaña | Contenido |
| --- | --- |
| Consola | Registros reales del navegador seleccionado. |
| Red | Peticiones y fallos, si el motor ya puede informarlos. |
| Actividad | Comandos/eventos reales asociados al agente y espacio. |
| Detalles | ID, URL completa, viewport, escala, conexión y alcance de métricas. |

Consola y Detalles son la prioridad. Mostrar Red y Actividad únicamente si disponen de integración real; si su incorporación queda pendiente, declararlo en la entrega, sin dejar pestañas vacías que prometan funcionalidad.

### Consola

Incluir marca de tiempo, nivel con icono y etiqueta, mensaje y origen cuando esté disponible. Ofrecer filtro textual y por nivel, contadores coherentes, copiar registro y vaciar la vista local.

Vaciar la vista no debe limpiar el estado del navegador ni borrar registros de otras sesiones. Los mensajes largos se expanden o ajustan sin romper la anchura del panel. Mantener autoscroll solo mientras el usuario esté al final y ofrecer «Ir al último registro» cuando se aleje.

No introducir evaluación manual de JavaScript en modo observación. Conservar una función existente de ejecución manual solo mediante su modo de intervención explícito y política de control actual.

Usar un buffer acotado y virtualización cuando el volumen lo requiera. Indicar si se descartan mensajes antiguos y si la captura empezó al conectar el inspector; no prometer historial previo que el sistema no conserva.

## 11. Memoria y datos de observabilidad

La memoria de una página no siempre coincide con la del proceso que la renderiza. Chromium puede compartir procesos entre páginas.

Reglas obligatorias:

- Usar la fuente real disponible y documentar su alcance: página, proceso, sesión o aplicación.
- Si solo hay memoria de proceso compartido, etiquetar «RAM proceso» y explicarlo en detalles.
- No sumar procesos compartidos varias veces al calcular un total.
- No presentar heap de JavaScript como consumo total del navegador.
- Mostrar «No disponible» cuando falte soporte; reservar «0» para una medición real.
- Si un dato está desactualizado, indicarlo y conservar su última fecha de medición.
- Si el total por agente o espacio no es fiable, omitirlo y mostrar el consumo global medido por separado.

Como punto de partida, actualizar métricas cada 2–5 segundos si el motor y las mediciones lo permiten. Favorecer eventos existentes frente a polling. Suspender o reducir actualizaciones visuales cuando Nautaz esté minimizado, sin detener la ejecución de los agentes.

El contador global de espacios y agentes debe reflejar datos reales. Si no existe identidad de agente, mostrar conexiones u omitir ese contador.

## 12. Interacción y control del agente

La vista será de observación por defecto:

- Clic, teclado y rueda sobre la representación no deben llegar al navegador del agente.
- Seleccionar, enfocar, copiar URL, filtrar logs y reorganizar paneles son operaciones locales.
- Seleccionar un panel no debe robar el foco del navegador automatizado.
- Cursor y resaltados del agente se dibujarán como una capa local si existen coordenadas fiables; no se inyectarán en la página.
- Las coordenadas de overlays deben transformarse usando la escala y los márgenes de la previsualización.
- No mostrar cursores o acciones simuladas si faltan datos.

Si el proyecto admite control manual, preservar la función con un modo explícito y el mecanismo de coordinación existente. Pausar, recargar, navegar o cerrar una sesión son acciones sobre el navegador; no deben confundirse con acciones de observación.

Distinguir «Ocultar panel» de «Cerrar sesión». Ocultar o enfocar otra ventana nunca destruirá el navegador. Aplicar la política existente para acciones que interrumpan agentes.

## 13. Adaptación a tamaños y cantidades de espacios

Validar como mínimo 1920 × 1080, 1440 × 900, 1280 × 800 y 1024 × 768 en píxeles lógicos.

- En pantallas amplias: lista expandida opcional, mosaico y consola inferior.
- Al reducir anchura: plegar navegación secundaria y mover metadatos a detalles.
- Cuando no sea legible mostrar todo: reducir paneles visibles o usar enfoque con acceso a los demás desde la lista.
- Evitar que el documento completo tenga scroll por tarjetas demasiado altas; el workspace ocupa el área disponible.
- Un panel tendrá inicialmente un mínimo orientativo de 280 × 220 px. Ajustarlo tras validar; no forzar todos los paneles bajo ese mínimo.
- No usar solo breakpoints globales: la densidad de cada ventana depende también de su contenedor.
- Para muchos espacios, mantener la lista navegable y permitir observar un subconjunto sin detener las sesiones ocultas.

La consola abierta no debe dejar el área de observación inutilizable. Limitar su altura máxima y permitir cerrarla fácilmente.

## 14. Accesibilidad, localización y preferencias

Texto normal: al menos 4,5:1; texto grande y componentes esenciales: al menos 3:1. Comprobar estados normal, hover, focus, seleccionado y disabled en el contexto real.

Foco visible de 2 px con separación de 2 px. Estados siempre acompañados de texto o icono accesible. Respetar reduced-motion.

Todos los controles deben funcionar con teclado. Los divisores deben permitir ajuste por teclado, tener nombre y exponer posición; si se usa una superficie nativa, adaptar el mecanismo a su API accesible.

Tooltips y nombres accesibles para iconos. No depender de hover para consultar información esencial. Mantener los atajos existentes; cualquier atajo nuevo se documentará y no colisionará con los del sistema.

Preservar ES/EN si ya existe. Añadir textos a su sistema de traducciones, no hardcodearlos. No traducir títulos, URLs ni mensajes propios de páginas externas.

Persistir mediante el mecanismo del proyecto: tema, idioma, densidad, distribución, proporciones de paneles, navegación plegada y altura/visibilidad del inspector. Restaurar selección solo si su espacio sigue existiendo. Esta preferencia visual no implica restaurar automáticamente sesiones cerradas.

## 15. Integración técnica y rendimiento

Reutilizar las capas de estado y comunicación existentes. Separar conceptualmente:

- Estado de sesión/navegador: URL, viewport, conexión, agente y lifecycle.
- Estado de presentación: selección, layout, escala local, visibilidad e inspector.
- Observabilidad: métricas, registros y timestamps por ID estable.

No duplicar estas fuentes en almacenes incompatibles. No recrear navegadores al cambiar layout, seleccionar una ventana o alternar tema.

Si el motor usa vistas nativas embebidas, comprobar que overlays, bordes, coordenadas, clipping e inspector funcionan con sus restricciones de composición. Si cambiar los bounds nativos también altera el viewport, no asumir que un resize de bounds cumple el ajuste visual independiente: utilizar una vía de observación soportada o informar la limitación y resolverla con el menor cambio viable.

No alterar el modo headless ni obligarlo a abrir interfaz. La UI de observación debe ser una capa compatible con el control por agentes existente.

Agrupar cambios de geometría durante el arrastre y liberar suscripciones al cerrar sesiones. Evitar un listener duplicado por render. Limitar buffers y capturas en memoria. Reducir actualizaciones de vistas ocultas solo en la capa de observación, sin frenar al agente.

Tratar títulos, URLs y registros como datos no confiables: renderizarlos como texto y no ejecutarlos como HTML o código. No exponer secretos de conexiones de depuración en URLs visibles o logs de interfaz.

## 16. Secuencia de implementación

1. Auditar el repositorio y elaborar la correspondencia entre funciones existentes y requisitos.
2. Crear o ajustar tokens de marca, tipografía y densidad sobre el sistema actual.
3. Reestructurar shell, cabecera, navegación plegable y barra del workspace.
4. Implementar el chrome compacto de cada espacio sin cambiar su lifecycle.
5. Incorporar ajuste visual, paneles redimensionables y enfoque; verificar viewport independiente.
6. Conectar datos reales, estados y memoria con alcance explícito.
7. Integrar inspector compartido y consola; añadir Red/Actividad donde haya soporte.
8. Persistir preferencias visuales, completar localización y accesibilidad.
9. Validar con espacios reales, mezcla escritorio/móvil y distintas resoluciones.
10. Entregar resumen, capturas de la interfaz resultante, verificaciones y limitaciones concretas.

No detenerse en una propuesta o scaffold si el repositorio permite implementar el alcance. Si un requisito está bloqueado por una limitación real del motor, completar el resto y detallar qué falta.

## 17. Criterios de aceptación

| ID | Criterio verificable |
| --- | --- |
| AC-01 | La interfaz conserva los espacios y funciones existentes y utiliza el motor real. |
| AC-02 | Se observan a la vez páginas de escritorio y un viewport vertical, con proporciones correctas. |
| AC-03 | Cada ventana permite identificar título, URL, estado, viewport y escala; la memoria está visible o consultable. |
| AC-04 | Redimensionar un panel cambia solo su representación; las dimensiones CSS de la página permanecen iguales. |
| AC-05 | «Ajustar vista» y «Viewport del navegador» son operaciones distintas. |
| AC-06 | Enfocar y volver al mosaico conserva sesiones, navegación y layout previo. |
| AC-07 | Abrir consola desde una ventana inspecciona esa sesión y muestra su identidad. |
| AC-08 | Cambiar selección no mezcla registros ni deja suscripciones duplicadas. |
| AC-09 | No se fabrican métricas, acciones, agentes o estados. |
| AC-10 | La memoria muestra su alcance real y los totales no duplican procesos compartidos. |
| AC-11 | La interacción de observación no envía clics, scroll o teclado al agente. |
| AC-12 | Los colores y superficies cumplen la marca; cada página mantiene sus colores originales. |
| AC-13 | El layout funciona en las resoluciones indicadas sin chrome cortado o scroll global innecesario. |
| AC-14 | Consola, paneles y navegación funcionan con teclado y tienen foco visible. |
| AC-15 | Tema, idioma y preferencias existentes siguen disponibles y se restauran de forma segura. |
| AC-16 | Sesión desconectada, error de carga, ausencia de métricas y cero espacios tienen estados claros. |
| AC-17 | Modo headless y conexiones de agentes conservan su funcionamiento. |
| AC-18 | Un resize o cambio de tema no destruye ni recrea navegadores. |

### Validaciones prioritarias

Ejecutar los checks exigidos por el repositorio. Priorizar validaciones de comportamiento para resize sin cambio de viewport, aislamiento de sesiones y consola, restauración de layout y bloqueo de entrada en modo observación. Usar pruebas existentes y añadir únicamente las necesarias para riesgos reales; no imponer una migración a TDD ni una nueva infraestructura de pruebas para cambios cosméticos.

Verificar manualmente una página con breakpoint responsive antes y después de redimensionar el panel: no debe cambiar de layout. Después, cuando esté soportado, cambiar expresamente el viewport y comprobar que sí responde.

Usar el mismo conjunto de sesiones para comparar consumo y respuesta antes/después. Reportar mediciones cuando existan, sin prometer mejoras porcentuales no verificadas.

## 18. Entrega esperada del agente

Al finalizar, proporcionar:

- Componentes y archivos modificados, con explicación breve.
- Correspondencia entre requisitos implementados y funciones disponibles.
- Capturas reales de vista general, mezcla móvil/escritorio, enfoque y consola.
- Comandos de validación ejecutados y sus resultados.
- Capacidades no disponibles y alternativa aplicada.
- Dependencias incorporadas y motivo, solo si fueron necesarias.

La implementación debe sentirse como una evolución coherente de Nautaz: una herramienta compacta para observar agentes y diagnosticar sus navegadores, adaptada a la base de código que ya existe.


## Evidencia (fase A, 2026-11-15, Linux)

Auditoría y correspondencia: `docs/rediseno-auditoria.md`.

- Implementado: cabecera de 44 px (marca, migas, «Solo observación», canal de control real, preferencias con tema/idioma/monitor), lista lateral plegable y redimensionable (favicon, título, agente = propietario de lease, estado, filtro, «Recursos» con RAM total), barra del workspace (Vista general, Enfocar = `layout maximize`, Distribución Automática/Mosaico/Mixta, Ajustar/100 %), paneles compactos (favicon real en chip de contraste, título, estado icono+texto, grabación, URL copiable con seguridad real, pie `RAM · W × H · Vista N %`, «Viewport móvil»/«Emulación móvil», menú con ID, URL y «Viewport del navegador» separado de «Vista»), divisores arrastrables y ajustables con flechas, barra de estado (canal, espacios, agentes únicos con lease, antigüedad de la memoria).
- Favicon: `on_favicon_urlchange` + `download_image` del propio navegador; se borra al cambiar de origen. Seguridad: SSL status real de la entrada de navegación visible (candado, aviso de certificado/contenido mixto, «No seguro», local, neutro); sin datos para la URL actual solo se muestra la URL.
- Lógica pura con pruebas: `workspace.rs` (escala, letterbox, mosaico, divisores, mixta), `observe.rs`, `favicon_ui.rs`, `settings.rs` (preferencias del workspace), `nautaz-protocol/src/{favicon,security}.rs`, tokens en `nautaz-theme` (contraste).
- Viewport independiente: redimensionar la ventana (1600→1440→1024 px) deja el viewport de los 4 espacios igual (`status`); «100 %» desplaza solo la vista local.
- Sitios reales: developer.mozilla.org/es, rust-lang.org, alisioair.com (también a 390 × 844 con `viewport`), tracewright.stanify.app: favicon, candado, título y estado reales. badssl: `expired` → aviso de certificado; `http.badssl.com` → «No seguro»; `mixed`/`mixed-script` → candado porque Chromium bloquea o actualiza el contenido inseguro (el aviso de contenido mixto solo está cubierto por pruebas unitarias).
- Limitaciones de la fase A: sin inspector/consola/red/actividad (fase B); proporciones de divisores solo en memoria; agentes solo por lease (las conexiones del socket no tienen identidad); orden de espacios = orden del motor (por ID).


## Evidencia (fase B, 2026-11-15, Linux)

Capturas reales (ventana `desktop,recording`, monitor DP-1, sin robar el foco): `docs/screenshots/` (≈1,3 MB).

- Mosaico sin huecos: `workspace::fill_cells` reparte la última fila incompleta en todo el ancho con su propio divisor (3 → 2+1, 5 → 3+2, 7 → 3+3+1); la columna vertical de la distribución Mixta se conserva (`mixed_regions`). Las filas bajan hasta 160 px antes de desplazar el mosaico (`SCROLL_ROW_HEIGHT`, `GRID_MIN`). TDD: 1–8 espacios en tres áreas, mezclas escritorio/móvil, sin solapes ni huecos. Capturas `spec012-three-spaces-no-gap.png`, `spec012-five-spaces.png`, `spec012-mixed-mobile.png`.
- Inspector compartido (§10): acoplado abajo, cerrado por defecto, plegable, cerrable (Ctrl+J), altura ajustable con arrastre o flechas y limitada al 60 % del workspace; sigue al espacio seleccionado y muestra favicon, título e ID corto. Se abre desde el botón de consola de cada panel o desde la barra. Copia los buffers del motor solo con el inspector abierto, como mucho cada 250 ms y solo de la pestaña visible; listas virtualizadas.
  - Consola: buffer F28 del motor (máx. 500, ya redactado), hora local, icono + etiqueta de nivel, mensaje, `origen:línea`, filtro de texto, chips Todos/Errores/Avisos con recuentos reales, copiar visibles o un registro, vaciar la vista local (no toca el motor ni otros espacios), autoscroll solo al final e «Ir al último registro». Indica que la captura es desde la creación del espacio y cuántos mensajes se descartaron. CEF entrega `console.log` como `info`. Capturas `spec012-inspector-console.png`, `spec012-dark-en-console.png`, `spec012-real-sites-console.png`.
  - Red: buffer F26 (máx. 2000, URLs redactadas): hora, método, estado, tipo, URL, tamaño, tiempo; fallos (error de red o 4xx/5xx) en rojo con icono; «Solo fallidas»; aviso de que son datos de CEF, no DevTools (sin cuerpos; redirecciones y XHR sin completar pueden faltar). Capturas `spec012-inspector-network.png`, `spec012-real-sites-network.png`.
  - Actividad: comandos que la ventana atendió para ese espacio (socket, stdin o acciones de la persona) con método, resultado, código y duración, nunca parámetros; navegaciones con hora observada por la ventana (el motor no les pone hora); diálogos, popups, descargas, selector de archivos y consentimiento con la hora del motor. Captura `spec012-inspector-activity.png`.
  - Detalles: ID, título, URL, estado, seguridad, viewport frente a vista local, memoria con su alcance, lease, emulación, políticas, grabación, navegación y perfil. Capturas `spec012-inspector-details.png`, `spec012-real-sites-dark-details.png`.
- Preferencias (§14): `desktop.json` guarda inspector (abierto, altura, pestaña, nivel, «solo fallidas») y proporciones de divisores (`splits`, máx. 32 formas), omitidos mientras son los de por defecto; los ficheros anteriores cargan con el inspector cerrado; valores erróneos se descartan campo a campo (TDD). Restaurados tras reiniciar (E2E).
- Accesibilidad y localización: ES/EN completos (`match` exhaustivo), nombres accesibles en botones de icono, paneles y filas, foco de 2 px con separación de 2 px en paneles, botones, filas y divisores, divisores del inspector y del mosaico con flechas, atajos documentados en tooltips y en preferencias (Ctrl+J, Ctrl+B, Ctrl+Shift+F, Esc, Ctrl+1–4, Alt+↑/↓; ignorados mientras se escribe; el teclado nunca llega a las páginas), movimiento reducido (`NAUTAZ_REDUCED_MOTION` o `enable-animations` de GNOME), contraste WCAG de foco, selección, filas, niveles y deshabilitado en `nautaz-theme`.
- Adaptación (§13): 1, 2, 3 y 4–8 espacios, mixtas 2+1 y 2+2 móviles, ventanas de 1024 × 768, 1280 × 800, 1440 × 900 y 1920 × 1040 con el inspector abierto: los paneles cubren el workspace y este conserva ≥ 40 % (capturas `09`, `10a`, `10`, `11`). Una página responsive mantiene su layout de escritorio al redimensionar paneles y ventana, y cambia a móvil solo con `viewport`.
- Rendimiento (`bench/desktop_render.py`, release, 1 y 4 espacios animados, resultados en `bench/results/2026-11-15-redesign-b/`): sin cambios fuera del ruido. 4 espacios en reposo: CPU del árbol 72,3 % (fase A) frente a 71,6 % (fase B) y 70,6 % con el inspector abierto; `update` p95 8,2 / 6,9 / 7,8 ms; RTT del socket p95 18–23 ms en los tres. Repeticiones alternas A/B con 1 espacio: 60–73 fps y 28–32 % CPU en ambos binarios.
- Pruebas: `cargo test --locked` y `cargo test --locked -p nautaz-desktop` (100) y `-p nautaz-theme` en verde, clippy y fmt limpios. E2E: `examples/e2e_s3_redesign.py --real` 48/0; `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34, `e2e_s3_memory.py --window` 41/0, `e2e_s3_monitor.py` 70/0, `smoke.py --desktop` OK.

### Criterios de aceptación (§17)

| ID | Estado | Evidencia o motivo |
| --- | --- | --- |
| AC-01 | Cumplido | Mismo motor y protocolo; E2E de ventana sin regresiones. |
| AC-02 | Cumplido | Mixta con 390 × 844 junto a 1280 × 800 (`08`, `12`). |
| AC-03 | Cumplido | Fila de identidad, URL, pie `RAM · W × H · Vista N %` y Detalles. |
| AC-04 | Cumplido | E2E: viewports y layout responsive iguales tras redimensionar paneles, inspector y ventana. |
| AC-05 | Cumplido | «Ajustar» es local; el viewport solo cambia con `viewport` (E2E: la página pasa a móvil). |
| AC-06 | Cumplido | `e2e_s3_layout.py` 34/34; proporciones intactas al enfocar y volver. |
| AC-07 | Cumplido | El botón de consola selecciona y abre el inspector con la identidad (mismo camino que `ui.view`); validado manualmente por el usuario con el ratón real (2026-11-15). |
| AC-08 | Cumplido | Copias por espacio sin suscripciones; E2E: recuentos iguales al buffer del motor, sin mezcla, vaciado local aislado. |
| AC-09 | Cumplido | Solo buffers del motor y comandos atendidos; hora de navegación marcada como observada. |
| AC-10 | Cumplido | Memoria de spec 011 con alcance (fase A). |
| AC-11 | Cumplido | La ventana no reenvía entrada; los atajos se consumen localmente. |
| AC-12 | Cumplido | Tokens de marca, pruebas WCAG; las páginas conservan su color. |
| AC-13 | Cumplido | 1024, 1280, 1440 y 1920 sin chrome cortado ni scroll global. |
| AC-14 | Cumplido | Tab, flechas en divisores, atajos y foco visible; validado manualmente por el usuario con teclado real (2026-11-15). |
| AC-15 | Cumplido | Tema, idioma y preferencias nuevas restauradas tras reiniciar (E2E, TDD). |
| AC-16 | Cumplido | Estados vacío, error, sin canal y memoria no disponible (fase A); inspector sin selección o sin datos con texto explícito. |
| AC-17 | Cumplido | Los cambios están solo en `nautaz-desktop`/`nautaz-theme`; socket/MCP E2E en verde. |
| AC-18 | Cumplido | E2E: mismos espacios y `navigationId` tras tema, redimensionado, enfoque e inspector. |

Prueba manual del usuario (2026-11-15, build release `desktop,recording`, 5 espacios reales + página de errores): botón de consola por panel, filtros, Tab, atajos, flechas en divisores y foco visible — todo correcto.
