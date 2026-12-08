# 043 — QA responsive, Canopy y accesibilidad por viewport

> **Estado:** in-progress — 2026-12-08 — 043-B núcleo (auditoría y comparación) en ejecución; 043-A R01–R02 (grupos, preajustes, scroll y URL sincronizados, UI de escritorio) implementado sin MCP

## Objetivo y alcance

Abrir una misma app de prueba en varios tamaños, comparar su presentación y obtener hallazgos accionables desde Canopy y el inspector. El mismo flujo debe permitir sincronizar los espacios elegidos, ejecutar auditorías por viewport y convertir un defecto de estilo o alineación en una comprobación que el agente pueda repetir.

Incluye comparación local de Chromium, escritorio y headless, accesibilidad automatizada parcial y simulación de señales que el motor ya permita. La constancia de conformidad WCAG completa exige revisión manual. La comparación entre motores vive en la 047.

## Requisitos y aceptación

| ID | Requisito | Criterio verificable |
|---|---|---|
| R01 | Presets editables móvil, tableta y escritorio con vista previa de ancho, alto, DPR y touch. Grupos de revisión de dos a cuatro espacios en P0. | Crear tres espacios en un clic y reproducir sus dimensiones tras guardar el preset. Si no hay cupo por el límite del daemon, la UI ofrece un grupo menor o una explicación antes de crear alguno. |
| R02 | Sincronizar scroll vertical opt-in. Navegación por URL y scroll independientes en Preferencias del grupo. | La guía visual permanece alineada cuando el ancla está presente. Con alturas distintas se aplica el fallback. Una entrada en un destino no rebota al origen. Desactivar sincronización restaura el control independiente. |
| R03 | Comparación Canopy lado a lado. Reusar puntero por localizador, medidas, estilos, estados CSS, fuentes y color real. | Consultar alineación y CSS de un componente en dos viewports y mostrar el valor de cada uno. Cuando el elemento no existe o coincide varias veces, registrar el estado y dar acceso a las coincidencias. |
| R04 | Auditoría automatizada por espacio y viewport. Entregar reglas básicas locales y ampliar con motor de auditoría tras revisión de licencia y empaquetado. | Mostrar nombre accesible ausente, alt ausente cuando corresponda, problemas de labels, overflow y contraste calculable. Cada resultado indica regla, ubicación, motivo y cobertura. Un caso no calculable aparece como revisión manual. |
| R05 | Simulación útil para revisión: esquema de color, movimiento reducido y, si CEF confirma soporte, señales adicionales mediante el puente de emulación. | Verificar en fixture por media queries y cambios observables. La UI indica si solo cambia una preferencia del sitio. Cada simulación se puede retirar sin alterar los perfiles del espacio. |
| R06 | Exportar un hallazgo estructurado que puede convertirse en aserción o paso de QA. | Desde una fila del inspector se puede abrir la evidencia y proponer una aserción de estilo/alineación o un paso de auditoría tipado. Un defecto deliberado falla antes de corregirlo y pasa después. |

## Decisiones técnicas

**Grupos.** `nautaz-protocol` valida composición, límites y presets. El runtime mantiene miembros, espacio conductor y generación por grupo. Se crean contextos independientes. Sincronizar una URL repite una navegación permitida dentro del grupo. Las operaciones que modifican una página, como introducir texto o enviar un formulario, se realizan sobre su espacio. Se respetan los leases en todos los destinos y se informa de éxitos y fallos por separado.

**Scroll.** Medir posición del documento o del contenedor admitido. Preferir ancla lógica única con su desplazamiento relativo al viewport. Si falta, utilizar la fracción `scrollTop / max(1, scrollHeight - clientHeight)`, acotada a [0, 1], y multiplicar por el recorrido del destino. Aplicar solo el evento más reciente por frame, marcar su procedencia y desechar eventos si la generación de navegación cambió. Primera entrega: documento superior. Contenedores SPA, scroll horizontal y eventos táctiles se añaden tras medir los casos frecuentes. Evitar que la disponibilidad del grupo implique sincronizar pestañas de otras sesiones.

**Auditoría.** Reusar AX, DOM y color/contraste Canopy. Reportar `pass`, `fail`, `review` o `unsupported`. Para contraste usar luminancia lineal sRGB y `(L_claro + 0.05) / (L_oscuro + 0.05)`; registrar umbrales 4,5:1 y 3:1 para texto grande según la regla cubierta. Fondos complejos, gradientes, transparencias no resueltas, contenido dinámico y frames inaccesibles se reportan como revisión o cobertura parcial. Evaluar axe-core como fase posterior con versión fijada, licencia revisada y riesgo de doble contabilización resuelto. Si se integra, ejecutar el código controlado por Nautaz mediante el motor, manteniendo el bloqueo del `evaluate` arbitrario para agentes. Publicar un inventario breve de reglas y cobertura de frames.

**Modelo de hallazgo.** Proponer `findingId`, `ruleId`, `spaceId`, viewport, estado, severidad, localizador estable, resumen, observado, esperado, unidades, tolerancia y referencia de artefacto. El fingerprint usa regla, localizador canónico y perfil de viewport. Una ref efímera acompaña la navegación actual, pero el caso persistente usa rol/nombre o un selector verificable y mantiene el contexto de frame cuando sea necesario. Definir el modelo en protocolo y usarlo en el inspector y la 044. Para comparar alineación: diferencia absoluta en píxeles CSS y tolerancia explícita por proyecto. Para evitar falsos positivos, un selector ausente y una medición fuera de rango son resultados distintos.

## Diseño de 043-A (decisiones)

- **Comando `group`** (66.º del protocolo; acciones `create`, `list`, `status`, `update`, `sync`, `navigate`, `dissolve`, `presets`, `setPreset`, `resetPresets`). Vive en `HostEngine`, no en el motor: el estado es del host y lo comparten `serve`, `--service` y la ventana. Sin `space` ni lease propio; cada orden a un miembro pasa por el camino normal (cuota, motor, registro de actividad).
- **Preajustes:** móvil 390×844 DPR 3 táctil, tableta 820×1180 DPR 2 táctil, escritorio 1440×900 DPR 1. Editables y guardados por usuario en `<config>/viewports.json` (0600, escritura atómica; si falla, se restauran los anteriores); `resetPresets` vuelve a los de fábrica y borra el archivo cuando no queda nada guardado. La ventana y los agentes editan los mismos.
- **Validación (TDD):** 2–4 miembros, viewports repetidos rechazados, nombre ≤ 60 caracteres, URL solo http(s). La capacidad se comprueba antes de crear nada: `SPACE_LIMIT` con `needed`, `free`, `open`, `max`, `fits` y `closeToFit`. Si algo falla a mitad, se cierran los espacios ya creados (`details.groupRolledBack`).
- **Conductor y generación:** el primer miembro conduce; al cerrarlo asciende el siguiente (en orden circular) y con menos de dos miembros el grupo se disuelve. Cada cambio de sync, de miembros o de conductor sube la generación del grupo; las muestras y seguimientos de una generación anterior se descartan.
- **Scroll (opt-in):** sondeo cada 100 ms en `tick`; una sola fuente por sondeo (el conductor si varios se movieron). Ancla = el elemento con `id` único y no generado más cercano al borde superior, con su desplazamiento; si el destino no la tiene, fracción `scrollTop / max(1, scrollHeight − clientHeight)`. El objetivo se calcula en Rust (`scroll_target_top`) y el destino aplica `scrollTo` instantáneo tras volver a comprobar `navigationId`. Ecos con tolerancia de 2 px: sin rebote. Solo el documento superior y el eje vertical.
- **Leases:** un miembro con lease de otro no se mueve por el scroll (`skippedLeased`); `group navigate` acepta un token por miembro (`leases`) y devuelve el resultado de cada uno (`succeeded`/`failed`).
- **URL (opt-in):** una navegación http(s) de un miembro se repite en los demás (fuente `group` en la actividad), con 5 s de silencio por miembro tras la navegación inducida (se libera si falla); los miembros que ya están en esa URL no se tocan.
- **Ventana:** «Grupo responsive» crea los tres preajustes en un clic (deshabilitado con el motivo si no caben); los miembros van juntos en el mosaico en orden de miembro (con grupos, «Automática» usa el mosaico; «Mixta» sigue disponible) con etiqueta y marca de conductor (relleno + texto, no solo color); barra del grupo con scroll, URL (icono enlazado/desenlazado + texto), modo Independiente/Sincronizado y «Desagrupar»; sección «Viewports» de Ajustes. Todas las acciones son `group` con `source:"ui"`.
- **Pendiente de 043-A:** herramienta MCP (otra rama ajusta el catálogo bajo un presupuesto de bytes; aquí no se añade nada), contenedores con scroll propio e iframes en la sincronización, y la vista previa visual del preajuste en Ajustes.

## Evidencia de 043-A

- TDD: 21 pruebas en `nautaz-protocol/src/group.rs`, 8 `spec043_*` en `nautaz-runtime/src/host.rs`, 5 en `nautaz-desktop/src/group_model.rs` y la regla de distribución en `workspace.rs`. `cargo test --locked` y `cargo test --locked -p nautaz-desktop` (162) en verde; clippy y `fmt` como en el CI.
- `examples/e2e_s3_groups043.py` 39/0 headless con CEF real: capacidades, preajustes por defecto, viewport/DPR/touch que ve la página, preajuste guardado que sobrevive al reinicio, `SPACE_LIMIT` sin crear nada, leases por miembro, scroll por ancla (misma sección y desplazamiento) y por fracción, sin rebote, entrada local que no se propaga, URL sincronizada, conductor al cerrar y disolución.
- `examples/e2e_s3_groups_ui.py` 17/0 en `DISPLAY=:1` (binario `desktop,recording`): botón de un clic, mosaico agrupado, barra, sección «Viewports», sin cupo y «Desagrupar». Capturas revisadas en tema claro ES y oscuro EN (mosaico, modo sincronizado y Ajustes).
- Regresiones: `e2e_s3_layout.py` 34/34, `e2e_s3_design_qa.py` 57/0, `e2e_s3_snapshot_ax.py` 119/0/0, `e2e_s2.py --headless` 171/171.

## Diseño de 043-B (decisiones)

Núcleo sin UI de escritorio (la pestaña Accesibilidad y la vista de Canopy del inspector quedan para una entrega posterior).

- **Comando `audit`** (65.º del protocolo): solo lectura, sin lease, no se reejecuta desde la evidencia. Parámetros `space`, `rules`, `scope` (un `Locator`), `limit` (50, ≤200), `includePasses` y `crossOriginFrames`. MCP: `observe` `action:"audit"` (alcance plano como `find`). No hay paso de plan `audit` todavía (043-C).
- **Reglas locales** (`audit_capability()`): `name.interactive` (4.1.2), `img.alt` (1.1.1), `form.label` (1.3.1/3.3.2/4.1.2), `overflow.document` y `overflow.element` (1.4.10), `contrast.text` (1.4.3). Los campos de formulario van por `form.label`, no por `name.interactive`, para no contar dos veces el mismo defecto.
- **Probe DOM** con un subconjunto del cálculo de nombre accesible, no el árbol AX: una sola evaluación, mismo coste que `find`, y funciona con iframes same-origin y shadow abierto. Los iframes cross-origin quedan en `coverage.frames.uncovered` salvo `crossOriginFrames:true`, que ejecuta el probe en cada OOPIF enlazado (contexto `cross-origin:<origen>`).
- **Overflow:** `overflow.element` solo falla cuando el documento desplaza en horizontal; si el desbordamiento está recortado, es `review`. Se informa el elemento más externo, no cada descendiente.
- **Contraste:** luminancia lineal sRGB y `(L1+0.05)/(L2+0.05)`, 4,5:1 o 3:1 en texto grande (≥24 px, o ≥18,66 px con peso ≥700). El fondo se resuelve por la cadena de ancestros del DOM (atraviesa shadow e iframes same-origin); el lienzo es blanco salvo esquema oscuro. Gradientes, imágenes de fondo, opacidad de ancestros, `mix-blend-mode`, filtros y transparencia no resuelta → `review`; color no sRGB → `unsupported`. Texto posicionado sobre otro elemento no se detecta (limitación documentada).
- **Modelo de hallazgo** (`audit.rs`): `findingId` = `ruleId:` + 12 hex del fingerprint (`#n` si dos elementos comparten localizador); fingerprint FNV-1a de 128 bits sobre regla + localizador canónico + perfil de viewport (ancho, alto, DPR, touch). Localizador persistente: rol+nombre si el par es único, si no un selector comprobado (`verified`), más frame y host de shadow; la ref solo acompaña.
- **R03:** acción `canopy compare` (base `space` + `spaces`, 2–4 espacios, `read` `style`|`align`, sin refs). Estados por espacio `ok`/`notFound`/`ambiguous`/`error`; `differences` y `same` por campo.
- **R06:** `canopy align` con `tolerance` devuelve `finding` (regla `align.<eje>.<modo>`, peor |Δ| en px CSS) y `proposedCheck` cuando ambos lados son persistentes; `assert:true` falla con `EXPECT_FAILED` (`reason:"misaligned"`) y un elemento ausente sigue siendo `NO_MATCH`. La fixture defectuosa falla antes de corregir y pasa después (`e2e_s3_audit043.py`).
- **Pendiente de 043-B:** UI (pestaña Accesibilidad, comparación en la vista de Canopy, abrir evidencia desde una fila) y la segunda corrida estable con capturas ES/EN.

## Implementación por entregas

- **043-A · P0.** R01–R02. Ampliar `nautaz-desktop/src/workspace.rs`, ajustes, emulación y runtime; validar la lógica de grupos en headless. TDD de valores extremos, prevención de bucles, cambios de navegación a mitad del scroll y borrado del espacio conductor.
- **043-B · P0.** R03–R04 y un caso inicial de R06 para alineación en píxeles CSS. Extender la vista de Canopy y el inspector con pestaña Accesibilidad. Fixtures de CSS media queries, foco, forma accesible e inaccesible, iframe y contraste no resoluble. TDD de razón de contraste y clasificación por cobertura. Validar captura/medidas con CEF real.
- **043-C · P1.** R05 y ampliación de R06 a estilos y auditorías. Promover el hallazgo a `expect` o plan tipado tras una prueba sobre un sitio propio. Documentar los comandos existentes antes de ampliar el catálogo MCP. La salida estructurada permite que la 044 exporte resultados aunque el editor de la 046 todavía no exista.

**Evidencia de cierre.** Una misma página deliberadamente defectuosa en tres viewports, capturas de UI ES/EN, resultados por pane y un informe de una segunda corrida estable. Comparar la tasa de falsos positivos del conjunto de reglas sobre una fixture válida. Mantener las regresiones de `e2e_s3_layout.py`, `e2e_s3_design_qa.py` y `e2e_s3_snapshot_ax.py`.

Fuentes: [Spec 041 de Nautaz](https://github.com/GustavoGutierrez/nautaz/blob/v0.6.1/specs/041-qa-de-diseno.md) · [WCAG, contraste mínimo](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) · [Documentación axe-core](https://www.deque.com/axe/core-documentation/).
