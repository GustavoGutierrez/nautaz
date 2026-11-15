# Rediseño de escritorio (spec 012): auditoría y correspondencia

Fecha: 2026-11-15. Alcance: fase A de `specs/done/012-rediseno-nautaz.md` (§16 pasos 1–6).
Documentación de trabajo; la spec sigue siendo la fuente de verdad.

## 1. Auditoría (spec §3)

| Área | Situación encontrada |
| --- | --- |
| Interfaz | `src/main.rs` compone motor y UI; con la feature `desktop` llama a `nautaz_desktop::run` (`crates/nautaz-desktop/src/lib.rs`). egui/eframe 0.33 + wgpu, modo inmediato. Antes de la fase A: barra Abisal de 64 px (logo, «Browser», eslogan, RAM total, tema, idioma, monitor), título grande «Espacios de trabajo», mosaico de 1–2 columnas con tarjetas altas en un `ScrollArea`, vista maximizada con tira de chips (`layout_ui.rs`) y pie con el descriptor. |
| Navegadores | `nautaz-cef::Engine` crea/cierra espacios (`space.create`/`space.close`); cada `Surface` (`Arc<Mutex<_>>`) guarda `SpaceState` y el último frame OSR BGRA. La UI solo lee superficies y sube texturas de las visibles (`textures.rs`, spec 010). Ocultar o maximizar no toca el ciclo de vida. |
| Estado | ID estable UUID por espacio; `Phase` (`Created`/`Loading`/`Loaded`/`Failed`/`Crashed`/`Closing`/`Closed`), `url`, `title`, `error`, `recording`, `emulation`, `memory` y lease (`lease_status` → propietario). `LayoutState` compartido motor/UI (`maximize`/`restore`, `fitViewport`). No había selección de espacio. |
| Comunicación | stdin JSONL y socket del daemon (spec 009, una petición por conexión, sin identidad de cliente persistente); comandos de prueba solo de escritorio `ui.layout` y `ui.settings`. No hay CDP expuesto a la UI. |
| Geometría | Viewport real en px CSS (`SpaceState.viewport`, comando `viewport`); el bitmap OSR puede ir a otra densidad (emulación `dpr`). La escala visual se calculaba como `ancho_tile / ancho_viewport`. `fitViewport` (lease) es la única vía del layout que cambia el viewport. |
| Diagnóstico | Memoria por espacio y total de la app (spec 011, con alcance, métrica, antigüedad y «no disponible»). Consola (`ConsoleBuffer`), recursos (`ResourceBuffer`), eventos de navegación/diálogos/popups y evidencia F38 existen por espacio en el motor; la UI no los mostraba. El motor no guardaba favicon ni estado TLS (añadidos en la fase A). |
| Preferencias | `settings.rs`: `desktop.json` v1 atómico (tema sistema/claro/oscuro, idioma sistema/ES/EN, monitor), campos desconocidos preservados. `i18n.rs` con `match` exhaustivo ES/EN. Atajos: Esc (restaurar), doble clic en cabecera (maximizar/restaurar). |
| Calidad | `cargo test --locked`, `cargo test --locked -p nautaz-desktop`, `cargo clippy`, `cargo fmt`; E2E de ventana `e2e_s3_layout.py`, `e2e_s3_desktop_socket.py`, `e2e_s3_memory.py --window`, `e2e_s3_monitor.py`, `smoke.py --desktop`; rendimiento `bench/desktop_render.py`. |

## 2. Correspondencia actual → propuesto

| Propuesto (spec) | Antes | Fase A |
| --- | --- | --- |
| Cabecera global (§6.1) | Barra Abisal 64 px con eslogan | Barra Abisal 44 px: logo, «Nautaz», migas (Espacios de trabajo / Vista general o Enfoque), indicador «Solo observación», canal de control real (socket/stdin) y botón de preferencias. Eslogan eliminado. |
| Tema, idioma, monitor | Controles sueltos en la barra | Menú compacto de preferencias (mismas funciones y persistencia; tema forzado por `NAUTAZ_THEME` sigue bloqueado). |
| Navegación lateral (§6.2) | No existía | Lista plegable y redimensionable (176–320 px): estado, título, agente (propietario de lease) o dominio; filtro cuando hay más de 3 espacios; bloque «Recursos» con RAM total (spec 011). Plegada queda un rail con los espacios. |
| Barra del workspace (§6.3) | Botón «Restaurar mosaico» en la tira | Vista general, Enfocar, Distribución (Auto/Mosaico/Mixta), Ajustar/100 % y recuento de espacios en segundo plano. |
| Mosaico (§6.4) | Grid 1–2 columnas con scroll | Paneles acoplados con divisores arrastrables y ajustables por teclado; mosaico equilibrado calculado; mixta con columna para viewports verticales; enfoque = comando `layout maximize`. |
| Ventana por espacio (§7) | Tarjeta: «Espacio N» + ID, RAM, estado, imagen, línea meta | Fila de identidad (favicon real en chip, título real → dominio → «Espacio» + ID corto, estado icono+texto, grabación, enfocar, menú), fila de URL copiable con estado de seguridad real, superficie centrada con márgenes neutros y lienzo blanco de Chromium bajo la página, pie `RAM · W × H · Vista N %` (+ «Viewport móvil»/«Emulación móvil»). |
| Ajuste visual (§8) | Escala por ancho | `escala = min(A/W, B/H)` sobre px CSS, sin ampliar por encima de 100 % en «Ajustar»; «100 %» con desplazamiento local. Nunca cambia el viewport. |
| Viewport del navegador (§8) | `fitViewport` solo por protocolo | Mostrado en el menú del espacio como dato del agente, separado de «Vista»; sin nueva vía de modificación. |
| Inspector (§10) | No existía | Fase B. |

## 3. Fuentes reales y omisiones deliberadas

- Agente: solo el propietario de un lease activo (`space.claim owner`). Sin lease no se muestra agente; el recuento global cuenta propietarios únicos y se omite si es 0.
- Conexiones: el socket atiende una petición por conexión y no conserva clientes, así que no hay recuento de conexiones; se muestra el canal de control disponible.
- Actividad del agente («explorando», «navegando»): el protocolo no la informa; no se muestra.
- Favicon (añadido en esta fase): `DisplayHandler::on_favicon_urlchange` da las URLs y `BrowserHost::download_image` (favicon, ≤ 64 px, contexto de la propia página) las descarga; modelo puro `nautaz-protocol/src/favicon.rs` (cambio de origen = sin icono hasta que llega el nuevo; resultados tardíos descartados). La UI sube la textura solo cuando cambia y la pinta sobre un chip cuyo fondo se elige por contraste (`favicon_ui.rs`). Sin favicon: globo neutro, nunca un logo inventado.
- Seguridad (añadida en esta fase): `get_visible_navigation_entry()` → `get_sslstatus()` (`is_secure_connection`, `cert_status`, `content_status`) al terminar la carga; modelo puro `nautaz-protocol/src/security.rs` ligado a la URL. HTTPS sin datos para esa URL muestra solo la URL. No se usa el prefijo `https://` como prueba.
- Memoria: etiquetas de spec 011 (RAM proceso compartido, desactualizada, no disponible); el total de la app se mide aparte y no suma procesos compartidos.
