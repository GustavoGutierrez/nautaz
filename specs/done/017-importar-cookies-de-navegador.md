# 017 — Importar cookies de un navegador instalado

> **Estado:** done — 2026-12-06 — R16 (importación desde el perfil real de Chrome) verificado manualmente por el usuario (2026-12-06). Historial (2026-11-28): implementado en Linux; `cargo test --locked` 426 (36 nuevos), `e2e_s3_cookies.py` 58/0/0 headless con fuentes sintéticas (incl. el aviso `SOURCE_SIGNOUT_RISK`), regresiones en verde. Política de sitios sensibles y cookies ligadas al dispositivo (R17–R21, `cookie_policy.rs`): `e2e_s3_cookies.py` 65/0/0. Falta la evidencia con un perfil real (Chrome `v11` + keyring, sesión de Gumroad) para cerrar R16.

## Problema

Un agente que trabaja en Nautaz encuentra los sitios sin sesión: cada espacio usa un
`RequestContext` en memoria y nuevo. El usuario ya tiene la sesión abierta en su navegador
(por ejemplo `_gumroad_app_session` en Chrome) y no quiere volver a iniciar sesión ni dar su
contraseña al agente. Hace falta copiar esas cookies a un espacio de Nautaz de forma explícita,
acotada por dominio y sin exponer nunca sus valores.

## Resultado esperado

`cookies import` lee el almacén de cookies de un perfil de Chrome, Brave, Chromium, Edge o
Vivaldi (o de un *user data dir* explícito), descifra los valores (`os_crypt` `v10`/`v11`) y
los pone en el espacio pedido; la siguiente navegación ya va autenticada. El agente puede
listar (sin valores), borrar por importación/dominio/todo y elegir la fuente por defecto.

## Alcance y no-objetivos

Alcance:

- Solo **cookies**. Linux. Navegadores Chromium (Chrome, Brave, Chromium, Edge, Vivaldi) y
  cualquier *user data dir* con el mismo formato.
- Fuente por defecto configurable (flag, entorno, archivo) con detección automática.
- Registro por espacio de las importaciones (`status.cookieSessions`) y borrado exacto de lo
  que puso cada una.
- CLI (genérico), MCP (`act`/`inspect` `action:"cookies"`), socket y stdin.

No-objetivos:

- localStorage, IndexedDB, Cache Storage, credenciales guardadas o el perfil completo (ver
  «Extensiones futuras»).
- Firefox/Safari; Windows (DPAPI/app-bound `v20`) y macOS (Keychain): devuelven
  `COOKIE_UNSUPPORTED_PLATFORM`.
- Sincronizar: lo importado es una copia; no se vuelve a leer ni se escribe nada en el
  navegador de origen.
- Persistir cookies entre ejecuciones de Nautaz: viven lo que vive el espacio.
- Cookies particionadas (CHIPS): `cef_cookie_t` no tiene clave de partición; se omiten con
  motivo `partitioned`.

## Diseño

Capas (pensadas para que otros almacenes se enchufen sin tocar la de fuentes):

| Capa | Dónde | Qué hace |
| --- | --- | --- |
| Contrato | `nautaz-protocol/src/cookies.rs` (puro, TDD) | `CookiesQuery` (`action` + campos), `ImportSource` (el `from` compartido, `deny_unknown_fields`), filtros de dominio, `SourceVia`/`ResolvedFrom`, registro `CookieSessions` |
| Política | `nautaz-protocol/src/cookie_policy.rs` (puro, TDD) | tabla única `SENSITIVE_SITES` (categorías), `DEVICE_BOUND_COOKIES`, `cookie_verdict`, `allowSensitive`, recuentos `PolicySkips` y `warnings` |
| Fuentes | `nautaz-import/src/source.rs` | carpetas por navegador (`$XDG_CONFIG_HOME`), perfiles de `Local State` (`profile.info_cache`, `profile.last_used`) y de disco, navegador por defecto (`xdg-settings get default-web-browser`), copia privada (0700/0600) del SQLite con `-wal`/`-journal` |
| Fuente por defecto | `nautaz-import/src/defaults.rs` | precedencia y `cookies.json` |
| Cifrado | `nautaz-import/src/crypto.rs` + `keyring.rs` | `os_crypt` de Linux; Secret Service por D-Bus (`zbus` 6, sin `libsecret`) detrás del trait `Keyring` |
| Cookies | `nautaz-import/src/cookies.rs` | lectura del esquema v24, filtros, descifrado, `ImportedCookie` con `Debug` sin valor |
| Motor | `nautaz-cef/src/engine/cookies.rs` | `CookieManager` del contexto del espacio: `set_cookie`, `visit_all_cookies` (lista y borrado), espera de callbacks bombeando CEF |

Flujo de `import`: validar → lease → (hilo de trabajo con `cooperative::offload`) resolver la
fuente → copiar `Cookies` a un directorio temporal privado → leer filas → filtrar → descifrar
(antes de descifrar: `cookie_verdict` descarta las ligadas al dispositivo y las de sitios
sensibles no autorizados) → (hilo de UI) si la misma fuente ya estaba importada, borrar sus cookies → `set_cookie` de
cada una con su callback → esperar todos (plazo 30 s, `cancel`) → registrar la sesión con
`name`/`domain`/`path` de cada cookie puesta → respuesta con nombres y recuentos.

Cifrado (Chromium `components/os_crypt`, Linux):

- `v10`: AES-128-CBC, clave PBKDF2-HMAC-SHA1(`"peanuts"`, `"saltysalt"`, 1 iteración, 16 B),
  IV de 16 espacios, PKCS#7.
- `v11`: igual, con la contraseña del Secret Service. Búsqueda: esquema
  `chrome_libsecret_os_crypt_password_v2` y luego `_v1` con `application=<app>` (`chrome`,
  `brave`, `chromium`, `microsoft-edge`, `vivaldi`), luego cualquier ítem con ese
  `application`, luego la etiqueta única (`Chrome Safe Storage`, `Brave Safe Storage`,
  `Microsoft Edge Safe Storage`, `Vivaldi Safe Storage`). `Chromium Safe Storage` nunca se
  busca por etiqueta: la reutilizan apps Electron (VS Code, Cursor…) con otro `application`
  (comprobado en este equipo sin leer secretos). Con un *user data dir* explícito el navegador
  se deduce de la ruta o se prueban todas las entradas hasta que una abre la primera fila `v11`.
- `meta.version >= 24`: el texto descifrado empieza por SHA-256(`host_key`); se verifica y se
  quita (`hashMismatch` si no coincide).
- Se pide la contraseña al keyring solo si alguna fila seleccionada es `v11`, una vez por
  importación; con fuentes `v10` el keyring no se toca.

Correspondencias: tiempos en µs desde 1601 (igual que `cef_basetime_t`); `samesite` −1/0/1/2 →
`UNSPECIFIED`/`NO_RESTRICTION`/`LAX`/`STRICT`; `priority` 0/1/2 → `LOW`/`MEDIUM`/`HIGH`. Las
cookies *host-only* (sin punto) se ponen sin `domain` para que sigan siéndolo; `__Host-`: sin
dominio, `path=/`, `secure`. URL de `set_cookie`: `https://<host><path>` si la cookie es
`secure` o vino de un esquema seguro, `http://` si no.

## Decisiones

- **D1 — crate `nautaz-import`, no `nautaz-cookies`.** Las capas de fuente, cifrado y llavero
  sirven a cualquier almacén futuro del perfil; hoy solo existe el lector de cookies.
- **D2 — `zbus` 6 puro Rust, no `libsecret`/`dbus`.** Sin bibliotecas del sistema en el
  paquete (glibc 2.31, contenedor Ubuntu 20.04). Se probó `zbus` 5 y `cargo deny` lo rechaza
  (`zvariant*`/`zbus_names` sin mantenimiento, RUSTSEC-2026-0372); 6 no tiene API bloqueante:
  `zbus::block_on` en un hilo propio con plazo de 10 s.
- **D3 — `rusqlite` con `bundled` ≥ 0.41.** `libsqlite3-sys` < 0.39 trae SQLite con
  CVE-2026-119375 (RUSTSEC-2026-0459); se usa `rusqlite` 0.43 (SQLite empaquetado, dominio
  público).
- **D4 — dominios obligatorios.** `import` exige `domains` no vacío (≤ 64) o `allDomains:true`
  explícito; ambos = `INVALID_ARGUMENT`. Igual cuando la fuente sale del valor por defecto.
- **D5 — un filtro incluye subdominios y las cookies de dominio padre que se enviarían al
  host** (`gumroad.com` cubre `.gumroad.com` y `creator.gumroad.com`; `creator.gumroad.com` cubre
  `.gumroad.com` pero no la *host-only* `gumroad.com`). Nombres de una sola etiqueta
  (`com`) rechazados salvo `localhost`.
- **D6 — sesiones por espacio en `SpaceState`** (`nautaz-runtime`), con el modelo puro en el
  protocolo. Reimportar el mismo navegador/dir + perfil reemplaza la sesión (y sus cookies).
  Una importación posterior que pone la misma cookie (`name`/`domain`/`path`) se queda con
  ella; una sesión sin cookies desaparece. Máximo 16 sesiones por espacio
  (`COOKIE_SESSION_LIMIT`). Importar 0 cookies no crea sesión.
- **D7 — borrado con el visitante.** `clear` recorre el tarro con `visit_all_cookies` y marca
  `delete_cookie` según la clave exacta (sesión) o el dominio; `allDomains` borra todo. Así
  una sesión borra justo lo que puso, sin tocar lo que la página creó con otro nombre.
- **D8 — `setDefault` usa el mismo `from`** (no campos sueltos `browser`/`profile` al nivel
  superior), para que el tipo compartido sea el único punto de extensión. Se guarda tal cual
  (un navegador sin perfil sigue su último perfil usado).
- **D9 — evidencia.** Los parámetros de `cookies` no llevan valores y se registran; el
  resultado no se guarda (igual que cualquier comando). `cookies` nunca entra en el plan de
  reejecución: reimportar es una decisión explícita del usuario.
- **D11 — sitios sensibles fuera por defecto; las ligadas al dispositivo, siempre.** Una tabla
  curada (`SENSITIVE_SITES`, datos en una sola constante) clasifica el host de cada cookie en
  `google`, `microsoft`, `apple`, `social`, `email`, `identity`, `commerce` o `banking`; sus
  cookies no se importan (ni se descifran) salvo `allowSensitive` por categoría (o `true`).
  Escribir el dominio en `domains` **no** es consentimiento: así un agente no importa en
  silencio una sesión de Google, del banco o del correo. Google: dominios de inicio de sesión
  y correo más `googleusercontent.com`/`googleapis.com` (llevan la sesión de Drive/Fotos y las
  API); `gstatic.com` no (recursos estáticos sin sesión). GitHub no está: es un caso de uso
  central de un navegador para agentes y no liga la sesión al dispositivo. `cf_clearance` y
  `__cf_bm` no se importan nunca: Cloudflare liga ambas al visitante/dispositivo que superó la
  comprobación (la copia no sirve y parece una reutilización); `_cfuvid` sí (solo limita
  peticiones). La lista es corta a propósito y **no es exhaustiva**: un banco o un proveedor
  que no figure se importa como cualquier sitio; se amplía añadiendo una fila.
- **D10 — sin redacción por valor.** Los valores no salen nunca del motor (ni en respuestas,
  ni en `Debug`, ni en errores), así que no se registran como secretos del espacio (máx. 32,
  pensado para texto tecleado); la página sí puede leer las no `HttpOnly`, como en el navegador
  de origen.

## Requisitos

| ID | Requisito | Criterio de aceptación |
| --- | --- | --- |
| R01 | `sources` lista navegadores, si están instalados, perfiles (`dir` + nombre), `lastUsed`, navegador del sistema y cuál es el valor por defecto efectivo | sin rutas absolutas salvo un dir configurado por el usuario; HOME vacío → todos `installed:false`, `default:null` + `defaultError` |
| R02 | `from` opcional, compartido, rechaza campos desconocidos; `browser` y `userDataDir` excluyentes; perfil = un nombre de carpeta | tests de validación; `from:{}` inválido |
| R03 | `import` exige `domains` o `allDomains:true`, nunca ambos | `INVALID_ARGUMENT` en los dos casos |
| R04 | Filtro de dominios con subdominios y dominio padre (D5) | tests de coincidencia; E2E: `sub.app.localhost` recibe la cookie de `.app.localhost` y no la *host-only* de `app.localhost` |
| R05 | Lectura con el navegador abierto (copia privada) y recuentos por motivo: `filtered`, `partitioned`, `session` (`includeSession:false`), `expired`, `decryptFailed`, `hashMismatch`, `invalid`, `limit`, `setFailed` | E2E: recuentos exactos de la fuente sintética; sin restos en `TMPDIR` |
| R06 | `v10` y `v11` (keyring solo si hace falta) con errores tipados | tests con clave fija; `COOKIE_KEYRING_UNAVAILABLE` sin keyring |
| R07 | Ningún valor en respuestas, `list`, `status`, errores, `Debug` ni evidencia | tests de `Debug`; E2E: la marca de los valores sintéticos no aparece en ninguna salida |
| R08 | Las cookies se envían de verdad: dominio, *host-only*, ruta, sesión, `secure`/`__Host-` en localhost | E2E con el encabezado `Cookie` que recibe el fixture |
| R09 | `status.cookieSessions` / `space.list[]` (id, navegador o dir, perfil, dominios o `allDomains`, `importedAt`, `imported`, `cookies`, `resolvedFrom`); `clear` por `session`, `domains` o `allDomains`; reimportar reemplaza; se borran al cerrar el espacio | tests del registro; E2E con dos fuentes en un espacio y borrado de una |
| R10 | Fuente por defecto: `from` explícito > `--cookie-source` > `NAUTAZ_COOKIE_SOURCE`/`NAUTAZ_COOKIE_SOURCE_DIR` > `cookies.json` > auto (navegador del sistema si está instalado, si no el primero de chrome, brave, chromium, edge, vivaldi; perfil `last_used` > `Default` > el único) | tests de precedencia; E2E env/flag/config/override; `COOKIE_NO_SOURCE` con lo detectado en `details` |
| R11 | `default` informa el efectivo, cómo se configuró y lo que elegiría la detección; `setDefault` (`from` o `reset:true`) valida la fuente y escribe `cookies.json` (0600, dir 0700, atómico) | E2E ida y vuelta con `NAUTAZ_CONFIG_DIR` |
| R12 | Lease: `import` y `clear` lo exigen; `list`, `sources`, `default`, `setDefault` no | E2E `LEASE_REQUIRED` |
| R13 | Aislamiento: otro espacio no ve nada | E2E |
| R14 | `capabilities.cookies` (acciones, plataformas, navegadores, sesiones, `defaultSource`) | E2E |
| R15 | Fuera de Linux `COOKIE_UNSUPPORTED_PLATFORM` | revisión de código (`nautaz_import::require_supported`); sin ejecución en Windows/macOS |
| R17 | `cf_clearance` y `__cf_bm` no se importan nunca, con cualquier filtro u `allowSensitive` | test de `cookie_verdict`; E2E: `skipped.deviceBound == 2`, `DEVICE_BOUND_SKIPPED` y la página no las recibe |
| R18 | Clasificación por tabla de sitios sensibles (8 categorías, dominio registrable, marcas con dominio de país), sin falsos positivos por parecido | tests por categoría y de parecidos (`notgoogle.com`, `google.com.evil.example`, `amazonaws.com`, `gstatic.com`) |
| R19 | Las cookies de sitios sensibles se omiten (`skipped.sensitive`, `sensitiveSkipped` por categoría) salvo `allowSensitive` (`true` o lista de categorías); `domains` solo no autoriza; categoría desconocida → `INVALID_ARGUMENT`; solo en `import`; no se descifran | tests de validación y de lectura (el keyring no se consulta para una fila `v11` omitida); E2E con `.google.com`/`.linkedin.com` sintéticas |
| R20 | `warnings`: `SENSITIVE_SKIPPED` (`categories`, `domains`, `count`, cómo autorizar), `DEVICE_BOUND_SKIPPED`, `SOURCE_SIGNOUT_RISK` (Google importado) y `SENSITIVE_IMPORTED` por cada otra categoría importada; no bloquean | tests de avisos; E2E |
| R21 | `capabilities.cookies.sensitive`: categorías, sitios por categoría, `deviceBound`, `default:"excluded"`, `optIn`, `exhaustive:false` | test y E2E |
| R16 | Importación real: perfil de Chrome con valores `v11` y keyring del sistema; la sesión del sitio vale en Nautaz | `e2e_s3_cookies.py --real-source chrome --profile "Profile 1" --domain gumroad.com --check-url …`: `imported > 0`, `failed 0`, la página carga con sesión (comprobación del usuario) |

## Contrato

Método `cookies`, `params.action`:

| `action` | Espacio / lease | Parámetros | Resultado |
| --- | --- | --- | --- |
| `sources` | no / no | — | `{platform, browsers:[{browser,name,installed,lastUsed,default,profiles:[{dir,name,default}]}], systemDefaultBrowser, default, defaultError?}` |
| `default` | no / no | — | `{effective, configured:{source,via}\|null, saved, auto, precedence, error?}` |
| `setDefault` | no / no | `from` \| `reset:true` | lo de `default` + `saved`, `reset`, `overriddenBy` (`flag`/`env`/`null`) |
| `import` | sí / sí | `from?`, `domains` \| `allDomains:true`, `includeSession?` (true), `allowSensitive?` (`true` \| categorías) | `{session, replaced, resolvedFrom, found, candidates, imported, failed, skipped, sensitiveSkipped, allowSensitive, perDomain, cookies:[{name,domain,path,session,secure,httpOnly}] (≤200), cookiesTruncated, dbVersion, schemes, warnings:[{code,categories?,domains,count?,message}], lifetime:"space", values:"never-returned"}` |
| `list` | sí / no | `domains?`, `limit?` (200, ≤1000) | `{total, matched, cookies:[{name,domain,path,hostOnly,secure,httpOnly,sameSite,session,expires,importedBy}], truncated}` |
| `clear` | sí / sí | `session` \| `domains` \| `allDomains:true` | `{deleted, sessionsRemoved}` |

```json
{"method":"cookies","params":{"action":"import","space":"SP","domains":["gumroad.com"]}}
{"method":"cookies","params":{"action":"import","space":"SP","from":{"browser":"chrome","profile":"Profile 1"},"domains":["gumroad.com"]}}
{"method":"cookies","params":{"action":"clear","space":"SP","session":"6f1c…"}}
{"method":"cookies","params":{"action":"setDefault","from":{"browser":"brave"}}}
```

Política (R17–R21, `cookie_policy.rs`): antes de descifrar, `cf_clearance`/`__cf_bm` se
omiten siempre (`skipped.deviceBound`) y las cookies de sitios sensibles se omiten
(`skipped.sensitive`, `sensitiveSkipped:{categoría:n}`) salvo que `allowSensitive` autorice su
categoría. Categorías y sitios (tabla `SENSITIVE_SITES`, no exhaustiva; `<tld>` = dominio de
país o genérico de 2–3 letras, uno o dos niveles):

| Categoría | Sitios |
| --- | --- |
| `google` | `google.<tld>`, `youtube.<tld>`, `gmail.com`, `googleusercontent.com`, `googleapis.com`, `blogger.com`, `withgoogle.com` |
| `microsoft` | `microsoftonline.com`, `live.com`, `microsoft.com`, `microsoft365.com`, `office.com`, `office365.com`, `sharepoint.com`, `outlook.<tld>`, `hotmail.com` |
| `apple` | `apple.com`, `icloud.com`, `me.com` |
| `social` | `facebook.com`, `messenger.com`, `instagram.com`, `threads.net`, `whatsapp.com`, `x.com`, `twitter.com`, `linkedin.com`, `tiktok.com` |
| `email` | `proton.me`, `protonmail.com`, `yahoo.<tld>`, `aol.com`, `fastmail.com`, `tuta.com`, `tutanota.com`, `gmx.<tld>`, `zoho.<tld>` |
| `identity` | `okta.com`, `oktapreview.com`, `okta-emea.com`, `auth0.com`, `onelogin.com`, `duosecurity.com`, `pingidentity.com`, `jumpcloud.com`, `1password.com`, `bitwarden.com`, `lastpass.com` |
| `commerce` | `amazon.<tld>`, `paypal.<tld>`, `stripe.com`, `ebay.<tld>`, `mercadolibre.<tld>`, `mercadopago.<tld>`, `aliexpress.com` |
| `banking` | `bbva.<tld>`, `santander.<tld>`, `caixabank.es`, `ing.<tld>`, `hsbc.<tld>`, `chase.com`, `bankofamerica.com`, `wellsfargo.com`, `citi.com`, `revolut.com`, `wise.com`, `n26.com`, `coinbase.com`, `binance.com` |

Avisos (no bloquean), en este orden: `SENSITIVE_SKIPPED` (`categories`, `domains`, `count` y
el mensaje con el `allowSensitive:[…]` exacto para autorizarlas si el usuario lo pide),
`DEVICE_BOUND_SKIPPED` (`domains`, `count`), `SOURCE_SIGNOUT_RISK` cuando se importó algo de
Google (`categories:["google"]`, `domains` registrables) y `SENSITIVE_IMPORTED` por cada otra
categoría importada (riesgo concreto en el mensaje). Sin nada de eso, `warnings: []`. Un
`warnings` con `domains` lista como mucho 32 por categoría. El agente decide; la skill pide no
autorizar categorías salvo petición explícita del usuario.

```json
{"method":"cookies","params":{"action":"import","space":"SP","domains":["google.com","gumroad.com"]}}
{"method":"cookies","params":{"action":"import","space":"SP","domains":["mail.google.com"],"allowSensitive":["google"]}}
{"method":"cookies","params":{"action":"import","space":"SP","allDomains":true,"allowSensitive":true}}
```

```jsonc
// respuesta (extracto) de la primera: Google no se importa sin allowSensitive
{"imported": 3, "skipped": {"filtered": 120, "sensitive": 2},
 "sensitiveSkipped": {"google": 2}, "allowSensitive": [],
 "warnings": [{"code": "SENSITIVE_SKIPPED", "categories": ["google"], "domains": ["google.com"], "count": 2,
               "message": "2 cookies of sensitive sites were not imported (google: google.com): … repeat with allowSensitive:[\"google\"] (or allowSensitive:true)"}]}
```

Errores: `INVALID_ARGUMENT`, `COOKIE_NO_SOURCE`, `COOKIE_SOURCE_NOT_FOUND`,
`COOKIE_PROFILE_NOT_FOUND` (`details.profiles`), `COOKIE_KEYRING_UNAVAILABLE`,
`COOKIE_DB_UNREADABLE`, `COOKIE_UNSUPPORTED_PLATFORM`, `COOKIE_SET_FAILED`, `COOKIE_TIMEOUT`,
`COOKIE_SESSION_NOT_FOUND`, `COOKIE_SESSION_LIMIT`, `COOKIE_CONFIG_UNWRITABLE`, `LEASE_*`,
`CANCELLED`.

Configuración: `--cookie-source <browser>[:<perfil>]` (serve, stdin y ventana; inválido →
el proceso no arranca), `NAUTAZ_COOKIE_SOURCE` (misma sintaxis), `NAUTAZ_COOKIE_SOURCE_DIR`
(*user data dir*; con `NAUTAZ_COOKIE_SOURCE=:<perfil>` elige perfil), `cookies.json` en
`$NAUTAZ_CONFIG_DIR`, `$XDG_CONFIG_HOME/nautaz/` o `~/.config/nautaz/`
(`{"version":1,"defaultSource":{...}}`). Un `from` parcial rellena huecos: solo `profile`
usa el navegador (o dir) por defecto; solo `browser` usa su perfil por defecto (el configurado
si el valor por defecto es ese mismo navegador).

## TDD

Casos escritos antes de la implementación (rojo verificado con `todo!()` en
`nautaz-protocol`; en `nautaz-import` las pruebas se escribieron junto al código, ver
«Límites»):

- `nautaz-protocol` (13 + 3 del aviso `SOURCE_SIGNOUT_RISK`, 2026-11-28, rojo verificado con
  funciones vacías): validación por acción (campos ajenos rechazados), `from` compartido,
  nombres de perfil, dominios obligatorios, `clear` con exactamente uno, `setDefault`,
  normalización y coincidencia de dominios, registro de sesiones (alta, reemplazo, propiedad
  compartida, poda por dominio, límite, serialización sin claves ni valores).
- `nautaz-protocol`, política (R17–R21, 2026-11-28, 12 + 1 de validación; rojo verificado
  con `todo!()` en `classify_host`/`cookie_verdict`/`allowance`/`record`/`import_warnings`/
  `policy_capabilities`: 16 fallos): clasificación por categoría, dominio registrable,
  parecidos, coherencia de la tabla, ligadas al dispositivo, autorización por categoría,
  `allowSensitive` (`true`/`false`/lista/desconocida), recuentos acotados, avisos y
  capacidades; `allowSensitive` solo en `import`.
- `nautaz-import` (23 + 1 de la política): clave `v10` conocida (`fd621fe5…`), ida y vuelta `v10`/`v11`, hash v24 y
  su discrepancia, basura sin pánico; perfiles de `Local State` y disco, perfil por defecto,
  ids `.desktop`, `XDG_CONFIG_HOME`, copia privada 0700/0600 y borrada, ambos diseños
  (`Cookies`, `Network/Cookies`); precedencia flag/env/config/auto, `from` parcial, errores
  tipados, `cookies.json`; lectura del esquema v24 sintético con recuentos por motivo, keyring
  solo cuando hace falta, prueba de todas las entradas con dir desconocido, valores ausentes de
  `Debug`/informes, URL/`samesite`/tiempos.
- `nautaz-interfaces`: `--cookie-source` en `serve`; mapeo MCP (lecturas por `inspect`,
  cambios por `act`).
- `tests/status_contract.rs`: `cookieSessions: []` en los *fixtures*.

## Evidencia

- `cargo test --locked`: 426 (103 raíz + 2 arquitectura + 3 contrato + 23 import + 15
  interfaces + 146 protocolo + 90 runtime + 9 theme + 35 update).
- `cargo clippy --all-targets --locked -- -D warnings`, `cargo clippy -p nautaz-cef -p
  nautaz-desktop --all-targets --locked -- -D warnings`, `cargo fmt --check`, `cargo check
  --locked --features cef-check,desktop`: limpios.
- `scripts/audit.sh`: licencias, *bans* y fuentes OK; único aviso `url` 2.5.8
  (RUSTSEC-2026-0592), previo a esta spec.
- `env -u DISPLAY -u WAYLAND_DISPLAY python3 examples/e2e_s3_cookies.py target/debug/nautaz`
  (binario `desktop,recording`): **56 PASS / 0 FAIL / 0 GAP**; con el aviso
  `SOURCE_SIGNOUT_RISK` (cookies sintéticas `.google.com`, sin red): **58 PASS / 0 FAIL / 0 GAP**
  (2026-11-28). Las `secure` y `__Host-` se
  envían a `http://app.localhost` (Chromium trata localhost como contexto seguro).
- Política (R17–R21, 2026-11-28): `cargo test --locked -p nautaz-protocol` 162,
  `-p nautaz-import` 24; `e2e_s3_cookies.py` headless (binario `desktop,recording`):
  **65 PASS / 0 FAIL / 0 GAP** (`google.com` solo en `domains` → 0 importadas y
  `SENSITIVE_SKIPPED`; categoría desconocida `INVALID_ARGUMENT`; `allowSensitive:["google"]`
  → `SOURCE_SIGNOUT_RISK`; `allDomains` excluye Google y LinkedIn y omite `cf_clearance`/
  `__cf_bm`, que la página no recibe; `allowSensitive:true` importa todo salvo las ligadas al
  dispositivo, con `SENSITIVE_IMPORTED` para `social`; `capabilities.cookies.sensitive`).
- Keyring real: una sonda temporal (borrada) confirmó que `zbus` 6 encuentra las entradas de
  Chrome y Chromium de este equipo (solo «encontrada/no», sin leer ni mostrar el secreto).
- Cerrado (antes pendiente para `done`, verificado manualmente por el usuario el 2026-12-06): R16 — importación real desde Chrome `Profile 1` para `gumroad.com`
  y comprobación de sesión, con
  `python3 examples/e2e_s3_cookies.py target/debug/nautaz --real-source chrome --profile "Profile 1" --domain gumroad.com --check-url https://gumroad.com/library`
  (solo recuentos y nombres).

## Riesgos

- **Secretos reales.** Esto lee las cookies y la clave del navegador del usuario: por eso los
  dominios son obligatorios, los valores no salen nunca y la copia temporal es privada y se
  borra. Cualquiera que controle el socket del daemon (0600, del usuario) puede importar; es
  el mismo límite de confianza que el resto del protocolo. Las cookies no `HttpOnly` quedan al
  alcance del JavaScript de las páginas visitadas en ese espacio, como en el navegador original.
- **Google cierra la sesión en el navegador de origen (verificado, 2026-11-28).** Tras importar
  las cookies de Chrome `Profile 1` para `google.com` en un espacio y usar Drive en Nautaz
  (~16 min), Google cerró la sesión en el Chrome de origen y hubo que volver a iniciarla allí.
  Antes de eso, la sesión de Drive en Nautaz había funcionado 15 min con recargas; la
  importación de Gumroad no tuvo este efecto. No es solo DBSC (sesiones ligadas al
  dispositivo): Google detecta la misma sesión en dos clientes. Por eso `import` devuelve el
  aviso `SOURCE_SIGNOUT_RISK` (sin bloquear), la ventana (spec 018) exige confirmación
  explícita y la skill pide no importar sesiones de Google salvo petición expresa. La
  alternativa recomendada es un inicio de sesión propio en Nautaz con perfil persistente
  ([spec 020](backlog/020-perfiles-de-sesion-persistentes.md)). Desde R19 Google ni siquiera
  se importa sin `allowSensitive:["google"]`. Referencia:
  <https://support.google.com/a/answer/14211409> (detección de cookies de sesión sospechosas).
- **Otros servicios ligan la sesión al cliente** (investigación, 2026-11-28; motivo de R17–R20):
  - Cloudflare: `cf_clearance` está ligada al visitante/dispositivo que superó el reto
    (<https://developers.cloudflare.com/cloudflare-challenges/concepts/clearance/>); copiarla
    no sirve. `__cf_bm` (Bot Management) se puntúa por dispositivo y dura 30 min. Por eso
    nunca se importan.
  - Microsoft Entra ID: el acceso condicional y la protección de tokens rechazan cookies
    copiadas a otro dispositivo.
  - LinkedIn: `li_at` dispara comprobaciones de seguridad al cambiar de IP.
  - Claude Cowork (navegador integrado) importa por sitio y marca banca, correo y proveedores
    de inicio de sesión como sensibles
    (<https://support.claude.com/en/articles/16607400-use-the-built-in-browser-in-claude-cowork>);
    la clasificación por categorías sigue la misma idea.
- **Lista no exhaustiva.** La tabla es corta y curada: un banco, correo o proveedor de identidad
  que no figure se importa sin aviso. Se amplía añadiendo una fila a `SENSITIVE_SITES`; las
  marcas con `<tld>` pueden dar falsos positivos inocuos (se omite de más, nunca de menos).
- **Copias, no sincronía.** Si el sitio rota la cookie en Nautaz o en el navegador original,
  las dos sesiones divergen; cerrar sesión en uno puede invalidar el otro.
- **Chrome abierto.** No hace falta cerrarlo (se copia el SQLite con su WAL); una escritura en
  curso puede dejar fuera las cookies más recientes.
- **Formato del almacén.** Un cambio de esquema o de cifrado (p. ej. `v20` en Linux) daría
  `decryptFailed`; el informe lo cuenta por motivo.
- **Keyring bloqueado o ausente** (sesión sin gnome-keyring/KWallet): `COOKIE_KEYRING_UNAVAILABLE`;
  sin bloquear más de 10 s.
- **Cookies particionadas** se omiten (CEF no las representa).

## Extensiones futuras

No implementadas; el diseño las deja enchufar sin romper el contrato:

- **Nuevos almacenes** (`localStorage`, `IndexedDB`, Cache Storage): un lector por almacén en
  `nautaz-import` reutiliza `source` (resolución, copia privada), `defaults` (fuente por
  defecto) y `crypto`/`keyring` si el almacén va cifrado. En el protocolo, un comando nuevo o
  una acción nueva que acepte el mismo `ImportSource` (`from`), que rechaza campos desconocidos
  y admite campos opcionales nuevos de forma compatible.
- **localStorage/IndexedDB a un espacio** necesitan escribir en el almacenamiento del origen:
  por DevTools (`DOMStorage.setDOMStorageItem`, `IndexedDB.*` solo lectura hoy) o inyectando un
  script por origen tras navegar. Las sesiones (`cookieSessions`) podrían generalizarse a
  `importSessions` con un campo `store`.
- **Perfil completo**: los espacios usan `RequestContext` en memoria
  (`request_context_create_context` con `RequestContextSettings::default()`), sin
  `cache_path`. Importar un perfil entero exigiría contextos por espacio en disco (un
  `cache_path` propio bajo el perfil de Nautaz, copiando LevelDB/SQLite del origen antes de
  crear el espacio), con su ciclo de vida, cuotas y limpieza; es otra spec.

## Límites conocidos

- En `nautaz-import` las pruebas se escribieron a la vez que el código (no se verificó un rojo
  previo por caso); en `nautaz-protocol` sí.
- La ruta `v11` con el keyring real solo está probada a nivel de búsqueda de la entrada; el
  descifrado `v11` está cubierto con una clave sintética y queda pendiente de R16.
- Paridad Windows/macOS: compila el error explícito; no se ejecuta.
- La UI de escritorio para gestionar sesiones es la spec 018 (backlog).
