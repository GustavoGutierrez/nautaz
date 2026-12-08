# 040 — Importar `localStorage` y `sessionStorage` de un navegador instalado

> **Estado:** done — 2026-12-08 — verificada en Linux con CEF real
> (`e2e_s3_storage_import.py` 30/0/0 headless, fuente generada por Google Chrome 158).
> Verificado manualmente por el usuario (2026-12-08): acceso a una SPA Angular sin
> volver a iniciar sesión tras importar un perfil real de Chrome (R13). Amplía la
> [017](017-importar-cookies-de-navegador.md) y reutiliza la siembra de `state load`
> ([027](027-storage-estado-y-evaluate.md), [033](033-storage-estado-seguimiento.md),
> [039](039-estado-seguimiento.md)).

## Problema

`cookies import` (017) copia las cookies de un perfil Chromium, pero muchas SPA guardan la
sesión en `localStorage` (un token, el estado de ngrx persistido) o en `sessionStorage`. Con
solo las cookies la aplicación aterriza en `/login`. El agente no tiene forma de traer ese
almacenamiento sin pedir al usuario que vuelva a iniciar sesión dentro de Nautaz.

## Requisitos

| ID | Requisito | Aceptación | Estado |
| --- | --- | --- | --- |
| R1 | `include` en `cookies import`: conjunto no vacío de `cookies`/`localStorage`/`sessionStorage`; por defecto `["cookies"]` | Sin `include` la respuesta es idéntica a la 017 (prueba de regresión); `indexedDb` → `INVALID_ARGUMENT` con mensaje claro | Hecho |
| R2 | `origins` opcional, solo con almacenamiento web, normalizado `scheme://host[:port]` y dentro de `domains` (o `allDomains:true`) | TDD de normalización y pertenencia; E2E con dos puertos de `localhost` | Hecho |
| R3 | Dominios obligatorios y política de sitios sensibles de la 017 | `SENSITIVE_SKIPPED` y `skipped.sensitive`; `allowSensitive` lo importa con `SENSITIVE_IMPORTED` | Hecho |
| R4 | Límites: cuota de Chromium de 10 MiB por origen y área, y un presupuesto por importación (por defecto 50 MiB) | Orígenes por encima se omiten enteros con motivo, nunca se truncan (TDD) | Hecho (`overQuota`, `limit`, `maxStorageBytes`) |
| R5 | Solo recuentos en el resultado; valores nunca en resultados, `status`, errores, actividad, evidencia, HAR ni logs | E2E: búsqueda del marcador de los tokens en todo lo anterior; `storage get` sigue redactando claves sensibles | Hecho |
| R6 | LevelDB corrupto → `STORAGE_SOURCE_UNREADABLE` con la ruta del perfil y nada importado | Se lee todo antes de aplicar nada (TDD + E2E) | Hecho |
| R7 | Lectura desde una copia privada 0700 (sin `LOCK`, con el `.log`), borrada al terminar; el perfil del usuario nunca cambia | TDD con instantánea de bytes; E2E con el `LOCK` tomado y con Chrome abierto | Hecho |
| R8 | Formato verificado contra el código de Chromium; lector en `nautaz-import` con un crate que pase `cargo deny` | Fixtures reales sin secretos, documentados | Hecho (`rusty-leveldb` 4.0.2, MIT) |
| R9 | Aplicar por la siembra de `state load`; espacio nuevo | `STORAGE_SPACE_NOT_FRESH` en un espacio navegado | Hecho |
| R10 | Vida del espacio; `cookies clear session:ID` quita solo las cookies y claves de esa sesión; `status.cookieSessions` con recuentos; lease | E2E: dos sesiones, una clave propia de la página sobrevive | Hecho |
| R11 | `capabilities` anuncia `include`; MCP expone `include`/`origins` bajo el tope del catálogo | Catálogo ≤ 14 500 B | Hecho (14 486 B) |
| R12 | `sessionStorage` con las mismas reglas; varios *namespaces* (pestañas) por origen: unión de claves, conflictos omitidos (`conflicting`) | TDD con varios *namespaces* y conflicto; E2E: una página que lee el token de `sessionStorage` muestra «signed in» y `storage list` lo enseña | Hecho |
| R13 | Prueba manual con un perfil real y una SPA real | El usuario la confirma | Comprobada 2026-12-07 con la ventana: perfil real de Chrome (`Profile 2`) y una SPA Angular en `http://localhost:4200` (`include` los tres, `origins` ese origen): 7 claves de `localStorage` (9 816 B), 1 cookie; `navigate /admin` entra en la página interna sin pasar por el login; `storage list` muestra las 7 claves sin valores. Verificado manualmente por el usuario (2026-12-08) |

## Decisiones

### API

- `include` (conjunto, orden canónico `cookies`, `localStorage`, `sessionStorage` en la
  respuesta), `origins` (lista de 1–64 orígenes exactos) y `maxStorageBytes` (1 MiB–256 MiB,
  por defecto 50 MiB, para las dos áreas juntas; además, como mucho 10 000 elementos). `origins` y
  `maxStorageBytes` sin almacenamiento web en `include` → `INVALID_ARGUMENT`.
- Sin `include` la petición y el resultado son los de la 017, byte a byte (la respuesta solo se
  amplía cuando llega `include`). Con `include` se añaden `include` y un bloque por área incluida:
  `localStorage:{origins, items, bytes, skipped, sourcePresent}` (igual `sessionStorage`).
  `origins` lista los orígenes importados (no son valores); `skipped` cuenta elementos por motivo:
  `filtered`, `sensitive`, `partitioned`, `unsupportedOrigin`, `invalid`, `overQuota`, `limit` y,
  solo en `sessionStorage`, `conflicting`.
- `indexedDb` no se importa (`INVALID_ARGUMENT`: el formato de IndexedDB en disco es otro
  —LevelDB con codificación IDB y blobs aparte— y no hay forma de sembrarlo con DevTools sin
  ejecutar código de página).
- `status.cookieSessions[]` gana `localStorage`/`sessionStorage:{origins, items}` (solo si la
  sesión posee claves de esa área). Nunca claves ni valores.
- `cookies clear` `session:ID` añade `storageRemoved:{localStorage, sessionStorage, failed,
  pendingOrigins?}` cuando la sesión tenía claves. `clear` por `domains`/`allDomains` sigue
  quitando solo cookies.
- Errores nuevos: `STORAGE_SPACE_NOT_FRESH`, `STORAGE_SOURCE_UNREADABLE` (ruta del perfil en el
  mensaje, `details.profile`/`store`) y `STORAGE_IMPORT_FAILED` (la siembra falló:
  `effectsMayHaveApplied`, `session`).
- `capabilities.cookies.include` y `capabilities.cookies.webStorage` (áreas, regla de orígenes,
  cuota por área, límites de `maxStorageBytes`, `loadInto:"fresh-space"`, partición y
  conflictos omitidos, `clearBySession`, `values:"never-returned"`).
- MCP: `act` `action:"cookies"` ya pasaba el objeto `cookies` tal cual; solo cambia la
  descripción (`include`, `origins`). Catálogo 14 437 → 14 486 B (tope 14 500).

### Formato de Chromium (verificado en chromium.googlesource.com, rama `main`)

- **`localStorage`** — `<perfil>/Local Storage/leveldb`
  ([`local_storage_leveldb.cc`](https://chromium.googlesource.com/chromium/src/+/main/components/services/storage/dom_storage/leveldb/local_storage_leveldb.cc)):
  claves `VERSION`, `META:<clave de almacenamiento>` y `METAACCESS:<…>` (metadatos, se ignoran) y
  entradas `_<clave de almacenamiento>\x00<clave>` → valor. La clave de almacenamiento es
  `StorageKey::SerializeForLocalStorage`
  ([`storage_key.cc`](https://chromium.googlesource.com/chromium/src/+/main/third_party/blink/common/storage_key/storage_key.cc)):
  el origen sin barra final para las de primera parte; las particionadas llevan campos `^` y se
  omiten (`partitioned`). Claves y valores empiezan por un byte de formato
  ([`cached_storage_area.cc`](https://chromium.googlesource.com/chromium/src/+/main/third_party/blink/renderer/modules/storage/cached_storage_area.cc)):
  `0` = UTF-16LE, `1` = Latin-1.
- **`sessionStorage`** — `<perfil>/Session Storage`
  ([`session_storage_leveldb.cc`](https://chromium.googlesource.com/chromium/src/+/main/components/services/storage/dom_storage/leveldb/session_storage_leveldb.cc)):
  `version`, `next-map-id`, `namespace-<id de 36>-<StorageKey::Serialize()>` → id de mapa en
  ASCII (el origen de primera parte lleva barra final) y `map-<id>-<clave>` → valor. En
  `sessionStorage` las claves van en UTF-8 y los valores en UTF-16LE, sin byte de formato
  (`kSessionStorageForceUTF8`/`kSessionStorageForceUTF16` en `cached_storage_area.cc`). Varios
  *namespaces* pueden compartir un mapa.
- **Cuota** — `kPerStorageAreaQuota` = 10 MiB más 100 KiB de margen
  ([`dom_storage_constants.h`](https://chromium.googlesource.com/chromium/src/+/main/components/services/storage/dom_storage/dom_storage_constants.h));
  Blink (`StorageAreaMap`) cuenta 2 bytes por unidad UTF-16 de clave y valor. Nautaz cuenta igual
  y omite el origen si pasa de 10 MiB.
- Existe un backend SQLite detrás de *features* (`kDomStorageSqlite`, desactivado por defecto);
  en disco sigue siendo LevelDB. Si Chromium lo activa, `read_area` dará
  `STORAGE_SOURCE_UNREADABLE` o `sourcePresent:false` en vez de datos erróneos.
- **`sessionStorage` en disco** — Chromium borra los *namespaces* al cerrar la pestaña o al
  salir con normalidad y los escribe con retardo mientras corre: la copia en disco sigue a las
  pestañas abiertas y puede ir unos segundos por detrás. Con varias pestañas del mismo origen se
  unen las claves; una clave cuyos valores difieren entre pestañas se omite (`conflicting`) en
  vez de elegir una.

### Lector (`crates/nautaz-import/src/web_storage.rs`)

- `rusty-leveldb` 4.0.2 (MIT, Rust puro, lee tablas con *snappy* y reproduce el `.log`;
  `cargo deny` limpio). Se abre con `create_if_missing:false` sobre una copia privada
  (`PrivateDirCopy`: carpeta 0700, ficheros 0600, sin `LOCK`, borrada al soltarla) y con
  `catch_unwind` alrededor de la apertura y la iteración: un pánico del crate ante bytes
  corruptos es `STORAGE_SOURCE_UNREADABLE`, nunca una caída del proceso.
- Store ausente → `sourcePresent:false` y cero elementos (no es error). Sin `CURRENT` o
  ilegible → `STORAGE_SOURCE_UNREADABLE`.
- `prepare_import` lee las cookies (si se incluyen) y cada área incluida y selecciona con
  `select_web_storage` (protocolo, TDD) antes de aplicar nada: un error de lectura no deja
  efectos.

### Aplicación: espacio nuevo y siembra

- Se reutiliza la siembra de `state load`: Nautaz sirve `<origen>/__nautaz_state__` y aborta el
  resto de peticiones, escribe por DevTools `DOMStorage.setDOMStorageItem`, vuelve a
  `about:blank`, borra el historial (039) y restaura los hechos de navegación. Ninguna página del
  origen corre antes de que el almacenamiento esté puesto, así que la SPA arranca ya con la
  sesión.
- **Espacio nuevo**: con almacenamiento web, `import` exige un espacio sin navegaciones propias
  (`STORAGE_SPACE_NOT_FRESH`). Motivos: en un espacio usado la aplicación ya leyó su
  almacenamiento al arrancar (habría que recargar y aun así mezclar estado nuevo con el ya
  cargado), una pestaña viva del origen podría sobrescribir lo importado, y la siembra navega el
  espacio, lo que perdería la página del usuario. Las navegaciones de la propia siembra no cuentan
  (`Surface::seed_navigations_through`): se pueden hacer varias importaciones y un `state load` en
  el mismo espacio nuevo.
- Se descartó aplicar antes de crear el espacio («pre-commit»): el `RequestContext` del espacio
  es en memoria y solo existe con el espacio; no hay dónde escribir antes.
- Las claves sensibles se registran como secretos del espacio (se borran de toda salida
  posterior).

### Sesiones y `clear`

- La sesión de importación guarda las claves que escribió (`StorageItemKey{area, origin, key}`,
  nunca valores, fuera de la serialización). Una importación posterior que escribe la misma clave
  se la queda; reimportar la misma fuente reemplaza la sesión entera (cookies y almacenamiento),
  aunque el nuevo `include` sea distinto: hay que importar todo en una llamada.
- `clear session:ID` quita las cookies y, por DevTools, las claves de esa sesión. Medido con CEF
  154: en un espacio navegado `DOMStorage.removeDOMStorageItem` solo alcanza orígenes con un frame
  en el espacio. Las claves de otros orígenes quedan **pendientes** con la sesión
  (`failed`, `pendingOrigins`, `sessionsRemoved:[]`) y un segundo `clear` desde una página de ese
  origen termina. En un espacio todavía nuevo se borran por la siembra.

### Fixtures

- Nautaz no puede producirlas: cada espacio usa un `RequestContext` en memoria y CEF nunca
  escribe su `Local Storage` ni `Session Storage` (comprobado con `--profile` persistente: solo
  aparece el almacén vacío del contexto global). `scripts/make-webstorage-fixture.py` arranca el
  Google Chrome instalado en headless con un *user data dir* desechable, abre pestañas sobre
  servidores locales (`set.html` escribe `l:clave=valor` y `s:clave=valor`) y espera a que las
  claves estén en disco; exporta sin `LOCK`/`LOG`/`LOG.old`. El docstring del script tiene la orden
  exacta usada para `crates/nautaz-import/tests/fixtures/web-storage` (Chrome 158; solo valores
  sintéticos `nz-fixture-*`; 3 ficheros por almacén). La lectura de tablas comprimidas se prueba
  con un almacén compactado escrito por `rusty-leveldb`.

## Verificación (Linux, 2026-12-07)

- TDD (`cargo test --locked`): protocolo `storage_import.rs` y `cookies.rs` (r01–r06, r11:
  `include`, `origins`, normalización y pertenencia, sensibles, `overQuota`/`limit`, sesiones),
  `nautaz-import` `web_storage.rs` (r07–r10: Latin-1/UTF-16, metadatos, particionadas, varios
  *namespaces* y conflictos, fixtures reales de Chrome, tablas *snappy*, perfil sin cambios,
  almacén corrupto, todo leído antes de aplicar) e interfaces (mapeo MCP).
- `examples/e2e_s3_storage_import.py` 30/0/0 headless: capacidades, importación por defecto
  igual a la 017, página interna «signed in with tab session» sin pasar por `/login`, cookie
  enviada, `storage list/get` con redacción (`localStorage` y `sessionStorage`), `LOCK` tomado y
  bytes idénticos, `origins` con dos puertos, `clear` por sesión (clave propia de la página
  intacta, la otra sesión intacta, orígenes sin frame pendientes y terminados después),
  `STORAGE_SPACE_NOT_FRESH`, sitio sensible omitido y con `allowSensitive`, LevelDB corrupto sin
  efectos, `indexedDb` rechazado, perfil de un Chrome en marcha, MCP, sin tokens en respuestas,
  actividad, evidencia exportada, HAR ni el log `NAUTAZ_LOG=info`, sin copias temporales.
- Regresiones: ver el [índice de specs](../README.md) y el [CHANGELOG](../../CHANGELOG.md) de la 0.6.0.

## Fuera de alcance

- IndexedDB, Cache Storage y *service workers* del perfil.
- Almacenamiento particionado (iframes de terceros) y orígenes no HTTP(S).
- Windows y macOS (dependen de la 034, como la 017).
- Importar a un espacio ya navegado.
