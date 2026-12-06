# 028 — Windows y macOS: escritorio, firma, notarización y actualización

> **Estado:** backlog — 2026-12-06 — separada de la [spec 004](../004-plataformas-rendimiento-release.md) (división del 2026-12-06): todo lo de Windows/macOS sale de la 004, que queda solo para Linux. Bloqueada antes de empezar por máquinas Windows/macOS reales (o runners de CI con esos sistemas), certificados de firma y cuenta de notarización de Apple.

## Origen

La 004 mezclaba un slice Linux ejecutable y verificado con trabajo de Windows/macOS que no se puede hacer ni verificar desde este Linux x86_64. Según la regla 6 de [`nautaz-specs`](../../.agents/skills/nautaz-specs/SKILL.md), el alcance de otra plataforma se separa en una spec nueva en `backlog/` en vez de dejar la 004 abierta indefinidamente. Esta spec conserva los IDs originales de la 004 (F40, F41 y la parte Windows/macOS de F46) para no perder la trazabilidad.

## Problema

Nautaz solo se ejecuta y se distribuye en Linux. En Windows y macOS, `bootstrap.rs` devuelve un error explícito a propósito (gates de S1) y no hay bundle, instalador, firma ni actualización. Que Rust compile para otro target no basta: los archivos de CEF, el sandbox, los helpers y el event loop cambian por plataforma.

## Resultado esperado

Nautaz arranca, controla espacios con el mismo contrato y se distribuye firmado en Windows 11 x86_64 y macOS (Apple Silicon primero), con instalador o bundle, actualización firmada con rollback y prueba en máquina limpia. Los gates de error de S1 solo se quitan cuando las pruebas nativas pasan.

## Punto de partida (ya hecho)

- **Slice X — paridad de transporte, compile-only** (ver `AGENTS.md`, «Slice X»): `crates/nautaz-runtime/src/transport/` (`endpoint.rs` puro y testeado, `unix.rs`, `windows.rs`) con traits `Listener`/`Connection`; `serve` es genérico y CLI/MCP/Gherkin usan `transport::exchange`. Unix: límite `sun_path` por plataforma, `SOCKET_INSECURE_DIR`, accept bloqueante en macOS, socket en `$TMPDIR/nautaz-<user>/nautaz.sock`. Windows: Named Pipe `\\.\pipe\nautaz-<user>` con DACL solo del usuario, `PIPE_REJECT_REMOTE_CLIENTS`, `SOCKET_BUSY` por primera instancia, sin estado stale. Verificado solo con `cargo check --target x86_64-pc-windows-gnu|x86_64-apple-darwin -p nautaz-runtime -p nautaz-interfaces`; los tests `windows-gnu` bajo Wine no equivalen a Windows real.
- **Núcleo F46** (crate `nautaz-update`, verificado en Linux en la 004): manifiesto `nautaz.update/v1` firmado con ed25519, verificación de artefacto, reglas de downgrade/`minCompatibleVersion`. El layout de instalación con symlinks es solo Unix (`UNSUPPORTED_PLATFORM` en Windows).
- **Workflow `platforms`** (`.github/workflows/platforms.yml`): ejecuta los crates neutrales (protocolo, runtime, interfaces, theme, update) en `windows-latest`, `macos-latest` y `ubuntu-22.04`, sin CEF. Solo se dispara en PR a `main` o a mano y **nunca se ha ejecutado**.

## Alcance / no alcance

**Alcance:**

- F40 Windows desktop y F41 macOS desktop: bootstrap CEF con sandbox, event loop, input, ventana y empaquetado.
- Parte Windows/macOS de F46: instalador/bundle firmado, actualización y rollback sin symlinks.
- Firma de código (Windows) y firma + notarización (macOS); prueba en máquina limpia.
- Primera ejecución real del workflow `platforms` y CI con CEF en Windows/macOS.
- Notas de render por plataforma: texturas compartidas D3D (Windows) e IOSurface/Metal (macOS).

**No alcance:**

- Linux (sigue en la 004).
- F45 perfiles persistentes opt-in: cubierto por la [spec 020](020-perfiles-de-sesion-persistentes.md).
- ARM64 (Linux/Windows) y macOS Intel: se registran en la matriz como posteriores; no bloquean el cierre de esta spec salvo decisión explícita.
- Quitar los gates de error de S1 antes de que las pruebas nativas pasen.
- Cambiar la configuración global de seguridad del sistema del usuario.

## Dependencias y supuestos

- Máquinas reales Windows 11 x86_64 y macOS Apple Silicon, o runners de CI con esos sistemas y acceso a GPU/escritorio cuando la prueba lo requiera.
- Certificado de firma de código de Windows; Apple Developer ID y cuenta de notarización.
- CEF fijado (`cef = "=154.5.0"`): los binarios CEF de cada plataforma deben corresponder a la misma versión.
- Contrato de la spec 003 (S2) y E2E S2 como regresión; mismo protocolo y mismos códigos de error en todas las plataformas.
- Custodia de claves de firma fuera del repositorio.

## Requisitos

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| F40 | Windows desktop | En Windows 11 x86_64 real: bootstrap del sandbox CEF (ejecutable/DLL, manifests, recursos, paths y ACL), input sin foco global, ventana con la marca, `smoke.py` y `e2e_s2.py` en verde por el Named Pipe; el gate de error de `bootstrap.rs` solo se elimina tras esa evidencia |
| F41 | macOS desktop | En macOS Apple Silicon real: layout de framework/helpers, carga dinámica, `NSApplication`/event loop, sandbox configurado, `smoke.py` y `e2e_s2.py` en verde por el socket de `$TMPDIR`; el gate de error de `bootstrap.rs` solo se elimina tras esa evidencia |
| F46-W | Actualización e instalador en Windows | Instalador firmado con desinstalación limpia; actualización con manifiesto `nautaz.update/v1` verificado, layout sin symlinks y rollback probado en máquina limpia |
| F46-M | Actualización y bundle en macOS | `.app` firmado (host, framework y helpers) y notarizado; actualización verificada y rollback probado en máquina limpia |
| D-SIGN | Firma y notarización | Windows: firma de código e instalador; macOS: firma de host, framework y helpers, notarización y *stapling*; verificación con las herramientas del sistema (`signtool verify`, `codesign --verify`, `spctl`) registrada |
| D-CI | CI de plataformas | El workflow `platforms` se ejecuta y pasa en `windows-latest` y `macos-latest`; existe un job con CEF real en cada plataforma o se documenta por qué no es posible en runners alojados |
| D-RENDER | Render por plataforma | Pipeline CPU BGRA correcto en cada plataforma antes de optimizar; si se importan texturas compartidas (D3D en Windows, IOSurface/Metal en macOS), se validan *fences*, *ownership* y cierre, y no se afirma *zero-copy* sin instrumentar las copias reales |

## Matriz de plataformas

| Plataforma | Prioridad | Bloqueo en código S1 | Trabajo para habilitar |
| --- | --- | --- | --- |
| Windows 11 x86_64 | Primero de esta spec | Retorno de error deliberado | CEF sandbox bootstrap ejecutable/DLL, manifests, recursos, paths y ACL |
| macOS Apple Silicon | Segundo | Retorno de error deliberado | Framework/helper layout, carga dinámica, NSApplication/event loop, firma |
| macOS Intel | Posterior | Sin validación | Build nativo y matriz GPU/fonts |
| Linux/Windows ARM64 | Posterior | Sin validación | CI y bundles separados; upstream compatible no garantiza producto compatible |

## Distribución (Windows/macOS)

- Windows: firma de código e instalador con desinstalación limpia; sin cambiar configuración global de seguridad.
- macOS: firma de host, framework y helpers; notarización y prueba en máquina limpia.
- SBOM, licencias y política CVE: se reutilizan los de Linux (`scripts/third_party.py`, `scripts/audit.sh`) ampliados con los binarios CEF de cada plataforma.

## TDD

Lógica crítica que debe fallar primero:

1. Layout de instalación de F46 sin symlinks (selección de `current`/`previous` y rollback) con un test por plataforma antes de implementar el instalador.
2. Rutas por plataforma del perfil, artefactos y socket/pipe (extender los tests de `endpoint.rs`) antes de tocar el bootstrap.

El bootstrap CEF, el sandbox, la ventana y la firma se validan con E2E real en la máquina de cada plataforma.

## Evidencia esperada

- Comandos y resultados de `cargo test --locked`, `smoke.py` y `e2e_s2.py` en cada máquina real, con versión del SO.
- Ejecución verde del workflow `platforms` (enlace a la corrida).
- Salida de las verificaciones de firma y notarización y prueba de instalación/actualización/rollback/desinstalación en máquina limpia.
- Límites conocidos por plataforma (GPU, fuentes, input, sandbox) documentados.

## Riesgos

- **Hardware y credenciales:** sin máquinas, runners ni certificados la spec no puede empezar.
- **Sandbox de CEF por plataforma:** el bootstrap cambia en cada sistema; nunca se usa `--no-sandbox`.
- **Runners alojados:** pueden no tener GPU ni escritorio interactivo; la evidencia de ventana puede requerir máquina propia.
- **Coste de notarización y firma:** cuentas de pago y custodia de claves.
- **Event loop y foco:** input sin robar el foco global y bombeo de CEF integrados con winit/egui en cada plataforma.
