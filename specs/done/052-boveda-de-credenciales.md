# 052 — Bóveda de credenciales con inicio de sesión por nombre

> **Estado:** done — 2026-12-11 — Todos los criterios con evidencia, incluida la prueba con el Secret Service real autorizada por el usuario. Iniciada por el usuario; decisiones tomadas con las propuestas de la propia spec (D1 sí con política y origen, D2 sin guardado automático, D3 fuera). Rama `credentials-052`.
>
> **Evidencia (2026-12-11).** Fases A y B (almacén, CLI, `login`/`fill {credential}`, TOTP, política, plan, MCP, Gherkin, evidencia y actividad): `e2e_s3_credentials052.py` 49/0/0 headless con el llavero de prueba; `e2e_s2_mcp.py --headless` 128/128. Fase C (C03, C13 en la ventana): sección «Credenciales» de Ajustes (lista sin valores con orígenes, TOTP, receta y último uso; alta y edición con contraseña y secreto TOTP enmascarados que la edición deja como estaban salvo que se escriba otro; «Quitar el TOTP»; receta solo por la CLI `--recipe-file`, con una nota; borrado con confirmación en línea; `CREDENTIALS_UNAVAILABLE` con su motivo), escrita en el proceso como la CLI (hilo `nautaz-credentials`, nunca por el socket ni MCP; el texto escrito se borra con `zeroize` al guardar o cancelar, junto con el estado de los campos de egui); «Permitir iniciar sesión con credenciales» en el menú «…» del espacio (`policy credentials`, `source:"ui"`); chip «Sesión: <nombre>» («Sin verificar: …» si no se verificó) y fila «Inicio de sesión» en «Actividad». `credentials_model.rs` puro con TDD; `e2e_s3_credentials_ui.py` 32/0 en DP-0 (alta, datos no válidos explicados, edición que conserva la contraseña —el `login` posterior lo prueba—, borrado con confirmación, permiso desde el menú, chip, actividad, bóveda sin clave, ningún valor en respuestas ni en el registro), capturas claro/oscuro ES/EN revisadas; regresiones `e2e_s3_session_ui.py` 33/0 y `e2e_s3_supervision_ui.py` 35/0 en DP-0. `cargo test --locked` 1239 + 248 `nautaz-desktop`; clippy `-D warnings` limpio (`--features desktop,recording` y crates tocados). Secret Service real (autorizado por el usuario, 2026-12-11): `NAUTAZ_E2E_REAL_KEYRING=1 e2e_s3_credentials052.py` 49/0/0; la clave de la bóveda se deriva (HKDF) de la clave de estado del usuario, que se lee y nunca se cambia ni se borra; la bóveda de prueba vive en la carpeta aislada.

## Problema

Hoy un agente solo puede iniciar sesión en un sitio de prueba de cuatro maneras, y ninguna sirve
para el caso más común («entra a staging como admin»):

| Vía | Dónde | Limitación |
| --- | --- | --- |
| Variable sensible de `plan` (`password`, `token`…) | `crates/nautaz-protocol/src/observe.rs` (`SecretValues`, ≤ 32 valores de ≤ 4096 bytes por espacio) | El valor pasa por el contexto del modelo: el usuario se lo tiene que dar, y la skill pide no repetirlo. Nautaz lo redacta en las salidas, pero el modelo ya lo vio. |
| Gherkin con `--secret`/`NAUTAZ_SECRET_<NAME>` | `crates/nautaz-interfaces/src/gherkin_runner.rs` | El valor no entra en el contexto, pero solo vale dentro de un `.feature` y exige que el usuario lo ponga en su entorno antes de cada ejecución. |
| Importar la sesión del navegador (`cookies import`) | specs 017 y 040 | No sirve para cuentas de prueba que el usuario no tiene abiertas, y falla con sesiones ligadas al dispositivo (Cloudflare) o que el proveedor revoca (Google). |
| Perfil de QA persistente (`profiles`) | spec 042-B | Guarda la sesión ya iniciada, pero alguien tiene que iniciarla la primera vez y cada vez que caduca. |

agent-browser ofrece una bóveda local cifrada con inicio de sesión por nombre (`auth save` /
`auth login`). Nautaz tiene casi todas las piezas para hacerlo con más garantías:
- un cifrado AES-256-GCM con la clave en el Secret Service (`crates/nautaz-import/src/state_key.rs`,
  trait `StateKeyStore`, spec 033);
- la redacción por valor en toda salida (`SecretValues`);
- refs y localizadores para encontrar los campos (specs 007, 023 y 025);
- la procedencia de cada petición (spec 042-B).

## Objetivo

Que un agente pueda iniciar sesión pidiendo una credencial por su nombre, sin ver nunca el valor:

```json
{"method":"login","params":{"space":"SP","credential":"staging-admin"}}
```

Nautaz busca la credencial, comprueba que la página está en uno de sus orígenes, rellena el
formulario desde dentro, verifica que el inicio de sesión funcionó y devuelve solo el resultado.
El usuario guarda la credencial una vez, desde la CLI o la ventana, nunca a través del agente.

## Alcance / no alcance

Dentro:

- Almacén cifrado de credenciales con nombre, ligado a orígenes.
- Gestión solo por el usuario: CLI y sección «Credenciales» de Ajustes.
- Comando `login` y relleno por nombre (`fill {credential, field}`) en el protocolo, `plan`, MCP y Gherkin.
- Códigos TOTP (RFC 6238) opcionales para cuentas de prueba con segundo factor.
- Redacción, evidencia, actividad y documentación (skill y web).

Fuera:

- Leer o importar contraseñas guardadas en el navegador del usuario. Sería otro nivel de riesgo y
  otra spec.
- Sincronizar la bóveda entre máquinas o equipos, y usar gestores externos (1Password, Bitwarden).
  Se evaluará aparte (D3).
- Resolver CAPTCHAs, saltar verificaciones o automatizar el segundo factor por SMS o correo.
- Windows y macOS: el almacén de claves del sistema llega con la 034 (D-STATEKEY); hasta entonces
  `CREDENTIALS_UNAVAILABLE` con su motivo, como `state encrypt`.

## Requisitos

### Almacén

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| C01 | Cada credencial tiene un nombre (`[a-z0-9-]`, ≤ 64 caracteres), una lista obligatoria de orígenes (`https://staging.example.com`, `http://localhost:4200`), un usuario, una contraseña, un secreto TOTP opcional, una receta de inicio de sesión opcional (C05) y una nota. | La validación rechaza nombres inválidos, orígenes que no sean HTTP(S) o comodines más amplios que un subdominio (`https://*.example.com` sí, `*` no). |
| C02 | Archivo `<config>/credentials.json` 0600, escritura atómica, cifrado entero con AES-256-GCM y la clave por usuario del Secret Service, reutilizando `state_key.rs`. Sin llavero: `CREDENTIALS_UNAVAILABLE` con `reason`, nunca texto plano. | Con el llavero de prueba (`NAUTAZ_TEST_STATE_KEYRING`), el archivo no contiene ningún valor en claro; borrar la clave lo deja ilegible con un error claro. |
| C03 | Solo el usuario gestiona la bóveda: `nautaz credentials add\|edit\|remove\|list` en la CLI (la contraseña se pide por el terminal sin eco, o con `--password-stdin`) y la sección «Credenciales» de Ajustes. Nada de esto existe por el socket para clientes MCP ni en `plan`. | TDD: las acciones de escritura no son comandos del daemon accesibles por MCP; `list` nunca devuelve usuario, contraseña ni TOTP en ningún canal. |
| C04 | `credentials list` (también por MCP, solo lectura) da nombre, orígenes, si tiene TOTP y receta, y el último uso, para que el agente sepa qué puede pedir. | Ningún valor aparece en la respuesta, en `status` ni en la evidencia. |

### Inicio de sesión

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| C05 | Receta de inicio de sesión: localizadores del campo de usuario, de la contraseña, del botón de enviar y una condición de éxito (`url`, `text` o `expect`). Si no hay receta, detección del formulario: un `input[type=password]` visible y su campo de usuario anterior (`autocomplete="username"`, `email`, o el texto previo). | Fixture con formulario de una página y con formulario en dos pasos (usuario, luego contraseña): ambos funcionan con receta; el de una página también sin ella. Si la detección es ambigua, devuelve `LOGIN_FORM_AMBIGUOUS` con los candidatos y no rellena nada. |
| C06 | **Ligado al origen.** `login` y `fill {credential}` solo actúan si el documento del frame donde está el campo tiene un origen de la credencial. Los iframes de otro origen solo valen si ese origen está en la lista. | Un `fill` de la credencial de `staging.example.com` en `attacker.test`, o en un iframe ajeno dentro de staging, da `CREDENTIAL_ORIGIN_MISMATCH` sin escribir nada. Es la defensa frente a un sitio que intente, por inyección de prompts, que el agente le entregue la contraseña. |
| C07 | El valor se escribe desde el motor (el mismo camino que `fill`) y se registra en `SecretValues` del espacio antes de escribirse, de modo que cualquier eco posterior (consola, recursos, `text`, `html`, capturas de evidencia con el campo) queda redactado. | Batería de redacción de la 044-B: ningún valor en las respuestas, en `status`, en la evidencia exportada, en los informes ni en el runner (crudo, URL, JSON, base64). |
| C08 | `login` devuelve `{credential, origin, steps, verified, url}`. `verified:true` solo si la condición de éxito se cumple; si no, `LOGIN_NOT_VERIFIED` con la URL y el texto visible de error de la página (redactado), sin reintentar. | Una contraseña incorrecta en la fixture da `LOGIN_NOT_VERIFIED` con el mensaje de error de la página. |
| C09 | TOTP: `fill {credential, field:"totp"}` o el paso de la receta calcula el código del momento (RFC 6238, SHA-1, 6 dígitos y 30 s por defecto, configurables) y lo escribe igual que la contraseña. | TDD con los vectores de prueba del RFC 6238; E2E con una fixture que valida TOTP. |
| C10 | `login` necesita lease y una política por espacio, `policy credentials:"allow"`, apagada por defecto, que solo el usuario activa (CLI o ventana), como `evaluate`. | Sin la política: `POLICY_DENY`, sin buscar la credencial. |

### Integración

| ID | Requerimiento | Criterio de aceptación |
| --- | --- | --- |
| C11 | Pasos de plan `login` y `fill` con `credential`; MCP `act` `login` y `inspect` `credentials list`. | Catálogo MCP dentro del tope vigente (spec 021). |
| C12 | Gherkin: «Given I am logged in as {string}» / «Dado que inicié sesión como {string}» y «I fill {string} with credential {string}» en el registro (spec 025), con `--dry-run`, `--list-steps` y `suggest`. | `e2e` Gherkin con la fixture; `promote` (044-B) convierte un `login` de la sesión en ese paso. |
| C13 | Evidencia y actividad registran `login` con el nombre de la credencial, el origen y el resultado, nunca valores. La ventana muestra un distintivo «Sesión: staging-admin» en el panel (como el chip de la spec 018) y el uso en «Actividad». | Capturas revisadas en claro y oscuro. |

## Decisiones

Tomadas al iniciar (2026-12-11), con la propuesta de cada una:

- **D1**: un agente por MCP puede pedir `login`, solo con `policy credentials:"allow"` activada por el usuario y ligado al origen (C06); sin restricción por etiqueta de cliente.
- **D2**: sin guardado automático en un perfil de QA; se documenta la receta de combinarlos.
- **D3**: gestores externos fuera de esta spec.

### Opciones consideradas

- **D1. ¿Puede un agente por MCP pedir `login`?** Propuesta: sí, solo con la política C10 que activa
  el usuario y ligada al origen (C06). La etiqueta del cliente nunca es autoridad (spec 042-B), así
  que no se restringe por agente.
- **D2. Sesiones resultantes.** Tras un `login`, ¿se guarda la sesión en un perfil de QA
  (`space.create {profile}`) para no repetir el formulario? Propuesta: no de forma automática; se
  documenta la receta de combinarlos.
- **D3. Gestores externos.** Leer de 1Password o Bitwarden por sus CLIs en lugar del archivo
  propio. Fuera de esta spec; se mide la demanda.

## TDD

Casos que deben fallar primero (`nautaz-protocol` y `nautaz-import`):

1. C01: validación de nombre, orígenes, comodines y receta.
2. C02: el archivo sellado no contiene valores en claro; descifrado con la clave correcta;
   `CREDENTIALS_UNAVAILABLE` sin llavero; manipulación detectada por GCM.
3. C03/C04: ninguna acción de escritura es alcanzable por MCP o `plan`; `list` sin valores.
4. C05: detección del formulario (una página, dos pasos, ambiguo).
5. C06: coincidencia de origen exacta, por subdominio y rechazo de iframes ajenos y de esquemas
   distintos (`http` frente a `https`).
6. C07: el valor entra en `SecretValues` antes de escribirse.
7. C09: vectores de prueba de RFC 6238.
8. C10: política apagada por defecto y `POLICY_DENY`.

## Evidencia esperada

- `cargo test --locked` en verde; `scripts/audit.sh` limpio (TOTP con `ring`, que ya está en el
  árbol, sin crates nuevos si es posible).
- E2E `examples/e2e_s3_credentials052.py` headless con el llavero de prueba: alta por la CLI,
  `login` correcto y verificado, contraseña incorrecta, origen ajeno y iframe ajeno rechazados,
  formulario en dos pasos, TOTP, política apagada, MCP, Gherkin y batería de redacción.
- E2E de ventana: sección «Credenciales» de Ajustes (alta, edición, borrado con confirmación) y
  distintivo del panel, con capturas revisadas.
- Prueba con el Secret Service real (`NAUTAZ_E2E_REAL_KEYRING=1`), sin tocar la clave real del usuario.

## Dependencias y riesgos

- **Dependencias:** 033 (clave en el Secret Service), 007/023/025 (refs, localizadores, Gherkin),
  042-B (procedencia, Ajustes), 044 (evidencia y redacción), 034 para Windows y macOS.
- **Riesgo principal: exfiltración por inyección de prompts.** Una página puede pedir al agente que
  rellene la contraseña en otro sitio. C06 lo impide en el motor, no en las instrucciones del agente.
- **Superficie nueva de secretos.** Un archivo cifrado con contraseñas reales es un objetivo. Solo
  se guardan cuentas de prueba o de staging, y la documentación lo dice; el archivo nunca se poda
  ni se exporta.
- **Formularios reales variados.** Los inicios de sesión con SSO, redirecciones a otro dominio o
  widgets propios necesitan receta; la detección automática solo cubre el caso simple, y falla
  sin rellenar cuando duda.
