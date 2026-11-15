# 014 — Inspector SEO y Rendimiento, actividad legible por agentes y nuevas preferencias

> **Estado:** done — 2026-11-15 — pestañas SEO y Rendimiento (umbrales web.dev con TDD, CrUX con botón), comando `activity` en el host para todos los modos (+ MCP), panel de preferencias nuevo; 339 tests + 101 `nautaz-desktop`, `e2e_s3_activity.py` 29/0 headless y 31/0 ventana, `e2e_s3_redesign.py --real` 83/0, `e2e_s2.py --headless` 171/171, regresiones de ventana en verde, bench sin cambios; [capturas](../../docs/rediseno-capturas/).

## Problema y resultado esperado

El inspector de la ventana (spec 012) muestra Consola, Red, Actividad y Detalles. Faltan dos vistas que un agente o una persona usan a diario para diagnosticar una página —SEO y Core Web Vitals— aunque el motor ya tiene los datos (`meta`, `metrics`, `crux`). La pestaña Actividad solo existe dentro de la ventana (`nautaz-desktop/src/activity.rs`): un agente en `serve` o headless no puede leer qué comandos se atendieron ni qué eventos ocurrieron. El menú de preferencias de la cabecera es una lista plana poco cuidada.

Resultado: dos pestañas nuevas alimentadas por comandos existentes, un comando `activity` en el protocolo con el registro movido al host (mismo dato en ventana, `serve` y headless) y un panel de preferencias moderno con el mismo comportamiento y persistencia.

## Alcance

1. Pestaña **SEO** (datos de `meta`).
2. Pestaña **Rendimiento** (datos de `metrics`, F33; CrUX opcional, F34).
3. **Actividad legible por agentes**: registro en `HostEngine` (`nautaz-runtime`), comando `activity`, MCP `inspect activity`; la pestaña Actividad lee la misma fuente.
4. **Panel de preferencias** anclado al botón de engranaje.

## Fuera de alcance

- Auditorías SEO externas, `robots.txt` (el motor nunca lo descarga) o reglas de buscadores: las incidencias son las heurísticas de `meta`.
- Métricas de campo automáticas: CrUX solo con un botón explícito y clave configurada.
- INP sintético: sin interacción real se muestra «No disponible».
- Identidad de cliente por conexión del socket (sigue sin existir; `source` distingue socket/stdin/ui).
- `cancel` en Actividad: lo responde el hilo del listener sin pasar por el motor.

## Dependencias y supuestos

- `meta` (sección SEO, `nautaz-protocol/src/meta.rs`), `metrics` (F33) y `crux` (F34) ya existen y están verificados.
- La redacción de URLs de `status` (B5) y la regla de evidencia F38 (nunca parámetros) son la base de la redacción de `activity`.
- Rendimiento de la ventana según spec 010: sin repintado continuo nuevo; los datos se piden bajo demanda.

## Requisitos funcionales

| ID | Requisito |
| --- | --- |
| R01 | Pestaña SEO: título y longitud, descripción y longitud, canonical, robots/indexabilidad (meta robots + `X-Robots-Tag`), `lang`/hreflang, campos OG/Twitter, bloques JSON-LD con tipo, H1 y esquema de encabezados, imágenes sin `alt`, e incidencias con severidad etiquetadas como heurísticas. |
| R02 | SEO se pide solo con la pestaña visible para el espacio inspeccionado: al abrirla, al cambiar de espacio, con «Actualizar» y una vez por navegación terminada. Nunca por frame. Texto de la página como texto plano. |
| R03 | Pestaña Rendimiento: LCP, CLS, INP, FCP y TTFB con valor y clasificación Bueno / Necesita mejora / Deficiente con los umbrales de web.dev; navegación (DOMContentLoaded, load), heap JS si existe y resumen de recursos. Etiqueta «Laboratorio (esta sesión)». |
| R04 | Una métrica no reportada muestra «No disponible» y el motivo real (`reason` del motor); nunca 0 ni un valor inventado. |
| R05 | Umbrales y clasificación en lógica pura de `nautaz-protocol` con TDD. |
| R06 | Datos de campo (CrUX) solo con un botón, solo si `NAUTAZ_CRUX_API_KEY` está configurada y la URL no es interna (`CRUX_INTERNAL_URL`); nunca automático; etiquetados como campo (28 días, CrUX). Sin bloquear la ventana. |
| R07 | Registro de actividad en el host para todos los modos: comandos atendidos por espacio (método, ok/código, duración, origen `socket`/`stdin`/`ui`, hora) y eventos de navegación, diálogo, popup, descarga, selector de archivos y consentimiento con su hora. Nunca parámetros, texto escrito, mensajes de error ni secretos. |
| R08 | Comando `activity` `{space, limit?, since?, kinds?}`: acotado, redactado, filtrable por tipo, paginable por cursor (`since` = `seq`). MCP `inspect` `activity`. `capabilities.commands` y `capabilities.activity`. |
| R09 | La pestaña Actividad de la ventana lee el registro del host (misma fuente que el comando). |
| R10 | Panel de preferencias: título, secciones Apariencia (tema segmentado con iconos), Idioma (segmentado ES/EN), Ventana (lista de monitores con nombre, resolución, principal y «Donde está el cursor»; nota «se aplica al próximo inicio» y «Mover ahora»), Inspector (preferencias existentes), Atajos (teclas como chips) y pie con versión. |
| R11 | Panel: rejilla de 8 px, radios y colores de los tokens de marca, superficies planas (borde + superficie, sin degradados), estados hover/pulsado/seleccionado/foco, objetivos ≥ 32 px, cierre con Esc o clic fuera, teclado completo, nombres accesibles, ES/EN. Comportamiento y persistencia (`desktop.json`, `ui.settings`) sin cambios. |

## Criterios de aceptación

| ID | Criterio |
| --- | --- |
| AC-01 | La pestaña SEO de un fixture con incidencias muestra el resumen y todas las incidencias de `meta` con su severidad (E2E por `ui.view` + captura). |
| AC-02 | SEO no se vuelve a pedir mientras la pestaña está oculta ni por frame (contador de peticiones en `ui.view`). |
| AC-03 | Rendimiento clasifica con los umbrales de web.dev (TDD) y en un fixture con LCP lento y desplazamiento de layout muestra Deficiente/Necesita mejora (E2E + captura). |
| AC-04 | INP sin interacción aparece «No disponible» con el motivo del motor. |
| AC-05 | Sin `NAUTAZ_CRUX_API_KEY` no hay botón de campo activo; con URL interna se explica el motivo; nunca se pide solo. |
| AC-06 | `activity` devuelve los comandos y eventos de un espacio en headless y en la ventana, con origen correcto, sin parámetros ni secretos (E2E `e2e_s3_activity.py`, incl. MCP). |
| AC-07 | `activity` acota, filtra por `kinds` y pagina con `since`/`nextCursor` (TDD). |
| AC-08 | La pestaña Actividad muestra lo mismo que `activity` (recuento por `ui.view`). |
| AC-09 | Panel de preferencias abre/cierra con clic, Esc y clic fuera, se maneja con teclado y aplica tema, idioma y monitor con la misma persistencia (E2E `ui.view`/`ui.settings` + capturas antes/después claro/oscuro, ES/EN). |
| AC-10 | Sin regresiones: `cargo test`, clippy, fmt, E2E headless y de ventana; rendimiento de la ventana igual (bench antes/después). |

## Casos TDD (deben fallar primero)

- `spec014_vitals_thresholds_*` (`nautaz-protocol/src/vitals.rs`): límites exactos de LCP 2,5/4 s, CLS 0,1/0,25, INP 200/500 ms, FCP 1,8/3 s y TTFB 0,8/1,8 s; valor ausente o no válido → sin clasificación con motivo; lectura de un resultado real de `metrics`.
- `spec014_activity_*` (`nautaz-protocol/src/activity.rs`): límites por espacio con descartes contados, filtro por `kinds`, cursor `since`/`nextCursor`/`more`, últimos `limit` sin `since`, validación de la consulta, eventos sin duplicar entre lecturas, descargas solo al terminar, campos redactados (sin mensajes de diálogo, nombres de archivo elegidos ni texto de consentimiento).
- `spec014_host_*` (`nautaz-runtime/src/host.rs`): el host registra comandos con su origen y no registra `activity`; `space.close` borra el registro; el resultado nunca contiene parámetros.
- Validación del comando (`src/tests.rs`): `activity` es de solo lectura, `space` obligatorio, `limit` 1–500, `kinds` conocidos.

## Evidencia esperada para done

Pruebas unitarias en verde, `cargo build --locked --features cef-engine` y `desktop,recording`, `e2e_s3_activity.py` headless y ventana, `e2e_s2.py --headless`, `smoke.py`, regresiones de ventana, `e2e_s3_redesign.py --real` ampliado, `check_examples.py`, capturas en `docs/rediseno-capturas/` y bench antes/después.

## Riesgos y decisiones

- Los probes `meta`/`metrics` corren en el hilo de la UI (como cualquier comando); se piden solo bajo demanda y se mide su coste.
- Las lecturas del inspector no se registran en Actividad ni en la evidencia F38 (son observación, como la copia de consola/red).
- Los eventos se incorporan al registro tras cada comando del espacio y en cada lectura de `activity`; `seq` es el orden de registro y `atMs` la hora del hecho.

## Evidencia (2026-11-15, Linux)

Capturas reales (ventana `desktop,recording` debug, monitor sin el puntero del usuario, sin robar el foco), cuantizadas a PNG de 8 bits en [`docs/rediseno-capturas/`](../../docs/rediseno-capturas/) (≈1,2 MB):

| Captura | Qué muestra |
| --- | --- |
| `s014-01-seo-fixture.png` | SEO de una página con 12 incidencias (título largo, sin descripción, canonical de otro origen, `noindex`, `X-Robots-Tag`, 2 H1, salto de nivel, JSON-LD inválido, imágenes sin `alt`, sin `lang`/viewport, hreflang sin x-default) |
| `s014-02-rendimiento-fixture.png` | LCP 4,3 s y CLS 0,29 «Deficiente», INP «No disponible · Sin interacción todavía», FCP/TTFB «Bueno» |
| `s014-03-rendimiento-oscuro-en.png`, `s014-04-seo-oscuro-en.png` | Tema oscuro e inglés |
| `s014-05-sitios-reales-seo.png`, `s014-06-sitios-reales-rendimiento.png` | MDN (es) junto a rust-lang.org, alisioair.com (escritorio y 390 × 844) y tracewright: 1 incidencia real (`DESCRIPTION_TOO_LONG`), LCP 1,3 s, CLS 0,04 |
| `s014-07-actividad-host.png` | Actividad leída del host: comandos por socket con duración y navegaciones con la hora del motor |
| `s014-08`/`09-preferencias-antes-*` | Menú anterior (claro ES, oscuro EN) |
| `s014-10`…`13-preferencias-despues-*` | Panel nuevo en claro/oscuro y ES/EN |

### Qué se construyó

1. **SEO** (`crates/nautaz-desktop/src/insights.rs` modelo puro + `insights_ui.rs`): `meta` con las secciones por defecto, ejecutado con `Engine::execute_observe` (validación, probe y borrado de secretos iguales; sin entrada de evidencia F38 ni de actividad: es observación, como la copia de consola/red). Resumen a la izquierda (título y longitud, descripción y longitud, canonical, indexación = robots efectivos de meta + `X-Robots-Tag`, `X-Robots-Tag`, `lang`, hreflang con aviso de x-default, OG/Twitter, bloques JSON-LD con `@type` o «inválido», H1 y esquema de encabezados, imágenes sin `alt`) e incidencias a la derecha, de error a info, con icono + etiqueta + código + mensaje y la nota de que son heurísticas de Nautaz. Texto de la página siempre como texto (galleys elididos, completo en el tooltip).
2. **Rendimiento**: `metrics` (`scope:"all"`, `limit:1`) → tarjetas LCP/CLS/INP (Core Web Vitals) y FCP/TTFB (diagnóstico) con valor, Bueno/Necesita mejora/Deficiente (icono + texto + color de token), umbrales visibles; navegación (DOMContentLoaded, load, tipo), heap JS («no es la memoria del navegador») y resumen del buffer de recursos de CEF. Etiqueta «Laboratorio (esta sesión)». Una métrica sin dato muestra «No disponible» y el motivo del motor (`no interaction` → «Sin interacción todavía»), nunca 0. Clasificación pura en `nautaz-protocol/src/vitals.rs` (`rate`, `vitals_from_metrics`, `vitals_from_crux`). **CrUX**: sección «Datos de campo» con botón «Consultar CrUX (PHONE|DESKTOP según el viewport)» solo si `NAUTAZ_CRUX_API_KEY` existe y `CruxRequest` acepta la URL (las internas muestran por qué no); la consulta va en un hilo (`nautaz_cef::crux_query`, la misma caché de 1 h) y muestra el p75 de 28 días con el periodo; nunca automática.
3. **`activity`**: modelo puro `nautaz-protocol/src/activity.rs` (`ActivityLog`, `ActivityQuery`, `ActivitySource`) y registro en `HostEngine` (`nautaz-runtime/src/host.rs`): `execute_from(command, source)` (el daemon usa `socket`, `service`/stdin `stdin`, la ventana `record_external` con `ui` para sus acciones de layout), `observe_status` del motor sin efectos para recoger eventos tras cada comando del espacio y en cada lectura. Los eventos de navegación llevan `atMs` del motor (campo aditivo de `status.navigationEvents[]`, fijado en el contrato dorado). `capabilities.commands` incluye `activity` y `capabilities.activity` describe tipos, orígenes, límites y cursor. MCP `inspect` `action:"activity"` (`space`, `limit`, `since`, `kinds`). La pestaña Actividad de la ventana lee `HostEngine::activity_entries` (se borró el registro propio `nautaz-desktop/src/activity.rs`). Documentado en `skills/nautaz-browser/references/{commands,mcp}.md` y `SKILL.md` (gate + «Diagnosis Recipe»: `console` → `resources` (fallos) → `activity` → `meta` → `metrics`).
4. **Preferencias** (`crates/nautaz-desktop/src/prefs_ui.rs`): `egui::Area` en primer plano anclada bajo el engranaje (368 px, radio `RADIUS_PANEL`, superficie + borde, sin sombra ni degradados), título con cerrar, secciones con etiqueta pequeña: Apariencia (segmentado Sistema/Claro/Oscuro con iconos), Idioma (Auto/ES/EN), Ventana (filas de 44 px: «Donde está el cursor» y cada monitor con resolución y chip «Principal», marca de selección; nota «Se aplica al próximo inicio» —más el aviso si `--monitor`/`NAUTAZ_MONITOR` lo fijan— y «Mover ahora»), Vista (distribución segmentada e interruptor «Lista de espacios plegada»), Atajos (teclas como chips) y pie con versión (`nautaz_desktop::set_version`, 0.1.3) y descriptor. Segmentos y filas ≥ 32 px con hover/pulsado/seleccionado y foco de 2 px; ←/→ cambian la opción del segmentado enfocado; Esc cierra y devuelve el foco al engranaje; clic fuera cierra; nombres accesibles (radio/checkbox/botón). El cuerpo se desplaza dentro de la ventana. Mismas funciones `set_theme`/`set_locale`/`set_monitor`/`set_workspace` y mismo `desktop.json`; `ui.settings` sin cambios. Cambio de comportamiento pedido: elegir un monitor en la lista ya no mueve la ventana; «Mover ahora» lo hace.

### Criterios de aceptación

| ID | Estado | Evidencia |
| --- | --- | --- |
| AC-01 | Cumplido | `e2e_s3_redesign.py`: los códigos de la pestaña SEO son exactamente los de `meta` (12) con su severidad; resumen correcto (`s014-01`). |
| AC-02 | Cumplido | E2E: sin nuevas lecturas en 2 s visible ni con la pestaña oculta tras recargar; una lectura tras la navegación y otra con «Actualizar». |
| AC-03 | Cumplido | TDD de umbrales (límites exactos); E2E: LCP ≥ 4 s y CLS 0,29 «Deficiente» y el mismo LCP que `metrics` (`s014-02`). |
| AC-04 | Cumplido | INP `value:null`, sin clasificación, motivo `no interaction` («Sin interacción todavía»). |
| AC-05 | Cumplido | Sin clave: texto explicativo, sin botón, estado `idle`; URL interna → `CRUX_INTERNAL_URL` explicado (código). Sin prueba con clave real (no hay clave en este entorno). |
| AC-06 | Cumplido | `e2e_s3_activity.py`: 29/0 headless (`serve` + `--service` para `stdin`) y 31/0 en la ventana (`socket`, `stdin`, `ui`), con MCP; ni contraseña escrita, ni token de URL, ni texto de diálogo, ni nombre de descarga, ni ruta de archivo, ni texto de consentimiento. |
| AC-07 | Cumplido | TDD (`spec014_activity_*`, `spec014_host_*`, validación en `src/tests.rs`) y E2E (`kinds`, `since`/`nextCursor`/`more`, `limit`, errores). |
| AC-08 | Cumplido | E2E ventana: recuento de la pestaña = `activity.total`. |
| AC-09 | Cumplido | E2E con entrada real de egui inyectada por `App::raw_input_hook` (hook `ui.view` `prefs.key`/`prefs.clickAt`/`prefs.keyboard`; el puntero del sistema no se mueve): abierto desde el teclado el foco cae en el primer control, → cambia el tema guardado y ← lo devuelve, Tab mantiene el foco dentro, Esc cierra, un clic fuera cierra y uno dentro no, `ui.settings` idéntico antes/después; capturas antes/después claro/oscuro ES/EN. |
| AC-10 | Cumplido | Ver «Pruebas» y «Rendimiento». |

### Pruebas

- `cargo test --locked`: 339 (103 raíz + 2 arquitectura + 3 contrato + 14 interfaces + 109 protocolo + 65 runtime + 8 theme + 35 update); `cargo test --locked -p nautaz-desktop` 101; `-p nautaz-theme` 8. `cargo clippy --locked --features cef-check,desktop --all-targets` y `cargo fmt` limpios.
- `cargo build --locked --features cef-engine`: `e2e_s2.py --headless` 171/171, `smoke.py` PASS, `e2e_s3_activity.py` 29/0.
- `skills/nautaz-browser/scripts/check_examples.py` (binario sin CEF en otro `--target-dir`): 263 ejemplos, 0 fallos.
- `cargo build --locked --features desktop,recording` (queda en `target/debug`): `e2e_s3_activity.py --window` 31/0, `e2e_s3_redesign.py --real` 83/0 (antes 48; +35 de esta spec: SEO, Rendimiento, preferencias con teclado/clic y sitios reales), `e2e_s3_desktop_socket.py` 47/0, `e2e_s3_layout.py` 34/34, `e2e_s3_memory.py --window` 41/0, `e2e_s3_monitor.py` 70/0, `smoke.py --desktop` PASS.

### Rendimiento de la ventana (spec 010)

`bench/desktop_render.py` en release (`desktop,recording`), mismo equipo y posición, antes (binario de la fase B de 012) y después; JSON en `bench/results/2026-11-15-spec014/`:

| Escenario | CPU árbol reposo | `update` p95 reposo | RTT socket p95 reposo | fps reposo / redimensionado |
| --- | --- | --- | --- | --- |
| 1 espacio animado, antes → después | 31,0 → 29,2 % | 5,95 → 4,90 ms | 15,0 → 15,7 ms | 63 / 78 → 63 / 81 |
| 4 espacios animados, antes → después | 66,6 → 70,3 % | 8,54 → 7,53 ms | 16,4 → 20,0 ms | 69 / 87 → 67 / 83 |

Sin cambios fuera del ruido (la fase B de 012 midió 70,6–72,3 % con 4 espacios). No hay repintado continuo nuevo: las pestañas nuevas no copian nada por frame y el panel de preferencias solo se dibuja abierto. Coste de las lecturas bajo demanda en el hilo de la UI (medido en los E2E, debug): `meta` 3–6 ms; `metrics` ≈ 306 ms, porque el probe F33 espera 300 ms a los `PerformanceObserver` con buffer (independiente del perfil de compilación). Por eso Rendimiento lee al abrirse o al terminar una navegación y repite como mucho dos veces a 5 s (LCP/CLS se asientan después de `load`); luego solo con «Actualizar» o navegación. Registrar actividad añade un `status` sin efectos por comando de espacio (sin cambio medible en el RTT).

### Límites y pendientes

- CrUX en la ventana no se probó con una clave real (no hay clave en este entorno); la ruta es la misma caché y validación que el comando `crux` (F34, E2E con mock).
- Teclado y clic del panel se probaron con eventos inyectados en la entrada de egui (no con el ratón/teclado físicos del usuario); una prueba manual con foco real sigue siendo recomendable.
- Encontrado al probar: `Response::has_focus` de egui exige además el foco de la ventana del sistema, que esta ventana nunca toma sola (spec 013); las flechas del segmentado usan el foco del widget (`Memory::has_focus`) y un filtro de foco para que egui no las use para navegar. El primer frame del panel es el pase de tamaño de egui: los clics fuera solo cuentan con el panel ya dispuesto.
- `e2e_s3_layout.py`, `e2e_s3_memory.py --window`, `e2e_s3_monitor.py` y el bench se ejecutaron con el binario anterior a esos últimos ajustes del panel; después se repitieron `e2e_s3_redesign.py --real` 83/0, `e2e_s3_activity.py` (31/0 ventana, 29/0 headless), `e2e_s3_desktop_socket.py` 47/0 y `smoke.py --desktop`, y `target/release` se recompiló con ellos.
- `activity` no registra `cancel` (lo responde el hilo del listener) ni las lecturas del inspector; `seq` es el orden de registro: un evento recogido más tarde puede tener `seq` mayor que un comando posterior (su `atMs` es la hora real).
- Descargas: solo aparecen al terminar (como en la evidencia F38); la Actividad de la ventana ya no muestra descargas en curso ni el texto de los diálogos (para eso, `status`).
