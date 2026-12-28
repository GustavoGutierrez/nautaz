# Navegador Firefox en Nautaz — aviso

Este paquete contiene solo el adaptador de Nautaz para el navegador Firefox. Firefox no va dentro:
se descarga de Mozilla, sin modificar, y se guarda aparte en la carpeta de motores.

- Origen: la dirección, el tamaño y el SHA-256 del archivo de Mozilla están en `share/firefox.json`.
- Licencia: Mozilla Public License 2.0, <https://www.mozilla.org/MPL/2.0/>. Los avisos de todos los
  componentes de Firefox están dentro del propio navegador, en `about:license`.
- Código fuente: <https://archive.mozilla.org/pub/firefox/releases/>, en la carpeta `source/` de cada
  versión.
- Nautaz lo ejecuta con un perfil temporal propio, por WebDriver BiDi. No lee ni cambia el
  Firefox que ya tengas instalado ni sus perfiles.

Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not
affiliated with Mozilla.
