# 054 — Agent Activity Glow: actividad del agente sobre cada espacio

> **Estado:** done — 2026-12-11 — G01–G15 implementadas y verificadas en la ventana (Linux X11, monitor
> DP-0). Fuera: verificación en Wayland y con una persona usando la ventana.

## Problema

Cuando un agente controla un espacio, la persona solo lo ve por el distintivo «quién actúa» de la
cabecera del panel (042-B) y por el cursor del agente. Con varios espacios en el mosaico, o con un
panel enfocado, no hay una señal periférica y continua de **en qué espacio está trabajando el agente
ahora** y de cuándo lo suelta.

## Objetivo

Un efecto animado, **por espacio**, que indica que un agente está controlando ese navegador: un halo
luminoso perimetral que fluye orgánicamente por los cuatro bordes de la página, se expande y contrae
hacia el interior con gradientes difuminados y respira, sobre una matriz geométricamente estable de
micropuntos semitransparentes cuya luminosidad sigue al halo. Apariencia tecnológica y sobria,
coherente con Nautaz.

El efecto pertenece a **cada espacio** (cada panel de navegador embebido), nunca a la ventana entera:
se recorta al área de la página de ese espacio, toma su tamaño en el mosaico, en la distribución
mixta, con el panel enfocado/maximizado y en la vista 1:1, y solo aparece en los espacios que un agente
controla; el resto sigue sin efecto. Nunca se dibuja sobre el marco de Nautaz (cabecera, lista lateral,
barra de herramientas, inspector, barra de estado ni la cabecera/URL/pie del propio panel).

## Alcance / no alcance

Dentro:

- Señal «agente al mando» por espacio, decidida en un modelo puro (TDD).
- Capa de composición propia de la ventana (wgpu), encima de la textura de la página y debajo del
  cursor del agente, recortada al área visible de la página del espacio.
- Configuración centralizada `agent_activity_glow` (tokens de marca por defecto en `nautaz-theme`),
  editable en caliente desde «Ajustes», desde el archivo `desktop.json` y desde el gancho `ui.glow`.
- Movimiento reducido del sistema, transiciones de entrada y salida, desactivación desde preferencias.

Fuera:

- Cualquier cambio en la página: no se inyecta DOM, CSS ni JS, ni se toca el búfer OSR de CEF.
- `serve`/`--service`/headless: no hay ventana, no hay efecto.
- Atribuir lecturas puras (`snapshot`, `screenshot`, `text`…) como «control»: solo las mutaciones
  cuentan (ver G02).

## Excepción de marca (justificada)

El manual de marca pide superficies planas y sin brillos, y no teñir las páginas. El efecto es un
**indicador de estado** pedido expresamente por el usuario, no una superficie decorativa: es temporal
(solo mientras un agente actúa), solo existe en la ventana (nunca en capturas, grabaciones ni
evidencias) y nunca es el único portador del estado: el distintivo «quién actúa» de la cabecera sigue
nombrando al agente con su marca y texto. Los colores por defecto son de la paleta de marca (Canal,
#91CFD7, Abisal, Bruma, Sal).

## Requisitos

- **G01 — Por espacio.** El efecto se dibuja por espacio, recortado al rectángulo visible de su página
  (`letterbox` ∩ superficie en «Ajustar»; el área visible del desplazamiento en 1:1), en cualquier
  distribución y con el panel enfocado. Nunca fuera de ese rectángulo.
- **G02 — Señal «agente al mando».** Un espacio está controlado por un agente cuando (a) una mutación
  de una conexión etiquetada se está ejecutando sobre él (`connections.inFlight`, 042-B), o (b) su
  último actor (`ConnectionRegistry::actor`, solo mutaciones) es un cliente distinto de `user` (la
  persona en la ventana) y de `group` (sincronización propia de un grupo) y actuó hace menos de
  `AGENT_HOLD_MS` = 8 s. Se apaga cuando la persona toma el «Control manual» del espacio, cuando actúa
  ella desde la ventana (el actor pasa a `user`), cuando la conexión se pausa o revoca, o cuando el
  agente deja de actuar 8 s. Un CLI o stdin sin etiqueta cuenta como cliente (no es la persona).
- **G03 — Transiciones.** Entrada y salida suaves (`fade_in_ms`, `fade_out_ms`, curva *smoothstep*);
  un espacio que deja de estar controlado se funde, no desaparece de golpe.
- **G04 — Animación.** Halo que recorre el perímetro (dos ondas en sentidos opuestos a velocidades no
  relacionadas más ruido de baja frecuencia cerrado sobre el perímetro), respiración que modula
  intensidad y extensión (ciclo `breathing_duration_ms` con un segundo ciclo inconmensurable),
  determinista para un instante dado. `organic_motion:false` = una sola onda regular a velocidad
  constante y respiración sinusoidal.
- **G05 — Micropuntos.** Rejilla fija anclada a la esquina de la página (`size`, `spacing`, `opacity`),
  con una variación estática por punto y cada punto centrado en un píxel entero (redondo aunque la
  esquina de la página caiga en medio píxel); cubren toda la página a `opacity` × 0,6 y su luminosidad
  sube bajo el halo hasta `opacity`. Nunca se animan de posición.
- **G06 — Movimiento reducido.** Con `respect_reduced_motion` y el sistema pidiendo reducir movimiento
  (`NAUTAZ_REDUCED_MOTION`, o GNOME `org.gnome.desktop.interface enable-animations`), el halo queda
  quieto: solo las transiciones de entrada y salida.
- **G07 — Fuera de capturas.** El efecto no está en el búfer OSR: `screenshot`, `record`, los
  fotogramas de evidencia y `expect` visual son idénticos con y sin efecto.
- **G08 — Sin interferencias.** Solo pinta (callback de wgpu), sin widget: no toma el puntero, el
  teclado ni el foco; no cambia la navegación ni la página.
- **G09 — Coste.** Desactivado, o sin espacios controlados, no se calcula nada por fotograma (solo una
  comprobación del archivo de preferencias por segundo) y no pide repintados propios. Activo, va en el
  repintado que la ventana ya hace a ≥ 60 Hz para bombear CEF (spec 010): un triángulo por espacio en
  la GPU. Medido con `NAUTAZ_PERF=1` (`glowMs`, `glowFrames`).
- **G10 — Configuración centralizada.** Objeto `agent_activity_glow` (claves `snake_case`, como lo
  edita la persona) con tokens de marca por defecto (`nautaz_theme::AGENT_GLOW`). Ningún color en el
  algoritmo ni en el *shader*: llegan como *uniforms* desde la configuración (prueba
  `s054_shader_holds_no_color_of_its_own`).
- **G11 — Validación.** Rangos y colores `#RRGGBB`/`#RGB`; un valor inválido vuelve a su valor por
  defecto con un aviso (stderr y `ui.glow.warnings`), nunca impide abrir la ventana.
- **G12 — En caliente.** Todos los cambios se aplican sin recompilar ni reiniciar: «Ajustes › Actividad
  del agente» (todas las claves), editar `desktop.json` (se relee el objeto al cambiar el archivo, en
  ≤ 1 s) y el gancho stdin `ui.glow`.
- **G13 — Preferencias.** Sección «Actividad del agente» / «Agent activity» en «Ajustes» (grupo de
  Agentes), con interruptor general, interruptores por componente, deslizadores y campos de color,
  «Restablecer valores» y la ruta del archivo. Textos ES/EN.
- **G15 — Contraste según la página.** Con `dot_matrix.adaptive_contrast`, la ventana mide la luma
  perceptiva media (pesos Rec. 709 sobre los canales con gamma, 0–1) del fotograma OSR de cada espacio
  que brilla, con una rejilla dispersa de ≤ 48×32 muestras, como mucho cada 300 ms y solo mientras
  brilla (sin efecto activo no se mide nada). Por encima de `dot_matrix.light_threshold` (0,6 por
  defecto, con una banda de histéresis de ±0,05 para que una página cercana al umbral no parpadee) la
  página cuenta como clara: los micropuntos usan `colors.dots_on_light` (Canal por defecto; Bruma no se
  ve sobre blanco) y las crestas del halo usan `primary` en lugar de `highlight` (Sal es invisible sobre
  blanco). El cuerpo y el borde del halo no cambian. `ui.glow`/`ui.view` informan `pageLuma` y
  `pageLight` por panel. Medida global de la página, no por zonas: una página clara con una cabecera
  oscura cuenta como clara.
- **G14 — Gancho de pruebas.** `ui.glow` (stdin, solo ventana): `{}` informa; `{set:{…}}` parche
  parcial; `{reset:true}`; `{force:{space,on}}`; `{reducedMotion:true|false|null}`. `ui.view` informa
  `glow` por panel (`controlled`, `level`, `drawn`, `rect`).

## Configuración

Esquema y valores por defecto (unidades: px lógicos, opacidad e intensidad 0–1, duraciones en ms):

```json
{
  "agent_activity_glow": {
    "enabled": true,
    "colors": { "primary": "#236F7A", "secondary": "#91CFD7", "ambient": "#103E48", "dots": "#E7EEF0", "dots_on_light": "#236F7A", "highlight": "#F6F8F7" },
    "glow": { "enabled": true, "intensity": 0.75, "blur_radius": 40, "spread": 100 },
    "dot_matrix": { "enabled": true, "size": 1.2, "spacing": 6, "opacity": 0.35, "adaptive_contrast": true, "light_threshold": 0.6 },
    "animation": { "flow_duration_ms": 6000, "breathing_duration_ms": 3000, "fade_in_ms": 500, "fade_out_ms": 700, "organic_motion": true },
    "respect_reduced_motion": true
  }
}
```

Rangos: `intensity` 0–1, `blur_radius` 0–200, `spread` 0–400, `size` 0,5–8, `spacing` 2–64 (y
≥ 1,5 × `size`), `opacity` 0–1, `flow_duration_ms` 500–60 000, `breathing_duration_ms` 500–30 000,
`fade_in_ms`/`fade_out_ms` 0–10 000, `light_threshold` 0–1.

> **Nota (2026-12-11, 0.10.0):** valores por defecto más visibles tras la prueba del usuario:
> `glow` `intensity` 1, `blur_radius` 48, `spread` 160; `dot_matrix` `size` 1,4, `opacity` 0,4 y la
> clave nueva `opacity_on_light` 0,4 (0–1; opacidad de los puntos sobre una página clara con
> `adaptive_contrast`, fila propia en «Ajustes»); `dots_on_light` sigue en Canal. Sobre una página
> clara los puntos ya no se aclaran hacia el brillo bajo el halo.

Dónde se edita:

1. **«Ajustes › Actividad del agente»** en la ventana.
2. **`desktop.json`**: `$NAUTAZ_CONFIG_DIR/desktop.json`, si no `$XDG_CONFIG_HOME/nautaz/desktop.json`,
   si no `~/.config/nautaz/desktop.json`. El objeto se omite mientras es el de por defecto; basta con
   pegar el esquema (o una parte) y guardar: la ventana lo relee en ≤ 1 s.
3. **`ui.glow`** por stdin (pruebas y demos).
4. Los colores por defecto viven en `crates/nautaz-theme/src/theme.rs` (`AGENT_GLOW`).

## Diseño

- `crates/nautaz-theme/src/theme.rs`: `AgentGlowTokens`/`AGENT_GLOW` (incluye `dots_on_light` = Canal).
- `crates/nautaz-desktop/src/agent_glow_model.rs` (puro, TDD): `GlowConfig` (parseo tolerante,
  parche, JSON), `agent_in_control`, `Fade`, `motion`, `glow_frame` (32 puntos de control de alcance y
  brillo a lo largo del perímetro), `uniform` (el bloque exacto que recibe el *shader*; sobre página
  clara cambia los colores de puntos y crestas), `page_luma`/`page_is_light` (G15).
- `crates/nautaz-desktop/src/agent_glow.wgsl`: *shader* sin colores propios; muestrea las curvas,
  combina los cuatro bordes en modo *screen*, cola gaussiana (`spread`) + borde brillante (`blur_radius`),
  micropuntos con cobertura antialias; salida premultiplicada con la misma mezcla que egui.
- `crates/nautaz-desktop/src/agent_glow.rs`: tubería wgpu instalada una vez en los recursos de
  `egui_wgpu` (con *error scope*: si el *shader* o la tubería fallan, el efecto queda desactivado con
  el motivo, sin pánico), un `Callback` por espacio con su *slot* de *uniform* dinámico, `glow_begin`
  (señal y transiciones por fotograma), `paint_glow` (en `panel.rs`, tras la textura y antes del cursor
  del agente), `ui.glow` y el informe.
- `crates/nautaz-desktop/src/agent_glow_ui.rs`: sección de «Ajustes».
- `settings.rs`: campo `agent_glow`, `Prefs::set_agent_glow`, `Prefs::reload_agent_glow` (fecha y
  tamaño del archivo; las escrituras propias no cuentan como edición).

## TDD

- `agent_glow_model.rs`: esquema por defecto = tokens, ida y vuelta de todas las claves, valores malos
  uno a uno con aviso, secciones no objeto, puntos que se tocan, parche parcial, señal (8 s, en curso,
  manual, pausa, `user`/`group`), transición, movimiento reducido, determinismo, recorrido del
  perímetro en `flow_duration_ms`, respiración, bloque *uniform*, sin trabajo cuando nada se dibuja,
  luma de un fotograma (blanco, oscuro, mitad y mitad, sin fotograma), histéresis del umbral, cambio
  de colores sobre página clara y su desactivación.
- `agent_glow.rs`: el *shader* se parsea y valida con naga y su bloque mide lo que escribe el modelo;
  el *shader* no contiene colores.
- `settings.rs`: ida y vuelta por el archivo, omitido por defecto, edición externa recogida y escritura
  propia ignorada.
- `settings_nav.rs`: sección nueva, búsqueda.

## Evidencia

Linux X11, `DISPLAY=:1`, ventana en el monitor DP-0 (1440×900; `--monitor DP-0` / `NAUTAZ_MONITOR=DP-0`),
binario `debug` con `--features desktop,recording`, 2026-12-11.

- `cargo test --locked`: 1174 pruebas (106 raíz + 2 arquitectura + 3 contrato + 49 import + 176
  interfaces + 631 protocolo + 159 runtime + 13 theme + 35 update) y `cargo test --locked -p
  nautaz-desktop`: 258. `cargo clippy --locked -p nautaz -p nautaz-desktop -p nautaz-theme --features
  desktop,recording --all-targets -- -D warnings` limpio; `cargo fmt --check` limpio.
- `examples/e2e_s3_agent_glow.py --monitor DP-0 --shots DIR`: **33/0**. Renderizador wgpu; esquema por
  defecto; brilla el espacio que el agente cambia (nivel 1 tras la entrada), se suelta ~8 s después con
  fundido y luego no dibuja nada; sin agente `framesDrawn` no cambia (G09); solo brilla el espacio
  tocado; el rectángulo queda dentro de su panel, bajo título/URL y sobre el pie; píxeles de la ventana
  con y sin efecto: cambia la página controlada, la otra página y las filas del panel quedan intactas
  y el borde cambia mucho más que el centro; `screenshot` idéntico píxel a píxel con el efecto activo
  y apagado, y un fotograma de `record` igual salvo ruido del códec (G07); «Control manual» lo apaga
  al instante; enfocado, el efecto es el área de la página a la escala del panel (con *letterbox*),
  más grande que en el mosaico, y el otro espacio no dibuja; G15: una página blanca mide luma > 0,8 y
  cuenta como clara, una oscura < 0,3 y no; un espacio que no brilla no se mide; sobre blanco, los
  puntos oscuros se ven en una zona limpia; `ui.glow set` se aplica y se guarda, valores inválidos
  vuelven al defecto con aviso, movimiento lineal y quieto, edición del archivo recogida, desactivado
  no dibuja; sección de «Ajustes».
- Capturas revisadas: mosaico y enfocado en tema oscuro y claro, página oscura (puntos claros y halo
  Canal/#91CFD7, como la referencia del usuario) y página blanca (puntos Canal sutiles, crestas Canal),
  «Ajustes» ES oscuro y EN claro. El texto cerca de los bordes sigue legible.
- Coste (`--perf`, `NAUTAZ_PERF=1`, dos espacios, cuatro corridas): apagado `glowMs` p50 0,02–0,03 ms y
  `glowFrames` 0; activo en dos espacios `glowMs` p50 0,04–0,11 ms, p95 ≤ 0,2 ms por fotograma
  (incluye la medida de luma cada 300 ms); `updateMs`, fps (45–52) y CPU sin diferencia apreciable
  entre apagado y activo (variación entre corridas mayor que la diferencia).
- Regresiones en DP-0: `e2e_s3_layout.py` 34/34, `e2e_s3_supervision_ui.py` 35/0,
  `e2e_s3_redesign.py --monitor DP-0` 74/0. La prueba «un clic fuera cierra Ajustes» de
  `e2e_s3_redesign.py` hacía clic en la esquina inferior izquierda del área de trabajo, que en la
  ventana de DP-0 (1224×765, inspector abierto: área de 247 px de alto) cae dentro del modal; ahora
  elige un punto del área de trabajo fuera del modal.

Huecos conocidos:

- Sin GPU wgpu (fallo al crear la tubería) el efecto queda desactivado con el motivo; no hay
  alternativa por CPU.
- Solo las mutaciones encienden el efecto: un agente que solo lee (`snapshot`, `screenshot`, `text`)
  no lo enciende.
- La luma es la media de toda la página, no por zonas.
- Wayland y la revisión con una persona usando la ventana quedan sin verificar.
