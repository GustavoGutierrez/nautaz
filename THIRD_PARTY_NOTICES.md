# Avisos de terceros

Este fichero acompaña a los binarios de Nautaz compilados con la feature `recording` (F31). Sin esa feature no se enlaza ninguno de estos componentes. Los textos de licencia se reproducen literalmente, en inglés.

| Componente | Versión | Uso | Licencia |
|---|---|---|---|
| libvpx (WebM Project), vía el crate `shiguredo_libvpx` 2026.1.0 | v1.16.0, enlazado estático, símbolos renombrados a `shiguredo_vpx_*` | Encoder VP8/VP9 | BSD-3-Clause + concesión de patentes de Google (abajo). El crate envoltorio es Apache-2.0 |
| libwebm (WebM Project), incluido en `webm-sys` 2.2.1 | la copia que trae `webm-sys` 2.2.1 | Muxer WebM | BSD-3-Clause + concesión de patentes de Google (abajo) |
| `webm` / `webm-sys` | 2.2.1, sin modificar | Wrapper Rust/C++ de libwebm | MPL-2.0, copyleft por fichero. No modificamos sus ficheros; el código fuente está publicado en crates.io (`webm`, `webm-sys`) |
| `yuv` | 0.8.20 | Conversión BGRA→I420 | BSD-3-Clause OR Apache-2.0 |
| `ab_glyph` / `ab_glyph_rasterizer` / `owned_ttf_parser` / `ttf-parser` | 0.2.33 / 0.1.10 / 0.25.3 / 0.25.1 | Spec 019: rótulos de la capa de acciones de las grabaciones (con Manrope, OFL-1.1, ya incluida para la ventana) | Apache-2.0 (ab_glyph*), Apache-2.0 (owned_ttf_parser), MIT OR Apache-2.0 (ttf-parser) |

Notas:

- Spec 019: el MP4 (VP9) lo escribe un muxer propio de Nautaz (`nautaz-protocol/src/mp4.rs`), sin bibliotecas nuevas. El MP4 H.264 lo codifica el `ffmpeg` que el usuario tenga instalado, como proceso aparte: Nautaz no incluye, enlaza ni distribuye `ffmpeg` ni ningún codificador H.264; su licencia y las patentes del códec son las de la copia del usuario.
- libvpx incluye componentes de terceros propios (por ejemplo `third_party/libyuv`, BSD-3-Clause, y `third_party/x86inc`, ISC), cubiertos por los avisos de la distribución upstream de libvpx.
- Origen del binario de libvpx: en desarrollo local, `shiguredo_libvpx` descarga en `build.rs` un prebuilt de su release de GitHub. Su SHA256 se publica en ese mismo release y Nautaz no lo fija. Para CI/release queda pendiente compilar desde fuente (feature `source-build`, que requiere nasm y libclang) o vendorizar el `.a` con su hash fijado. Ver `docs/adr-grabacion-f31.md`.

## libvpx — LICENSE

```
Copyright (c) 2010, The WebM Project authors. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of Google, nor the WebM Project, nor the names
    of its contributors may be used to endorse or promote products
    derived from this software without specific prior written
    permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## libvpx — PATENTS

```
Additional IP Rights Grant (Patents)
------------------------------------

"These implementations" means the copyrightable works that implement the WebM
codecs distributed by Google as part of the WebM Project.

Google hereby grants to you a perpetual, worldwide, non-exclusive, no-charge,
royalty-free, irrevocable (except as stated in this section) patent license to
make, have made, use, offer to sell, sell, import, transfer, and otherwise
run, modify and propagate the contents of these implementations of WebM, where
such license applies only to those patent claims, both currently owned by
Google and acquired in the future, licensable by Google that are necessarily
infringed by these implementations of WebM. This grant does not include claims
that would be infringed only as a consequence of further modification of these
implementations. If you or your agent or exclusive licensee institute or order
or agree to the institution of patent litigation or any other patent
enforcement activity against any entity (including a cross-claim or
counterclaim in a lawsuit) alleging that any of these implementations of WebM
or any code incorporated within any of these implementations of WebM
constitute direct or contributory patent infringement, or inducement of
patent infringement, then any patent rights granted to you under this License
for these implementations of WebM shall terminate as of the date such
litigation is filed.
```

## libwebm — LICENSE

```
Copyright (c) 2010, Google Inc. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

  * Redistributions of source code must retain the above copyright
    notice, this list of conditions and the following disclaimer.

  * Redistributions in binary form must reproduce the above copyright
    notice, this list of conditions and the following disclaimer in
    the documentation and/or other materials provided with the
    distribution.

  * Neither the name of Google nor the names of its contributors may
    be used to endorse or promote products derived from this software
    without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
HOLDER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

## libwebm — PATENTS

```
Additional IP Rights Grant (Patents)
------------------------------------

"These implementations" means the copyrightable works that implement the WebM
codecs distributed by Google as part of the WebM Project.

Google hereby grants to you a perpetual, worldwide, non-exclusive, no-charge,
royalty-free, irrevocable (except as stated in this section) patent license to
make, have made, use, offer to sell, sell, import, transfer, and otherwise
run, modify and propagate the contents of these implementations of WebM, where
such license applies only to those patent claims, both currently owned by
Google and acquired in the future, licensable by Google that are necessarily
infringed by these implementations of WebM. This grant does not include claims
that would be infringed only as a consequence of further modification of these
implementations. If you or your agent or exclusive licensee institute or order
or agree to the institution of patent litigation or any other patent
enforcement activity against any entity (including a cross-claim or
counterclaim in a lawsuit) alleging that any of these implementations of WebM
or any code incorporated within any of these implementations of WebM
constitute direct or contributory patent infringement, or inducement of
patent infringement, then any patent rights granted to you under this License
for these implementations of WebM shall terminate as of the date such
litigation is filed.
```

## Canopy Ruler — LICENSE

Las herramientas `canopy` (spec 015) son un port de la extensión Canopy Ruler, y la ventana muestra su logo (`crates/nautaz-desktop/assets/canopy-ruler-128.png`) en «Acerca de». Aplica a todos los binarios con motor o con ventana (`cef-engine`/`desktop`/`window`), no solo a `recording`.

```
MIT License

Copyright (c) 2025 Gustavo Gutiérrez

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## Navegador Firefox (spec 047)

Nautaz no incluye ni redistribuye Firefox. Si el usuario lo pide, `nautaz engines install firefox` lo descarga de Mozilla (`archive.mozilla.org`), sin modificar, y lo ejecuta en un proceso aparte. Su licencia es la [Mozilla Public License 2.0](https://www.mozilla.org/MPL/2.0/); los avisos de sus componentes están en `about:license`, dentro del propio navegador, y su código fuente en <https://archive.mozilla.org/pub/firefox/releases/>. El adaptador `nautaz-firefox-executor` es de Nautaz y lleva su propio informe de licencias; descomprime el archivo de Mozilla `lzma-rust2` (Apache-2.0).

Firefox is a trademark of the Mozilla Foundation in the U.S. and other countries; Nautaz is not affiliated with Mozilla.

## SQLite y crates de la spec 017

`cookies import` (spec 017; también va en el ejecutable base sin motor) lee el almacén de cookies de los navegadores con `rusqlite` 0.43 y su SQLite empaquetado (`libsqlite3-sys` 0.40, feature `bundled`). SQLite es de dominio público (<https://sqlite.org/copyright.html>); `rusqlite`/`libsqlite3-sys` son MIT. El descifrado usa `aes`, `cbc`, `pbkdf2`, `hmac`, `sha1` y `sha2` (RustCrypto, MIT OR Apache-2.0) y el Secret Service se consulta con `zbus` 6 (MIT). El informe de licencias completo lo genera `scripts/third_party.py`.
