# Nautaz - Manual de marca

Versión 2.1 | 21 de octubre de 2026

Documento de identidad visual, marca y referencia de diseño para desarrollo de un espacio de navegación controlado por agentes.

![Firma principal](assets/nautaz-firma.svg)

![Símbolo Paso](assets/nautaz-simbolo.svg)

## Origen y significado

### Nautaz y su pronunciación

Nautaz es un nombre creado desde la raíz náutica con una z final distintiva. No es un acrónimo, una traducción griega ni una palabra con significado histórico atribuido por esta marca. Se escribe Nautaz, con N inicial, sin tildes. Nombre de producto: Nautaz Browser. CLI: nautaz. Pronunciación de marca: nau-TAZ; en Colombia la z final suena como s. En inglés se propone now-TAZ como aproximación, sin exigir un acento nativo.

### Navegación con propósito

La idea central es el navegante que observa, recibe una dirección y actúa. El agente representa a quien lleva el timón; el browser es el entorno de trabajo. No se atribuye autonomía ilimitada: las acciones dependen de instrucciones, permisos y capacidades implementadas.

### Una raíz caribeña elegida

La identidad se inspira en el río Magdalena, la costa del departamento del Magdalena y los canales de la Ciénaga Grande de Santa Marta, cerca de Ciénaga [1, 2]. Es una inspiración territorial del proyecto, no la etimología literal de Nautaz. El paisaje costero se traduce en color, espacio y dirección, sin decoración folclórica.

### Historia breve de marca

Nautaz lleva la idea del navegante a la web: un espacio donde tus agentes pueden observar páginas, seguir instrucciones y ejecutar recorridos. Su identidad mira al Caribe colombiano, a sus aguas conectadas y a la claridad necesaria para encontrar un rumbo.

### Del relato al producto

Canales: recorridos. Mosaicos: espacios de trabajo. Horizonte: orientación. Evidencias: visibilidad del resultado. El aislamiento es una propiedad de implementación; el relato visual no garantiza seguridad. El rendimiento se demuestra con métricas reproducibles.

## Posicionamiento y voz

### Qué es Nautaz Browser

Un navegador controlable por agentes de inteligencia artificial y automatización. Su workspace permite observar páginas, organizar sesiones aisladas en mosaico y consultar evidencias. La UI y el modo headless pertenecen a un mismo producto. Se dirige a desarrolladores, equipos de calidad y creadores de agentes.

### Promesa de marca

Dar visibilidad y control al trabajo del agente dentro del navegador. El producto debe sentirse directo, predecible y ágil. La identidad acompaña esa promesa sin afirmar funciones todavía no implementadas.

### Personalidad

Precisa, serena, competente y cercana. Su identidad caribeña aparece en el origen, el color y la idea de canales; no necesita folclor decorativo ni caricaturas. El equilibrio visual transmite confianza.

### Voz y mensajes

Usar verbos concretos: abrir, navegar, observar, ejecutar y capturar. Ejemplos: «Abre un espacio», «Captura guardada», «La página sigue cargando». Evitar «magia», «revolucionario», «100 % seguro» y cifras sin evidencia.

### Firma recomendada

Nautaz. Navega con propósito. Descriptor: El navegador que tus agentes pueden controlar. Versión internacional: The browser your agents can control. Escribir Browser como descriptor del producto, sin incorporarlo al símbolo. La firma es opcional y desaparece en tamaños pequeños.

## Fases de identidad y criterios de entrega

### 01 / Fundamento

Definir audiencia, tareas y promesa. Resultado: navegador para agentes, control visible y navegación con propósito. La inspiración caribeña aporta identidad sin limitar el mercado geográfico.

### 02 / Nombre y relato

Aplicar Nautaz y Nautaz Browser de forma consistente. Usar nau-TAZ como pronunciación de marca, nautaz como comando y un descriptor claro en las primeras comunicaciones. Verificación registral y prueba de dictado siguen pendientes.

### 03 / Exploración y selección

Comparar monograma, mosaico y canal abierto. La propuesta seleccionada es Paso: dos orillas curvas con terminales oblicuos delimitan un recorrido en espacio negativo. El signo funciona por su forma y no depende de reconocer una letra. Los bocetos no representan una prueba de preferencia con usuarios.

### 04 / Construcción y sistema

Fijar retícula, proporciones, colores planos, tipografía, variantes, zona de protección y tamaños. Resultado: maestros vectoriales, paleta y reglas para reproducir la identidad sin reinterpretaciones.

### 05 / Aplicación al producto

Trasladar el sistema a mosaicos, controles, estados, foco, evidencias, tema oscuro y cursor del agente. Resultado: tokens y patrones que pueden implementarse en una UI nativa o web sin alterar las páginas visitadas.

### 06 / Revisión y mantenimiento

Revisar composición del PDF, consistencia entre documentos, contraste calculado y exportaciones. Pendientes de producto: pruebas de uso, lector de pantalla y máscaras nativas en equipos reales. Actualizar documentos y recursos en una sola versión.

## Exploración del símbolo

### Tres rutas de boceto

A. Monograma: la N anterior se descartó por depender demasiado de una letra convencional. B. Mosaico: comunica espacios, pero su silueta es común en software. C. Paso: dos orillas con curvas controladas y cortes diagonales crean un canal abierto. Es la nueva dirección seleccionada.

### Criterio de selección

El signo combina curvas exteriores de acogida, interiores más cerrados y terminales oblicuos de dirección. Dos piezas con el mismo peso forman una unidad. El canal permanece abierto y el centro queda despejado. No se impone una lectura literal de N, barco o brújula.

### Estado de la propuesta

Es una propuesta vectorial inicial con reglas de uso. La exploración visual y las reducciones están incluidas; la distintividad legal y el reconocimiento con usuarios requieren validación independiente.

## Símbolo y construcción

### Paso: dos orillas, un recorrido

Dos piezas opuestas delimitan un paso diagonal. Cada una une un tramo horizontal y otro vertical mediante curvas; los extremos se cortan en diagonal para abrir entradas y salidas. La silueta sugiere un espacio controlado que puede recorrerse, con una referencia a canales costeros.

### Retícula maestra

Lienzo 100 × 100 unidades. Límites visibles x=18 a 82 e y=18 a 82: ocupación del 64 %. Grosor nominal: 16 unidades. La segunda pieza es una rotación exacta de 180 grados de la primera alrededor de (50,50). No dibujar una pieza distinta para cada lado.

### Geometría reproducible

Maestro SVG de la primera orilla: M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z. Duplicar con transform="rotate(180 50 50)". Los trazados son rellenos cerrados; el canal pertenece al fondo y debe quedar realmente transparente.

### Equilibrio óptico

La rotación de 180 grados iguala el peso de las dos orillas. Los encuentros curvos suavizan el bloque; los terminales afilados conservan dirección. Comprobar a tamaño real que las piezas no se fusionen. El signo necesita aire alrededor, sin agregar una flecha o un cursor al canal.

## Versiones y tamaños

### Sistema de firma

Símbolo Paso a la izquierda y Nautaz en Manrope Bold 700. Maestro horizontal de 100 unidades de altura: símbolo visible de 64 unidades; N tipográfica de 44; separación visible de 26. Alinear por centros ópticos. La firma principal incluye el nombre; el icono de aplicación utiliza solo el símbolo.

### Zona de protección

Definir u como 16 unidades de la retícula del símbolo. Reservar al menos 1u alrededor del símbolo visible y de la firma completa; otros elementos, bordes y textos permanecen fuera. En el icono de aplicación se aplica su zona segura específica.

### Reducciones

Símbolo aislado: mínimo 20 px de altura visible o 5 mm impreso. Firma: mínimo recomendado 120 px o 30 mm. A 16 px de lienzo, usar solo el símbolo: montantes de 2,56 px y canal abierto. Los PNG incluyen evaluación a escala real; realizar ajuste óptico si el empaquetador reduce o filtra el dibujo.

### Icono de aplicación

Fondo Abisal plano; símbolo Sal. En el maestro 100 × 100, el signo ocupa el 64 %, dejando 18 unidades de margen. El símbolo mantiene sus dos piezas y el canal toma el color de fondo. No incluir texto ni firma. Adaptar la máscara a cada sistema; no duplicar sombras ni esquinas del sistema operativo.

### Variantes

Positiva Abisal sobre Sal; negativa Sal sobre Abisal; monocroma negra sobre blanco y blanca sobre negro. No hay versión multicolor del símbolo. El nombre conserva la capitalización Nautaz.

## Paleta cromática

### Color con propósito

Abisal, azul petróleo profundo, es la firma; Sal crea espacio; Tinta sostiene la lectura. Canal identifica acciones. Bruma y Borde estructuran superficies. Arena introduce un acento cálido. La paleta interpreta mar, luz y costa; no pretende reproducir colores medidos de un lugar.

### Proporción orientativa

En piezas claras: 70 % Sal y Bruma, 20 % Tinta y Abisal, 8 % Canal, hasta 2 % Arena. Son pautas de composición, no cuotas rígidas. Las páginas visitadas conservan su propio color y no se tiñen con la marca.

### Producción

Los HEX son la referencia digital sRGB. Para imprenta, convertir con el perfil ICC del proveedor y aprobar una prueba física; no fijar CMYK universales ni equivalencias Pantone sin cotejo. Las superficies son siempre planas.

| Token | HEX sRGB | Uso |
|---|---|---|
| Abisal | #103E48 | Firma y superficies de marca |
| Canal | #236F7A | Acción e interacción |
| Bruma | #E7EEF0 | Superficie secundaria |
| Sal | #F6F8F7 | Fondo principal |
| Tinta | #172A30 | Texto |
| Arena | #D6AE60 | Acento cálido |
| Borde | #CBD7DB | Separadores |
| Error | #B23C35 | Error con etiqueta |
| Aviso | #855A16 | Advertencia con etiqueta |
| Info | #285F99 | Información con etiqueta |
## Contraste y accesibilidad

### Regla de lectura

Para texto normal exigir al menos 4,5:1; para texto grande, 3:1; para componentes e indicadores esenciales, 3:1 respecto del color adyacente [4]. Revisar también hover, focus, disabled y selección en el contexto final.

### Combinaciones aprobadas

Tinta sobre Sal para lectura; Abisal sobre Sal para titulares; Sal sobre Abisal o Canal para botones; Tinta sobre Arena para avisos destacados. Los resultados calculados se muestran en esta página.

### Uso restringido del acento

Arena sobre Sal no sirve para texto normal ni para un límite esencial de control. Usarlo como superficie con texto Tinta, o como detalle decorativo. El color nunca es el único portador de un estado.

### Acceso inclusivo

Acompañar estados con etiqueta e icono. Foco visible de 2 px, separación de 2 px y contraste revisado. En interfaz apuntar a objetivos de al menos 24 × 24 px, idealmente 32 o 40 px cuando el contexto lo permita. Respetar reduced-motion y navegación por teclado.


| Texto | Fondo | Contraste |
|---|---|---|
| Tinta | Sal | 13.96:1 |
| Abisal | Sal | 10.91:1 |
| Sal | Abisal | 10.91:1 |
| Canal | Sal | 5.43:1 |
| Tinta | Arena | 7.15:1 |
| Arena | Sal | 1.95:1 |
## Tipografía

### Familia principal: Manrope

Manrope ofrece construcción geométrica, aperturas claras y una presencia contemporánea sin ornamento. Se utiliza en la firma, titulares, navegación y cuerpo. Pesos: 400 para lectura, 600 para controles, 700 para títulos y logotipo. Evitar pesos 200 y 300 en texto pequeño.

### Escala de producto

Título de vista: 28/36 px, 700. Sección: 20/28, 700. Cuerpo: 14/22, 400. Control: 14/20, 600. Metadatos: 12/18, 400. Texto editorial: 16/26. Mantener líneas de lectura de aproximadamente 50 a 75 caracteres.

### Texto técnico

Para JSON, CLI, selectores y métricas usar ui-monospace, SFMono-Regular, Consolas o Liberation Mono, con respaldo monospace. Son alternativas del sistema: no redistribuir una fuente propietaria. Cifras tabulares cuando estén disponibles.

### Composición

Alineación izquierda; evitar justificación y mayúsculas prolongadas. No comprimir ni estirar letras. En la firma, tracking inicial 0; cualquier ajuste posterior exige revisar el conjunto y guardar un nuevo maestro.

### Licencia y distribución

Manrope se distribuye bajo SIL Open Font License 1.1 [3]. Permite uso comercial e inclusión en aplicaciones bajo sus condiciones. Conservar OFL.txt y los avisos al redistribuir. El paquete incluye la fuente original y sus instancias estáticas; cualquier modificación debe respetar nombres reservados y licencia.

## Aplicación a la interfaz

### El contenido es protagonista

La marca vive en el marco del workspace. Cada mosaico muestra la página sin barra de direcciones, menús ni pestañas del navegador. Los controles de la aplicación se sitúan fuera del viewport y no alteran las capturas de la página.

### Jerarquía del mosaico

Cabecera compacta por espacio: nombre, estado y acciones esenciales. Área central: viewport. Panel de inspección bajo demanda: recursos, consola, métricas y evidencias. Separar datos de página y controles de Nautaz.

### Estados inequívocos

Mostrar «Cargando», «DOM listo», «Carga completa», «Ejecutando», «En pausa» o «Error», con icono y texto. No equiparar network idle con fin universal de carga. Si se muestra ese criterio, nombrarlo expresamente.

### Sistema visual

Retícula base 4 px; espacios 4, 8, 12, 16, 24 y 32. Radios 6 px en controles y 10 px en paneles. Bordes de 1 px. Sombras solo cuando indiquen elevación real. Iconos de línea de una familia coherente; nunca usar el logo como botón de estado.

### Movimiento y cursor

Transiciones de controles entre 100 y 160 ms como objetivo de diseño, no como rendimiento medido. Cursor del agente visible dentro de su viewport; etiqueta opcional «Agente». Ocultarlo en capturas de evidencia salvo petición. El estado de grabación siempre incluye texto.

## Usos incorrectos y lenguaje visual

### Integridad del logo

No deformar, rotar el conjunto, recortar, desplazar una orilla o rellenar el canal. No convertir el signo en una N ni unir sus piezas. No añadir brújulas, cursores, ojos, robots u olas. Conservar las curvas y cortes del maestro; el símbolo no es un indicador de progreso.

### Tratamientos prohibidos

Sin degradados, biseles, volumen 3D, brillos, texturas dentro del símbolo o sombras decorativas. No colocar el logo sobre fotografías complejas ni usar Arena sobre Sal para la firma. No encerrar la firma completa dentro del icono.

### Gráfica complementaria

Usar canales geométricos derivados de la retícula como recursos secundarios, de baja frecuencia y fuera de áreas de lectura. Evitar circuitos, cerebros, destellos, hexágonos tecnológicos y patrones decorativos sin función.

### Fotografía e ilustración

Cuando se necesite contexto territorial, usar imágenes documentales con autoría y licencia verificadas. Evitar atribuir una localización a una imagen sintética. Para explicar el producto, preferir capturas reales y diagramas sencillos.

### Responsabilidad del relato

El origen natural expresa identidad, no certificación ambiental ni afiliación a autoridades. No publicar tasas de éxito, superioridad o tiempos de milisegundos sin metodología y resultados reproducibles.

## Referencia práctica para desarrollo

### Tokens semánticos, no colores sueltos

Centralizar valores en un módulo de tema. Usar nombres de función: background, surface, text, textMuted, action, border, focus y danger. Los nombres Abisal o Arena documentan la paleta; los componentes consumen roles semánticos. No duplicar HEX en cada vista. El archivo JSON y el CSS adjuntos sirven como punto de partida.

### Tema claro y oscuro

Claro: fondo Sal #F6F8F7, superficie #FFFFFF, texto Tinta #172A30, acción Canal #236F7A. Oscuro: fondo #101F25, superficie #192F37, texto #F6F8F7, texto secundario #B9CDD3, acción #91CFD7 con texto #101F25. Logotipo Sal. El tema afecta solo al marco de Nautaz. Medir contraste de todas las combinaciones finales.

### Componentes y estados

Cada botón requiere normal, hover, pressed, focus-visible, disabled y busy. Los campos añaden invalid y readonly. Usar un botón primario por grupo; acciones destructivas con etiqueta explícita. Un botón ocupado conserva su ancho y muestra progreso. Un tooltip amplía el significado de un icono, pero no sustituye su nombre accesible.

### Densidad y adaptación

Modo compacto para escritorio: controles de 32 px; modo cómodo: 40 px. No reducir el texto para encajar más mosaicos. Cuando falte espacio, reducir columnas y ofrecer foco de un solo espacio. Conservar el tamaño solicitado del viewport: escalar su representación debe mostrar el factor y transformar correctamente coordenadas del cursor.

### Rust y coherencia multiplataforma

Implementar un Theme tipado compartido por los componentes nativos. Convertir sRGB a los tipos de color de la biblioteca elegida; no asumir que los canales de 0 a 255 equivalen a luz lineal. Multiplicar medidas lógicas por el factor DPI al rasterizar. Cachear fuentes e iconos, evitar recargar SVG en cada frame y redibujar solo las regiones necesarias.

## Patrones de interacción y entrega

### El cursor del agente

Dibujarlo en la capa del viewport, separado del cursor del sistema. Transformar coordenadas según zoom, escala y scroll. Si una página está fuera de foco, no simular que tiene foco de teclado. Diferenciar el cursor con una pequeña etiqueta, además de color. Documentar si una captura incluye o excluye esa capa.

### Evidencia y retroalimentación

Una orden confirmada muestra resultado y destino: «Captura guardada · checkout.png». Un fallo explica el paso y una recuperación posible. Evitar notificaciones repetidas por cada recurso de red; agrupar eventos en un panel. Para procesos largos, mostrar progreso real o un estado indeterminado honesto.

### Exportaciones y firma

Distribuir SVG para símbolo y firma; PNG a 16, 20, 24, 32, 48, 64, 128, 256, 512 y 1024 px según uso. Crear ICO multirresolución e ICNS con las herramientas del empaquetador. No convertir un PNG pequeño a uno grande. En el logotipo de producción, convertir el texto a curvas conservando un maestro editable.

### Guía de revisión para cada entrega

Revisar a 100 % y 200 % de escala: logo sin recortes; textos legibles; foco visible; estados con etiqueta; contraste válido; mosaicos sin solapamientos; controles fuera de la página; fuentes sin saltos; reduced-motion respetado. Comprobar tema claro y oscuro y una vista de error, vacía y en carga.

### Alcance de esta referencia

Las reglas visuales son una base de implementación; no fijan la arquitectura del motor. La maqueta es conceptual. Los bocetos y tokens pueden evolucionar con pruebas de uso. Mantener el Markdown como fuente de consulta y actualizar PDF, activos y tokens en la misma versión.

## Entrega, validación y referencias

### Entregables

Manual PDF y Markdown completos; SVG del símbolo, inverso, icono y firma; PNG de evaluación; Manrope y licencia; tokens JSON y CSS; generador del manual. El PDF reúne fases de diseño, bocetos, retícula, reducciones, contraste y una maqueta de mosaico. Las imágenes del Markdown se incluyen en el paquete.

### Antes de publicar

Probar icono a 16, 20, 24, 32, 48 y 128 px sobre fondos claros y oscuros. Verificar exportaciones reales y máscaras por sistema. Revisar legibilidad, contraste, nombre en ambos idiomas y diferenciación frente a marcas cercanas. No se ha realizado una prueba de reconocimiento con usuarios ni una autorización registral.

### Gobierno de marca

Versión 2.1, 21 de octubre de 2026. Rediseño del símbolo: Paso sustituye al monograma de letra N. Se mantienen nombre, paleta marítima y tipografía. Responsable de aprobación: titular de Nautaz. El símbolo es una propuesta pendiente de aprobación visual. Registrar cambios y comprobar diferenciación de marca antes de publicar.

### Referencias consultadas

[1] Ramsar: Sistema Delta Estuarino del Río Magdalena, Ciénaga Grande de Santa Marta. https://www.ramsar.org/document/ramsar-advisory-mission-report-82-colombia-2016
[2] Parques Nacionales Naturales: SFF Ciénaga Grande de Santa Marta. https://www.parquesnacionales.gov.co/nuestros-parques/sff-cienaga-grande-de-santa-marta/
[3] Google Fonts: Manrope, OFL 1.1. https://github.com/google/fonts/tree/main/ofl/manrope
[4] W3C: WCAG 2.2. https://www.w3.org/TR/WCAG22/
Consulta: 21 de octubre de 2026. Las metáforas y decisiones visuales de este manual son propuestas de diseño, no afirmaciones de estas fuentes.


## Bocetos y archivos visuales

El PDF muestra las tres rutas, la retícula, las reducciones y una maqueta conceptual de interfaz. La geometría exacta del símbolo se documenta arriba y en los SVG adjuntos.
