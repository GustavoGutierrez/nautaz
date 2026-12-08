# 043 — QA responsive, Canopy y accesibilidad por viewport

> **Estado:** in-progress — 2026-12-08 — 043-B núcleo (auditoría y comparación) en ejecución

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
