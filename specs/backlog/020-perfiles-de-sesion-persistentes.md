# 020 — Perfiles de sesión persistentes

> **Estado:** backlog — 2026-11-28 — pendiente de decisión; complementa la spec 017 (importar
> cookies) y la 018 (gestión de sesiones en la ventana). ID 019 reservado para cursor visible,
> carpetas configurables y MP4.

## Problema

La spec 017 copia las cookies de un navegador instalado a un espacio. Funciona con servicios
como Gumroad, pero **no con Google**: el 2026-11-28, tras importar las cookies de `google.com`
de un perfil de Chrome y usar Drive en Nautaz (sesión válida durante más de 15 minutos con
recargas), Google cerró la sesión en el Chrome de origen y el usuario tuvo que volver a iniciar
sesión. Google trata la misma sesión usada desde dos clientes como robo de cookies; está
diseñado para que la copia no sirva, y saltarse esa protección no es aceptable.

Además, los espacios usan hoy contextos de petición **en memoria** (`Engine::create_space`,
`RequestContextSettings::default()` sin `cache_path`): todo lo que pasa en un espacio
(cookies, localStorage, IndexedDB, caché) se pierde al cerrarlo.

## Objetivo

Que el usuario inicie sesión **una vez dentro de Nautaz** en un *perfil de sesión* propio y
persistente, y que cualquier espacio pueda usarlo después. Para Google y servicios con
protecciones similares es otro dispositivo de confianza, no una copia: no afecta al navegador
del usuario.

## Alcance y no-objetivos

Alcance:

- **Perfiles de sesión con nombre** (p. ej. `personal`, `trabajo`, `gumroad`), cada uno un
  directorio propio bajo el perfil Nautaz (`<root_cache_path>/sessions/<id>/`, 0700) usado como
  `cache_path` de un `RequestContext` en disco: cookies, localStorage, IndexedDB, service workers
  y caché persisten entre reinicios.
- **Asignación por espacio**: `space.create` acepta `session: "<nombre>"`; sin ella el espacio
  sigue siendo efímero en memoria, como hoy (compatibilidad).
- **Comando `session`** (nombre provisional) con acciones `list`, `create`, `rename`, `delete`
  (borra el directorio; con lease si está en uso), `status` (espacios que lo usan, tamaño en
  disco, última actividad); nunca devuelve valores de cookies ni almacenamiento.
- **Exclusión**: CEF no permite dos contextos sobre el mismo `cache_path` con estado
  coherente; los espacios que comparten perfil reutilizan **el mismo** `RequestContext` (como
  pestañas del mismo navegador). Hay que decidir y documentar el efecto sobre el aislamiento
  por espacio (F04) y sobre la memoria por espacio (spec 011: renderers compartidos).
- **Bloqueo entre procesos**: un perfil de sesión solo lo abre un proceso Nautaz a la vez
  (mismo patrón que `.nautaz-profile.lock`, error tipado `SESSION_BUSY`).
- **Sembrar desde la importación (opcional)**: `cookies import` puede escribir en un perfil de
  sesión persistente en lugar de en un espacio efímero, con el mismo aviso de riesgo de la 017
  para dominios de Google.
- **Ventana**: elegir el perfil de sesión al crear un espacio y verlo en el chip de la 018.
- **Retención**: tamaño de los perfiles de sesión visible y excluido de la poda automática F47
  (borrar una sesión siempre es explícito).

No-objetivos:

- Copiar o recifrar perfiles completos de Chrome/Brave (cambia de formato entre versiones y
  repite el problema de la sesión duplicada).
- Saltarse protecciones de sesión (DBSC, detección de robo de cookies) o ocultar a Google que
  Nautaz es otro cliente.
- Sincronizar con la cuenta de Chrome (Chrome Sync).
- Acceso a APIs de Google por OAuth (p. ej. Drive API). Es la vía oficial para automatizar
  archivos sin navegador, pero es una herramienta aparte; si se decide, va en otra spec.

## Hallazgos de la investigación (2026-11-28)

Fuentes públicas consultadas el 2026-11-28; las de GitHub y blogs son anecdóticas, las de
Google, Microsoft, Cloudflare, OpenAI y Anthropic son documentación oficial.

- **Login de Google en CEF, probablemente bloqueado.** Google anunció en 2019–2020 el bloqueo
  de inicios de sesión desde frameworks embebidos como CEF y recomienda OAuth en el navegador del
  sistema ([guía de Google](https://developers.googleblog.com/2020/08/guidance-for-our-effort-to-block-less-secure-browser-and-apps.html)).
  Informes de 2026 describen rechazos (`/v3/signin/rejected`) en navegadores manejados por
  DevTools/CDP. Ver páginas de Google con una sesión existente sí funcionó en Nautaz (Drive,
  spec 017); lo bloqueado es **iniciar** sesión. Consecuencia: esta spec probablemente **no**
  resuelve Google; R7 decide antes de implementar.
- **El cierre de sesión observado no parece DBSC.** DBSC está en disponibilidad general solo en
  Chrome para Windows con TPM (y Mac desde Chrome 148), no en Linux
  ([Workspace Updates](https://workspaceupdates.googleblog.com/2026/05/prevent-account-takeovers-with-DBSC-now-generally-available-in-the-Chrome-browser-for-Windows.html)).
  Encaja la detección de cookie de sesión sospechosa del servidor, que termina esa sesión y las
  relacionadas ([ayuda de Workspace](https://support.google.com/a/answer/14211409)).
- **Productos comparables.** El cloud browser de ChatGPT usa su propio almacén de cookies y un
  formulario seguro de login; Kernel, Steel y Anchor ofrecen perfiles persistentes y login
  gestionado con MFA; Browserbase + 1Password y el **Bitwarden Agent Access SDK** rellenan
  credenciales sin entregarlas al agente
  ([Bitwarden](https://bitwarden.com/blog/introducing-agent-access-sdk/)). Google solo funciona
  con normalidad cuando el agente usa el navegador real del usuario (extensión, como Claude in
  Chrome).
- **WebAuthn/passkeys en CEF sobre Linux**: sin soporte confirmado (llaves de seguridad no
  soportadas en 2020; el flujo híbrido por QR vive en la capa de Chrome). Requiere prueba.

## Inicio de sesión sin dar credenciales al agente

Restricción: el usuario **no maneja** la ventana de Nautaz (es de observación); el agente
conduce. Por eso el traspaso de control manual no es el camino principal. Diseño propuesto:

- **Bóveda por alias**: el usuario guarda la credencial fuera del agente
  (`nautaz secrets add <alias> --origin https://…`, pedida en su terminal sin eco) en el llavero
  del sistema (Secret Service, como la 017), o enlaza un gestor (Bitwarden Agent Access SDK como
  primera opción evaluada). El agente solo usa el alias: `fill {ref, secret:"<alias>",
  field:"password"|"username"}`; nunca recibe el valor.
- **Ligada al origen**: solo se escribe en el origen registrado (top frame, sin iframes de otro
  origen) y solo en campos de usuario/contraseña; si no coincide → `SECRET_ORIGIN_MISMATCH`.
- **Redacción total**: el valor no aparece en `snapshot`, `text`, `html`, capturas de campos,
  evidencia F38, actividad ni logs (reutiliza la redacción por valor de los gates S2).
- **2FA**: preferente, aprobación en el teléfono del usuario (el agente espera con `wait`);
  opcional, semilla TOTP en la bóveda, con aviso de que concentra ambos factores.
- **Límite**: la bóveda protege la credencial, no las acciones; tras el login el agente actúa con
  la sesión del usuario. Revocar = `nautaz secrets remove` o borrar el perfil de sesión.

## Riesgos y preguntas abiertas

- **Inicio de sesión de Google en navegadores embebidos**: Google puede rechazar el login
  («Este navegador o esta app podrían no ser seguros») si detecta un framework embebido. Antes
  de comprometer el diseño hay que hacer una prueba real con CEF 154 y el user agent por defecto
  (sin falsificar identidad). Si se bloquea, el perfil persistente sigue sirviendo para el resto
  de servicios y Google queda documentado como no soportado.
- **Cifrado en reposo**: CEF cifra cookies con `os_crypt`; hay que confirmar qué clave usa
  Nautaz en Linux (Secret Service con nombre propio o `v10` fijo) y documentar la protección
  real de los datos en disco.
- **Datos sensibles**: los perfiles de sesión son credenciales del usuario; nunca entran en
  evidencia (F38), artefactos ni logs, y `delete` los borra de forma segura (sin papelera).
- **Compatibilidad**: el modo actual (espacios efímeros, perfil temporal por proceso) debe
  quedar idéntico cuando no se usa `session`.
- **Relación con la 004**: F45 de la [spec 004](../done/004-plataformas-rendimiento-release.md)
  (perfiles persistentes opt-in: cifrado de secretos del SO, locking, exportación autorizada y
  versión de perfil) se trasladó aquí el 2026-12-06; esta spec lo cubre.

## Requisitos (borrador)

| ID | Requerimiento | Criterio de aceptación |
|---|---|---|
| R1 | Perfil de sesión persistente | Iniciar sesión en un servicio real dentro de Nautaz, cerrar Nautaz, reabrir y seguir con sesión sin volver a entrar |
| R2 | Espacios efímeros intactos | Sin `session`, `e2e_s1.py`, `e2e_s2.py --headless` y `e2e_s3_cookies.py` siguen en verde |
| R3 | Sin efecto en el navegador del usuario | Tras usar Google en un perfil de sesión de Nautaz durante ≥ 1 h, el Chrome del usuario conserva su sesión |
| R4 | Exclusión entre procesos | Un segundo proceso que abre el mismo perfil recibe `SESSION_BUSY` |
| R5 | Borrado explícito | `session delete` elimina el directorio; nunca lo hace la poda F47 |
| R6 | Sin fugas | Ninguna salida del protocolo, evidencia ni log contiene valores de cookies o almacenamiento |
| R7 | Prueba previa de login embebido | Resultado documentado del login de Google en CEF 154 antes de implementar, con una cuenta de pruebas; si Google lo rechaza, Google queda fuera de esta spec y se documenta |
| R8 | Credenciales por alias | Un E2E con fixture local rellena usuario y contraseña desde la bóveda; ninguna salida del protocolo, evidencia ni log contiene el valor |
| R9 | Ligadura al origen | `fill` con un alias en otro origen o en un iframe de otro origen devuelve `SECRET_ORIGIN_MISMATCH` sin escribir nada |

## TDD

Lógica pura con pruebas antes del código: validación de nombres de sesión y rutas (sin `..`,
dentro del perfil Nautaz), modelo de asignación espacio ↔ sesión y contexto compartido,
bloqueo y detección de lock obsoleto, exclusión de la poda F47.

## Evidencia esperada

- E2E con fixture local: cookie y localStorage persisten entre dos ejecuciones del binario con
  el mismo perfil de sesión; espacios efímeros no los ven.
- Prueba real documentada (R3, R7) sin datos personales en el informe.
