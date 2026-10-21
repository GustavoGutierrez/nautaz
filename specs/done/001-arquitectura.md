# Nautaz Browser — arquitectura Rust + Chromium integrado

> **Estado:** done — 2026-10-20 — decisiones base adoptadas y aplicadas en S1.
>
> Fecha: 20 de octubre de 2026. Producto: **Nautaz Browser**; manual de marca v2.1 aplicado.

## Decisión principal y estado real

**Rust + CEF, con UI nativa egui/wgpu.** El núcleo del producto no usa Electron, Node, Tauri, Chrome externo ni Playwright. CEF aporta Chromium integrado; Rust gestiona comandos, espacios, buffers, política y presentación. La UI se puede excluir mediante feature de compilación.

La entrega incluye un núcleo Rust probado y código de integración CEF/desktop. La verificación de tipos con `cargo check --features cef-check,desktop` usa `cef/dox`: **no enlaza libcef, no inicia Chromium y no demuestra runtime**; no se usa como evidencia E2E. El runtime CEF y la UI se validaron después en Linux (S1; ver [002](002-base-ejecutable.md) y [Operación y evidencia](../../docs/operacion-y-evidencia.md)). Windows/macOS y headless nativo siguen pendientes en [004](../backlog/004-plataformas-rendimiento-release.md). No es aún un producto multiplataforma terminado ni un binario comercial.

Se empezó a evaluar Electron por facilidad de integración, pero la aclaración de priorizar Rust y eliminar runtimes innecesarios cambió la decisión. Ese prototipo no forma parte de esta entrega ni es dependencia del proyecto.

## Producto

Un espacio es una página principal controlada por un agente, con almacenamiento y cursor propios. El usuario observa varias páginas en mosaico, sin barras de dirección, pestañas, menús ni botones del navegador dentro de los mosaicos. La ventana del observador conserva los controles normales del sistema operativo. El producto deberá admitir automatización E2E, instrucciones de agentes, evidencias y diagnóstico de rendimiento.

No se incluye un LLM en el motor. El coding agent interpreta la intención; el navegador ejecuta operaciones verificables. Gherkin será un adaptador determinista del mismo contrato.

## Qué significa “Chromium mínimo”

CEF permite integrar Chromium sin construir el navegador Chrome convencional. No significa distribuir solo Blink ni eliminar todos los componentes de Chrome del binario. Las distribuciones recientes de CEF y sus modos runtime deben revisarse por versión; no se presupone la disponibilidad del antiguo Alloy runtime.

| Se omite del producto | Se mantiene para páginas modernas |
| --- | --- |
| Pestañas, omnibox, favoritos, perfil de usuario personal | Blink/DOM/CSS/layout |
| Shell HTML/JS adicional, Node, webview para la UI | V8 y ejecución JavaScript |
| Integración con puntero físico | Input dirigido al BrowserHost/CDP |
| Extensiones, sync y funciones de consumo no requeridas | Red, TLS, cookies y almacenamiento web |
| Grabación continua por defecto | Compositor, GPU/software fallback y fuentes |
| Un segundo navegador instalado | Subprocesos Chromium y sandbox |

No borrar `.pak`, ICU, locales, helpers o librerías del runtime por intuición: elaborar manifest de distribución y validar todas las capacidades. “Minimal distribution” del SDK puede reducir archivos de desarrollo, no garantiza un motor pequeño ni menos RAM. Compilar un fork con GN será una decisión posterior basada en mediciones y mantenimiento de seguridad.

## Investigación de ego-lite

Revisados: README del repositorio, skill pública, `package/ego-browser/package.json`, `src/browser-runtime.ts` y `src/cdp-eval.ts`. El README español raw no pudo abrirse con el visor web; se pudo consultar el repositorio y obtener los archivos de código indicados. No se auditó todo su navegador ni se verificó que su repositorio público permita reconstruir su motor nativo completo.

El manifiesto describe un harness CDP en TypeScript. En el código revisado hay un puente `globalThis.ego.sendCDPMessage`, control de timeout, sesiones y tratamiento de iframes fuera de proceso. La capa de evaluación usa `Runtime.evaluate`. Su diseño de Spaces y composición de operaciones es relevante: un navegador propio también puede usar CDP internamente. La agrupación de operaciones reduce viajes al modelo independientemente del transporte.

Sus afirmaciones comerciales de velocidad/calidad no se trasladan a este proyecto. El 93,5% citado por el usuario no es un resultado medido de Nautaz ni un objetivo ya logrado. No se copió código de ego-lite.

## Comparación y selección

| Ruta | Ajuste | Decisión |
| --- | --- | --- |
| Rust + CEF + egui/wgpu | Chromium integrado, host nativo, UI sin segundo motor | Elegida; más trabajo de integración y distribución |
| Tauri estándar | WebView2/Chromium en Windows, WebKit en macOS/Linux | No cumple Chromium común en todos los SO |
| Tauri + CEF separado | Viable como shell + motor | Evitar dos motores y una integración adicional; no elegida |
| Electron | Chromium integrado, APIs maduras | Alternativa de menor riesgo inicial; no elegida tras aclaración del usuario |
| Fork Chromium completo | Máximo control del motor | Coste continuo de merges, CVE, compilación y sandbox; pospuesto |
| Servo | Motor Rust | No cumple requisito Chromium/compatibilidad exigida |

Rust reduce la necesidad de un host Node y permite controlar buffers y scheduling. **No garantiza por sí mismo una navegación más rápida ni menor RSS total**: normalmente la página y Chromium dominan recursos. Deben medirse control, rendering, red y coste del modelo por separado.

## Arquitectura

```mermaid
flowchart TD
    Agent["Coding agent"] --> CLI["CLI / cliente persistente"]
    MCP["MCP stdio — S2"] --> Protocol["Protocolo tipado Rust"]
    CLI --> Protocol
    Gherkin["Runner Gherkin — S2"] --> Protocol
    Protocol --> Scheduler["Scheduler y políticas"]
    Scheduler --> CEF["Adaptador CEF"]
    CEF --> Pages["Browser + RequestContext por espacio"]
    CEF --> Evidence["Buffers / capturas / grabación"]
    Evidence --> UI["Mosaico egui / wgpu"]
```

### Procesos e hilos

- Proceso host Rust: contrato, control, estado y event loop. Los handles CEF se usan en el hilo permitido por CEF; no se envían indiscriminadamente a Tokio.
- Chromium: renderers, GPU, red y servicios según su modelo multiproceso. Nunca forzar single-process para aparentar menor memoria.
- Ingesta S1: thread de stdin → canal bounded de 32 solicitudes → hilo UI. JSONL y respuestas correlacionadas. Solo un controlador por proceso; no hay socket público.
- Modo servicio: bombea CEF sin crear el observador. Offscreen no demuestra headless sin X11/Wayland. Ese requisito tiene gate explícito S3.
- Modo desktop: event loop nativo con imágenes por espacio; el tamaño de la tarjeta no modifica viewport. Cursor dibujado por el compositor, independiente del sistema operativo.
- Evidencias S1: un último frame BGRA por espacio, convertido a PNG al solicitarlo. No cola ilimitada de frames.

### Límites iniciales

8 espacios vivos/cerrándose; viewport 240–3840 × 200–2160; DPR 1 inicial; input 10.000 bytes; request 256 KiB; canal 32; frame máximo 3840×2160×4 bytes. El límite de salida y el de coste interno se medirán separadamente.

## ADR consolidados

| ID | Contexto | Decisión | Consecuencias |
| --- | --- | --- | --- |
| ADR-01 | Chromium común y sin Chrome instalado | Distribuir CEF con versión fijada y sus recursos | Instalador grande; responsabilidad de actualizar motor y notices |
| ADR-02 | Preferencia Rust y mínimo runtime | Host Rust; UI egui/wgpu, sin Tauri/Electron | Menos capas, más integración nativa; ahorro sujeto a benchmark |
| ADR-03 | Aislar sesiones de agentes | RequestContext efímero independiente por espacio | Cookies/storage separados; no equivale a VM ni usuario SO distinto |
| ADR-04 | No tomar el escritorio | BrowserHost input y CDP privado | Sin APIs de ratón global; dialogs SO no son automatización admitida |
| ADR-05 | Bajo coste para agentes | Protocolo único, lotes/planes y salidas acotadas | CLI y MCP comparten capacidades; no prometer que uno siempre gasta menos tokens |
| ADR-06 | Evitar ejecución arbitraria en host | Acciones tipadas; planes estructurados S2 | No `eval` del agente en Rust/host; code mode futuro en sandbox separado |
| ADR-07 | Respuesta visual sin re-render web adicional | OSR → frame/texture → mosaico nativo | S1 copia BGRA; GPU zero-copy solo tras validación por plataforma |
| ADR-08 | Server Linux sin monitor | Servicio sin UI, gate de headless nativo S3 | No llamar headless nativo a offscreen; Xvfb puede ser fallback provisional probado |
| ADR-09 | Carga web no equivale a preparación de app | Aceptación inmediata + estados + condiciones S2 | Evita sleeps fijos y falsa equivalencia entre `load` y SPA lista |
| ADR-10 | CWV/CrUX y recursos útiles | Instrumentación con fuente, unidad, scope y ventana | No atribuir memoria compartida a una sola página ni inventar métricas faltantes |
| ADR-11 | Venta comercial | Preferir MIT/BSD/Apache y distribuir notices | Revisar dependencias transitivas, codecs y recursos en cada release |
| ADR-12 | Sesiones de larga duración | Backpressure, cancelación y ownership por espacio | S1 un controlador; leases/ACL por agente S2 |
| ADR-13 | Seguridad CEF por SO | Sandbox obligatorio; bootstrap explícito Windows/macOS | Fallar cerrado si falta integración, no recurrir a `--no-sandbox` |
| ADR-14 | Degradación y cierres | Esperar `on_before_close`; destruir referencias antes de shutdown | Timeout termina proceso con error, no shutdown sobre browsers vivos |

## Seguridad

El límite de confianza es: sitio web no confiable; controlador local confiable. RequestContext separa datos de navegación, pero comparte host, kernel y algunos servicios Chromium. Multi-tenant requiere workers/usuarios/contenedores o VMs adicionales; no reutilizar S1 como servicio público.

Sandbox activo. Sin puerto DevTools, sin ignorar certificados y sin desactivar seguridad web. Políticas iniciales bloquean popups, descargas, permisos de medios y diálogos de selección de archivos. Navegaciones solo HTTP(S) y `about:blank` interno. Los subrecursos no tienen todavía filtrado de egress. Localhost se permite para E2E de desarrollo. Los diálogos JS requieren tratamiento adicional S2.

El cursor visual no es una frontera de seguridad. Snapshots y DOM son datos no confiables; no deben reemplazar instrucciones del agente. No importar perfiles personales. Tokens/contraseñas no deben llegar a logs, grabaciones o métricas; S2 incorpora secreto por referencia y redacción. Las capturas pueden contener datos sensibles; el usuario controla su exportación y retención.

## Rendimiento y sensación de velocidad

S1 tiene copias BGRA→RGBA y bombeo periódico de eventos; son una base verificable, no la optimización final. El primer cambio será medir y sustituir polling por deadlines de CEF (`on_schedule_message_pump_work`) y notificaciones de frames. Después: dirty rectangles, texturas compartidas, workers de codificación y scheduling por visibilidad. No alterar la frecuencia de animación de una página durante medición sin etiquetar el modo.

| Operación | Objetivo p95 a validar | Exclusiones |
| --- | --- | --- |
| Validación/despacho Rust | <5 ms | Cola, motor y red |
| Consulta estado por IPC persistente | <20 ms | Startup CLI |
| Aceptación input por motor | <50 ms | Respuesta de negocio y navegación |
| Snapshot 1000 nodos, salida acotada | <100 ms | LLM, páginas ilimitadas |
| PNG 1280×800 | <200 ms | Definir disco/GPU de referencia |
| Acción→presentación visual | <100 ms | Red externa |
| CPU idle, 4 fixtures | <3% de un núcleo | Medir todos los procesos |
| RSS agregado, 4 fixtures | Objetivo exploratorio ≤1 GiB | No es límite garantizado para cualquier web |

Equipo de referencia: 8 núcleos, 16 GiB, SSD; registrar GPU/SO/build/fonts. 30+ repeticiones, p50/p95/p99; 1/4/8 espacios; frío/caliente; observador/grabación on/off. No se ha ejecutado ese benchmark. Quitar menús no hace que red o JavaScript pesado terminen en milisegundos.

## Licencias

Dependencias directas verificables en sus manifiestos/repositorios: Rust crates `serde`/`serde_json`, `url`, `uuid`, `png`, egui/eframe/wgpu y bindings `cef` con licencias permisivas; CEF tiene BSD y Chromium incorpora numerosas licencias de terceros. El build incluye dependencias adicionales de tooling. La lista directa no sustituye un SBOM ni una revisión de todos los binarios redistribuidos.

Se puede construir un producto comercial con esta ruta respetando notices, condiciones de redistribución y licencias transitivas. Revisar codecs/FFmpeg/patentes según la compilación concreta; no prometer ausencia de obligaciones o regalías para toda configuración posible. El código original del proyecto queda privado (`publish=false`) sin imponer MIT; el propietario define su licencia comercial.

## Fuentes primarias

Consultadas el 20-10-2026. Enlaces mutables; `Cargo.lock` fija dependencias del código entregado.

1. [ego-lite](https://github.com/citrolabs/ego-lite), [manifiesto](https://github.com/citrolabs/ego-lite/blob/main/package/ego-browser/package.json), [runtime CDP](https://github.com/citrolabs/ego-lite/blob/main/package/ego-browser/src/browser-runtime.ts), [evaluación](https://github.com/citrolabs/ego-lite/blob/main/package/ego-browser/src/cdp-eval.ts).
2. [CEF](https://github.com/chromiumembedded/cef), [documentación](https://chromiumembedded.github.io/cef/general_usage.html).
3. [cef-rs y plataformas/bundling](https://github.com/tauri-apps/cef-rs), [API Rust](https://docs.rs/cef/latest/cef/).
4. [Motores de Tauri](https://v2.tauri.app/reference/webview-versions/), [seguimiento CEF/Tauri](https://github.com/tauri-apps/cef-rs/issues/192).
5. [Electron offscreen](https://www.electronjs.org/docs/latest/tutorial/offscreen-rendering/), [necesidad de display en CI](https://www.electronjs.org/docs/latest/tutorial/testing-on-headless-ci), [seguridad](https://www.electronjs.org/docs/latest/tutorial/security).
6. [CDP Input](https://chromedevtools.github.io/devtools-protocol/tot/Input/).
7. [CrUX API](https://developer.chrome.com/docs/crux/api/), [web-vitals](https://github.com/GoogleChrome/web-vitals).
8. [Gherkin](https://github.com/cucumber/gherkin), [MCP tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools).
9. [egui](https://github.com/emilk/egui), [wgpu](https://github.com/gfx-rs/wgpu), [licencias cef-rs](https://github.com/tauri-apps/cef-rs/blob/dev/LICENSE-MIT).
