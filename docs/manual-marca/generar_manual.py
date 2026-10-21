from pathlib import Path
from fontTools.ttLib import TTFont as FT
from fontTools.varLib.instancer import instantiateVariableFont
from reportlab.pdfgen import canvas
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.ttfonts import TTFont
from reportlab.lib.colors import HexColor, Color
from reportlab.platypus import Paragraph
from reportlab.lib.styles import ParagraphStyle
import math, json, zipfile
P=Path('/workspace/scratch/5f2fdbcec9e9/nautaz'); A=P/'assets'
for weight,name in [(400,'Regular'),(600,'SemiBold'),(700,'Bold')]:
 f=instantiateVariableFont(FT(A/'Manrope.ttf'),{'wght':weight},inplace=False); f['name'].setName('Manrope-'+name,6,3,1,0x409); f['name'].setName('Manrope '+name,4,3,1,0x409); f.save(A/f'Manrope-{name}.ttf'); pdfmetrics.registerFont(TTFont(name,str(A/f'Manrope-{name}.ttf')))
COL={'Abisal':'103E48','Canal':'236F7A','Bruma':'E7EEF0','Sal':'F6F8F7','Tinta':'172A30','Arena':'D6AE60','Borde':'CBD7DB','Error':'B23C35','Aviso':'855A16','Info':'285F99'}
shore='M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z'
shape=f'<path d="{shore}"/><path d="{shore}" transform="rotate(180 50 50)"/>'
for name,ink,bg in [('simbolo','103E48',None),('simbolo-inverso','F6F8F7',None),('icono','F6F8F7','103E48')]:
 rect=f'<rect width="100" height="100" rx="20" fill="#{bg}"/>' if bg else ''
 (A/f'nautaz-{name}.svg').write_text(f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" role="img" aria-label="Nautaz">{rect}<g fill="#{ink}">{shape}</g></svg>')
def lum(h):
 rgb=[int(h[i:i+2],16)/255 for i in (0,2,4)];v=[x/12.92 if x<=.04045 else ((x+.055)/1.055)**2.4 for x in rgb];return sum(x*w for x,w in zip(v,[.2126,.7152,.0722]))
def contrast(a,b):
 a,b=sorted([lum(COL[a]),lum(COL[b])]);return (b+.05)/(a+.05)
pairs=[('Tinta','Sal'),('Abisal','Sal'),('Sal','Abisal'),('Canal','Sal'),('Tinta','Arena'),('Arena','Sal')]
sections=[('Origen y significado',
  [('Nautaz y su pronunciación',
    'Nautaz es un nombre creado desde la raíz náutica con una z final distintiva. No es un acrónimo, una '
    'traducción griega ni una palabra con significado histórico atribuido por esta marca. Se escribe Nautaz, '
    'con N inicial, sin tildes. Nombre de producto: Nautaz Browser. CLI: nautaz. Pronunciación de marca: '
    'nau-TAZ; en Colombia la z final suena como s. En inglés se propone now-TAZ como aproximación, sin '
    'exigir un acento nativo.'),
   ('Navegación con propósito',
    'La idea central es el navegante que observa, recibe una dirección y actúa. El agente representa a quien '
    'lleva el timón; el browser es el entorno de trabajo. No se atribuye autonomía ilimitada: las acciones '
    'dependen de instrucciones, permisos y capacidades implementadas.'),
   ('Una raíz caribeña elegida',
    'La identidad se inspira en el río Magdalena, la costa del departamento del Magdalena y los canales de '
    'la Ciénaga Grande de Santa Marta, cerca de Ciénaga [1, 2]. Es una inspiración territorial del proyecto, '
    'no la etimología literal de Nautaz. El paisaje costero se traduce en color, espacio y dirección, sin '
    'decoración folclórica.'),
   ('Historia breve de marca',
    'Nautaz lleva la idea del navegante a la web: un espacio donde tus agentes pueden observar páginas, '
    'seguir instrucciones y ejecutar recorridos. Su identidad mira al Caribe colombiano, a sus aguas '
    'conectadas y a la claridad necesaria para encontrar un rumbo.'),
   ('Del relato al producto',
    'Canales: recorridos. Mosaicos: espacios de trabajo. Horizonte: orientación. Evidencias: visibilidad del '
    'resultado. El aislamiento es una propiedad de implementación; el relato visual no garantiza seguridad. '
    'El rendimiento se demuestra con métricas reproducibles.')]),
 ('Posicionamiento y voz',
  [('Qué es Nautaz Browser',
    'Un navegador controlable por agentes de inteligencia artificial y automatización. Su workspace permite '
    'observar páginas, organizar sesiones aisladas en mosaico y consultar evidencias. La UI y el modo '
    'headless pertenecen a un mismo producto. Se dirige a desarrolladores, equipos de calidad y creadores de '
    'agentes.'),
   ('Promesa de marca',
    'Dar visibilidad y control al trabajo del agente dentro del navegador. El producto debe sentirse '
    'directo, predecible y ágil. La identidad acompaña esa promesa sin afirmar funciones todavía no '
    'implementadas.'),
   ('Personalidad',
    'Precisa, serena, competente y cercana. Su identidad caribeña aparece en el origen, el color y la idea '
    'de canales; no necesita folclor decorativo ni caricaturas. El equilibrio visual transmite confianza.'),
   ('Voz y mensajes',
    'Usar verbos concretos: abrir, navegar, observar, ejecutar y capturar. Ejemplos: «Abre un espacio», '
    '«Captura guardada», «La página sigue cargando». Evitar «magia», «revolucionario», «100 % seguro» y '
    'cifras sin evidencia.'),
   ('Firma recomendada',
    'Nautaz. Navega con propósito. Descriptor: El navegador que tus agentes pueden controlar. Versión '
    'internacional: The browser your agents can control. Escribir Browser como descriptor del producto, sin '
    'incorporarlo al símbolo. La firma es opcional y desaparece en tamaños pequeños.')]),
 ('Fases de identidad y criterios de entrega',
  [('01 / Fundamento',
    'Definir audiencia, tareas y promesa. Resultado: navegador para agentes, control visible y navegación '
    'con propósito. La inspiración caribeña aporta identidad sin limitar el mercado geográfico.'),
   ('02 / Nombre y relato',
    'Aplicar Nautaz y Nautaz Browser de forma consistente. Usar nau-TAZ como pronunciación de marca, nautaz '
    'como comando y un descriptor claro en las primeras comunicaciones. Verificación registral y prueba de '
    'dictado siguen pendientes.'),
   ('03 / Exploración y selección',
    'Comparar monograma, mosaico y canal abierto. La propuesta seleccionada es Paso: dos orillas curvas con '
    'terminales oblicuos delimitan un recorrido en espacio negativo. El signo funciona por su forma y no '
    'depende de reconocer una letra. Los bocetos no representan una prueba de preferencia con usuarios.'),
   ('04 / Construcción y sistema',
    'Fijar retícula, proporciones, colores planos, tipografía, variantes, zona de protección y tamaños. '
    'Resultado: maestros vectoriales, paleta y reglas para reproducir la identidad sin reinterpretaciones.'),
   ('05 / Aplicación al producto',
    'Trasladar el sistema a mosaicos, controles, estados, foco, evidencias, tema oscuro y cursor del agente. '
    'Resultado: tokens y patrones que pueden implementarse en una UI nativa o web sin alterar las páginas '
    'visitadas.'),
   ('06 / Revisión y mantenimiento',
    'Revisar composición del PDF, consistencia entre documentos, contraste calculado y exportaciones. '
    'Pendientes de producto: pruebas de uso, lector de pantalla y máscaras nativas en equipos reales. '
    'Actualizar documentos y recursos en una sola versión.')]),
 ('Exploración del símbolo',
  [('Tres rutas de boceto',
    'A. Monograma: la N anterior se descartó por depender demasiado de una letra convencional. B. Mosaico: '
    'comunica espacios, pero su silueta es común en software. C. Paso: dos orillas con curvas controladas y '
    'cortes diagonales crean un canal abierto. Es la nueva dirección seleccionada.'),
   ('Criterio de selección',
    'El signo combina curvas exteriores de acogida, interiores más cerrados y terminales oblicuos de '
    'dirección. Dos piezas con el mismo peso forman una unidad. El canal permanece abierto y el centro queda '
    'despejado. No se impone una lectura literal de N, barco o brújula.'),
   ('Estado de la propuesta',
    'Es una propuesta vectorial inicial con reglas de uso. La exploración visual y las reducciones están '
    'incluidas; la distintividad legal y el reconocimiento con usuarios requieren validación '
    'independiente.')]),
 ('Símbolo y construcción',
  [('Paso: dos orillas, un recorrido',
    'Dos piezas opuestas delimitan un paso diagonal. Cada una une un tramo horizontal y otro vertical '
    'mediante curvas; los extremos se cortan en diagonal para abrir entradas y salidas. La silueta sugiere '
    'un espacio controlado que puede recorrerse, con una referencia a canales costeros.'),
   ('Retícula maestra',
    'Lienzo 100 × 100 unidades. Límites visibles x=18 a 82 e y=18 a 82: ocupación del 64 %. Grosor nominal: '
    '16 unidades. La segunda pieza es una rotación exacta de 180 grados de la primera alrededor de (50,50). '
    'No dibujar una pieza distinta para cada lado.'),
   ('Geometría reproducible',
    'Maestro SVG de la primera orilla: M18 70 V36 Q18 18 36 18 H70 L58 34 H44 Q34 34 34 44 V58 Z. Duplicar '
    'con transform="rotate(180 50 50)". Los trazados son rellenos cerrados; el canal pertenece al fondo y '
    'debe quedar realmente transparente.'),
   ('Equilibrio óptico',
    'La rotación de 180 grados iguala el peso de las dos orillas. Los encuentros curvos suavizan el bloque; '
    'los terminales afilados conservan dirección. Comprobar a tamaño real que las piezas no se fusionen. El '
    'signo necesita aire alrededor, sin agregar una flecha o un cursor al canal.')]),
 ('Versiones y tamaños',
  [('Sistema de firma',
    'Símbolo Paso a la izquierda y Nautaz en Manrope Bold 700. Maestro horizontal de 100 unidades de altura: '
    'símbolo visible de 64 unidades; N tipográfica de 44; separación visible de 26. Alinear por centros '
    'ópticos. La firma principal incluye el nombre; el icono de aplicación utiliza solo el símbolo.'),
   ('Zona de protección',
    'Definir u como 16 unidades de la retícula del símbolo. Reservar al menos 1u alrededor del símbolo '
    'visible y de la firma completa; otros elementos, bordes y textos permanecen fuera. En el icono de '
    'aplicación se aplica su zona segura específica.'),
   ('Reducciones',
    'Símbolo aislado: mínimo 20 px de altura visible o 5 mm impreso. Firma: mínimo recomendado 120 px o 30 '
    'mm. A 16 px de lienzo, usar solo el símbolo: montantes de 2,56 px y canal abierto. Los PNG incluyen '
    'evaluación a escala real; realizar ajuste óptico si el empaquetador reduce o filtra el dibujo.'),
   ('Icono de aplicación',
    'Fondo Abisal plano; símbolo Sal. En el maestro 100 × 100, el signo ocupa el 64 %, dejando 18 unidades '
    'de margen. El símbolo mantiene sus dos piezas y el canal toma el color de fondo. No incluir texto ni '
    'firma. Adaptar la máscara a cada sistema; no duplicar sombras ni esquinas del sistema operativo.'),
   ('Variantes',
    'Positiva Abisal sobre Sal; negativa Sal sobre Abisal; monocroma negra sobre blanco y blanca sobre '
    'negro. No hay versión multicolor del símbolo. El nombre conserva la capitalización Nautaz.')]),
 ('Paleta cromática',
  [('Color con propósito',
    'Abisal, azul petróleo profundo, es la firma; Sal crea espacio; Tinta sostiene la lectura. Canal '
    'identifica acciones. Bruma y Borde estructuran superficies. Arena introduce un acento cálido. La paleta '
    'interpreta mar, luz y costa; no pretende reproducir colores medidos de un lugar.'),
   ('Proporción orientativa',
    'En piezas claras: 70 % Sal y Bruma, 20 % Tinta y Abisal, 8 % Canal, hasta 2 % Arena. Son pautas de '
    'composición, no cuotas rígidas. Las páginas visitadas conservan su propio color y no se tiñen con la '
    'marca.'),
   ('Producción',
    'Los HEX son la referencia digital sRGB. Para imprenta, convertir con el perfil ICC del proveedor y '
    'aprobar una prueba física; no fijar CMYK universales ni equivalencias Pantone sin cotejo. Las '
    'superficies son siempre planas.')]),
 ('Contraste y accesibilidad',
  [('Regla de lectura',
    'Para texto normal exigir al menos 4,5:1; para texto grande, 3:1; para componentes e indicadores '
    'esenciales, 3:1 respecto del color adyacente [4]. Revisar también hover, focus, disabled y selección en '
    'el contexto final.'),
   ('Combinaciones aprobadas',
    'Tinta sobre Sal para lectura; Abisal sobre Sal para titulares; Sal sobre Abisal o Canal para botones; '
    'Tinta sobre Arena para avisos destacados. Los resultados calculados se muestran en esta página.'),
   ('Uso restringido del acento',
    'Arena sobre Sal no sirve para texto normal ni para un límite esencial de control. Usarlo como '
    'superficie con texto Tinta, o como detalle decorativo. El color nunca es el único portador de un '
    'estado.'),
   ('Acceso inclusivo',
    'Acompañar estados con etiqueta e icono. Foco visible de 2 px, separación de 2 px y contraste revisado. '
    'En interfaz apuntar a objetivos de al menos 24 × 24 px, idealmente 32 o 40 px cuando el contexto lo '
    'permita. Respetar reduced-motion y navegación por teclado.')]),
 ('Tipografía',
  [('Familia principal: Manrope',
    'Manrope ofrece construcción geométrica, aperturas claras y una presencia contemporánea sin ornamento. '
    'Se utiliza en la firma, titulares, navegación y cuerpo. Pesos: 400 para lectura, 600 para controles, '
    '700 para títulos y logotipo. Evitar pesos 200 y 300 en texto pequeño.'),
   ('Escala de producto',
    'Título de vista: 28/36 px, 700. Sección: 20/28, 700. Cuerpo: 14/22, 400. Control: 14/20, 600. '
    'Metadatos: 12/18, 400. Texto editorial: 16/26. Mantener líneas de lectura de aproximadamente 50 a 75 '
    'caracteres.'),
   ('Texto técnico',
    'Para JSON, CLI, selectores y métricas usar ui-monospace, SFMono-Regular, Consolas o Liberation Mono, '
    'con respaldo monospace. Son alternativas del sistema: no redistribuir una fuente propietaria. Cifras '
    'tabulares cuando estén disponibles.'),
   ('Composición',
    'Alineación izquierda; evitar justificación y mayúsculas prolongadas. No comprimir ni estirar letras. En '
    'la firma, tracking inicial 0; cualquier ajuste posterior exige revisar el conjunto y guardar un nuevo '
    'maestro.'),
   ('Licencia y distribución',
    'Manrope se distribuye bajo SIL Open Font License 1.1 [3]. Permite uso comercial e inclusión en '
    'aplicaciones bajo sus condiciones. Conservar OFL.txt y los avisos al redistribuir. El paquete incluye '
    'la fuente original y sus instancias estáticas; cualquier modificación debe respetar nombres reservados '
    'y licencia.')]),
 ('Aplicación a la interfaz',
  [('El contenido es protagonista',
    'La marca vive en el marco del workspace. Cada mosaico muestra la página sin barra de direcciones, menús '
    'ni pestañas del navegador. Los controles de la aplicación se sitúan fuera del viewport y no alteran las '
    'capturas de la página.'),
   ('Jerarquía del mosaico',
    'Cabecera compacta por espacio: nombre, estado y acciones esenciales. Área central: viewport. Panel de '
    'inspección bajo demanda: recursos, consola, métricas y evidencias. Separar datos de página y controles '
    'de Nautaz.'),
   ('Estados inequívocos',
    'Mostrar «Cargando», «DOM listo», «Carga completa», «Ejecutando», «En pausa» o «Error», con icono y '
    'texto. No equiparar network idle con fin universal de carga. Si se muestra ese criterio, nombrarlo '
    'expresamente.'),
   ('Sistema visual',
    'Retícula base 4 px; espacios 4, 8, 12, 16, 24 y 32. Radios 6 px en controles y 10 px en paneles. Bordes '
    'de 1 px. Sombras solo cuando indiquen elevación real. Iconos de línea de una familia coherente; nunca '
    'usar el logo como botón de estado.'),
   ('Movimiento y cursor',
    'Transiciones de controles entre 100 y 160 ms como objetivo de diseño, no como rendimiento medido. '
    'Cursor del agente visible dentro de su viewport; etiqueta opcional «Agente». Ocultarlo en capturas de '
    'evidencia salvo petición. El estado de grabación siempre incluye texto.')]),
 ('Usos incorrectos y lenguaje visual',
  [('Integridad del logo',
    'No deformar, rotar el conjunto, recortar, desplazar una orilla o rellenar el canal. No convertir el '
    'signo en una N ni unir sus piezas. No añadir brújulas, cursores, ojos, robots u olas. Conservar las '
    'curvas y cortes del maestro; el símbolo no es un indicador de progreso.'),
   ('Tratamientos prohibidos',
    'Sin degradados, biseles, volumen 3D, brillos, texturas dentro del símbolo o sombras decorativas. No '
    'colocar el logo sobre fotografías complejas ni usar Arena sobre Sal para la firma. No encerrar la firma '
    'completa dentro del icono.'),
   ('Gráfica complementaria',
    'Usar canales geométricos derivados de la retícula como recursos secundarios, de baja frecuencia y fuera '
    'de áreas de lectura. Evitar circuitos, cerebros, destellos, hexágonos tecnológicos y patrones '
    'decorativos sin función.'),
   ('Fotografía e ilustración',
    'Cuando se necesite contexto territorial, usar imágenes documentales con autoría y licencia verificadas. '
    'Evitar atribuir una localización a una imagen sintética. Para explicar el producto, preferir capturas '
    'reales y diagramas sencillos.'),
   ('Responsabilidad del relato',
    'El origen natural expresa identidad, no certificación ambiental ni afiliación a autoridades. No '
    'publicar tasas de éxito, superioridad o tiempos de milisegundos sin metodología y resultados '
    'reproducibles.')]),
 ('Referencia práctica para desarrollo',
  [('Tokens semánticos, no colores sueltos',
    'Centralizar valores en un módulo de tema. Usar nombres de función: background, surface, text, '
    'textMuted, action, border, focus y danger. Los nombres Abisal o Arena documentan la paleta; los '
    'componentes consumen roles semánticos. No duplicar HEX en cada vista. El archivo JSON y el CSS adjuntos '
    'sirven como punto de partida.'),
   ('Tema claro y oscuro',
    'Claro: fondo Sal #F6F8F7, superficie #FFFFFF, texto Tinta #172A30, acción Canal #236F7A. Oscuro: fondo '
    '#101F25, superficie #192F37, texto #F6F8F7, texto secundario #B9CDD3, acción #91CFD7 con texto #101F25. '
    'Logotipo Sal. El tema afecta solo al marco de Nautaz. Medir contraste de todas las combinaciones '
    'finales.'),
   ('Componentes y estados',
    'Cada botón requiere normal, hover, pressed, focus-visible, disabled y busy. Los campos añaden invalid y '
    'readonly. Usar un botón primario por grupo; acciones destructivas con etiqueta explícita. Un botón '
    'ocupado conserva su ancho y muestra progreso. Un tooltip amplía el significado de un icono, pero no '
    'sustituye su nombre accesible.'),
   ('Densidad y adaptación',
    'Modo compacto para escritorio: controles de 32 px; modo cómodo: 40 px. No reducir el texto para encajar '
    'más mosaicos. Cuando falte espacio, reducir columnas y ofrecer foco de un solo espacio. Conservar el '
    'tamaño solicitado del viewport: escalar su representación debe mostrar el factor y transformar '
    'correctamente coordenadas del cursor.'),
   ('Rust y coherencia multiplataforma',
    'Implementar un Theme tipado compartido por los componentes nativos. Convertir sRGB a los tipos de color '
    'de la biblioteca elegida; no asumir que los canales de 0 a 255 equivalen a luz lineal. Multiplicar '
    'medidas lógicas por el factor DPI al rasterizar. Cachear fuentes e iconos, evitar recargar SVG en cada '
    'frame y redibujar solo las regiones necesarias.')]),
 ('Patrones de interacción y entrega',
  [('El cursor del agente',
    'Dibujarlo en la capa del viewport, separado del cursor del sistema. Transformar coordenadas según zoom, '
    'escala y scroll. Si una página está fuera de foco, no simular que tiene foco de teclado. Diferenciar el '
    'cursor con una pequeña etiqueta, además de color. Documentar si una captura incluye o excluye esa '
    'capa.'),
   ('Evidencia y retroalimentación',
    'Una orden confirmada muestra resultado y destino: «Captura guardada · checkout.png». Un fallo explica '
    'el paso y una recuperación posible. Evitar notificaciones repetidas por cada recurso de red; agrupar '
    'eventos en un panel. Para procesos largos, mostrar progreso real o un estado indeterminado honesto.'),
   ('Exportaciones y firma',
    'Distribuir SVG para símbolo y firma; PNG a 16, 20, 24, 32, 48, 64, 128, 256, 512 y 1024 px según uso. '
    'Crear ICO multirresolución e ICNS con las herramientas del empaquetador. No convertir un PNG pequeño a '
    'uno grande. En el logotipo de producción, convertir el texto a curvas conservando un maestro editable.'),
   ('Guía de revisión para cada entrega',
    'Revisar a 100 % y 200 % de escala: logo sin recortes; textos legibles; foco visible; estados con '
    'etiqueta; contraste válido; mosaicos sin solapamientos; controles fuera de la página; fuentes sin '
    'saltos; reduced-motion respetado. Comprobar tema claro y oscuro y una vista de error, vacía y en '
    'carga.'),
   ('Alcance de esta referencia',
    'Las reglas visuales son una base de implementación; no fijan la arquitectura del motor. La maqueta es '
    'conceptual. Los bocetos y tokens pueden evolucionar con pruebas de uso. Mantener el Markdown como '
    'fuente de consulta y actualizar PDF, activos y tokens en la misma versión.')]),
 ('Entrega, validación y referencias',
  [('Entregables',
    'Manual PDF y Markdown completos; SVG del símbolo, inverso, icono y firma; PNG de evaluación; Manrope y '
    'licencia; tokens JSON y CSS; generador del manual. El PDF reúne fases de diseño, bocetos, retícula, '
    'reducciones, contraste y una maqueta de mosaico. Las imágenes del Markdown se incluyen en el paquete.'),
   ('Antes de publicar',
    'Probar icono a 16, 20, 24, 32, 48 y 128 px sobre fondos claros y oscuros. Verificar exportaciones '
    'reales y máscaras por sistema. Revisar legibilidad, contraste, nombre en ambos idiomas y diferenciación '
    'frente a marcas cercanas. No se ha realizado una prueba de reconocimiento con usuarios ni una '
    'autorización registral.'),
   ('Gobierno de marca',
    'Versión 2.1, 21 de octubre de 2026. Rediseño del símbolo: Paso sustituye al monograma de letra N. Se '
    'mantienen nombre, paleta marítima y tipografía. Responsable de aprobación: titular de Nautaz. El '
    'símbolo es una propuesta pendiente de aprobación visual. Registrar cambios y comprobar diferenciación '
    'de marca antes de publicar.'),
   ('Referencias consultadas',
    '[1] Ramsar: Sistema Delta Estuarino del Río Magdalena, Ciénaga Grande de Santa Marta. '
    'https://www.ramsar.org/document/ramsar-advisory-mission-report-82-colombia-2016\n'
    '[2] Parques Nacionales Naturales: SFF Ciénaga Grande de Santa Marta. '
    'https://www.parquesnacionales.gov.co/nuestros-parques/sff-cienaga-grande-de-santa-marta/\n'
    '[3] Google Fonts: Manrope, OFL 1.1. https://github.com/google/fonts/tree/main/ofl/manrope\n'
    '[4] W3C: WCAG 2.2. https://www.w3.org/TR/WCAG22/\n'
    'Consulta: 21 de octubre de 2026. Las metáforas y decisiones visuales de este manual son propuestas de '
    'diseño, no afirmaciones de estas fuentes.')])]
md=['# Nautaz - Manual de marca\n\nVersión 2.1 | 21 de octubre de 2026\n\nDocumento de identidad visual, marca y referencia de diseño para desarrollo de un espacio de navegación controlado por agentes.\n\n![Símbolo propuesto](assets/nautaz-simbolo.svg)\n']
for title,items in sections:
 md.append('## '+title+'\n')
 for st,body in items:md.append('### '+st+'\n\n'+body+'\n')
 if title=='Paleta cromática':
  md.append('| Token | HEX sRGB | Uso |\n|---|---|---|\n'+'\n'.join(f'| {n} | #{h} | '+{'Abisal':'Firma y superficies de marca','Canal':'Acción e interacción','Bruma':'Superficie secundaria','Sal':'Fondo principal','Tinta':'Texto','Arena':'Acento cálido','Borde':'Separadores','Error':'Error con etiqueta','Aviso':'Advertencia con etiqueta','Info':'Información con etiqueta'}[n]+' |' for n,h in COL.items()))
 if title=='Contraste y accesibilidad':md.append('\n| Texto | Fondo | Contraste |\n|---|---|---|\n'+'\n'.join(f'| {a} | {b} | {contrast(a,b):.2f}:1 |' for a,b in pairs))
md.append('\n## Bocetos y archivos visuales\n\nEl PDF muestra las tres rutas, la retícula, las reducciones y una maqueta conceptual de interfaz. La geometría exacta del símbolo se documenta arriba y en los SVG adjuntos.\n')
(P/'nautaz-manual-marca.md').write_text('\n'.join(md))
(P/'nautaz-tokens.json').write_text(json.dumps({'colors':{n:'#'+v for n,v in COL.items()},'fontFamily':'Manrope','spacing':[4,8,12,16,24,32],'radius':{'control':6,'panel':10},'motionMs':[100,160]},indent=2))
W,H=595.28,841.89;c=canvas.Canvas(str(P/'nautaz-manual-marca.pdf'),pagesize=(W,H));c.setTitle('Nautaz | Manual de marca');c.setAuthor('Nautaz')
def color(n):return HexColor('#'+COL.get(n,n))
def text(x,y,s,size=10,font='Regular',col='Tinta'):
 c.setFillColor(color(col));c.setFont(font,size);c.drawString(x,y,s)
def para(body,x,y,width=490,size=10.5,col='Tinta',leading=16):
 st=ParagraphStyle('p',fontName='Regular',fontSize=size,leading=leading,textColor=color(col));p=Paragraph(body.replace('&','&amp;').replace('\n','<br/>'),st);_,h=p.wrap(width,700);p.drawOn(c,x,y-h);return y-h

def symbol(x,y,s,col='Abisal',grid=False):
 if grid:
  c.setStrokeColor(color('Borde'));c.setLineWidth(.4)
  for i in range(0,101,10):c.line(x+i*s/100,y,x+i*s/100,y+s);c.line(x,y+i*s/100,x+s,y+i*s/100)
 c.saveState();c.translate(x,y+s);c.scale(s/100,-s/100)
 c.setFillColor(color(col))
 for turn in range(2):
  c.saveState()
  if turn:c.translate(100,100);c.rotate(180)
  p=c.beginPath();p.moveTo(18,70);p.lineTo(18,36)
  p.curveTo(18,24,24,18,36,18);p.lineTo(70,18);p.lineTo(58,34);p.lineTo(44,34)
  p.curveTo(37.3333333,34,34,37.3333333,34,44);p.lineTo(34,58);p.close()
  c.drawPath(p,fill=1,stroke=0);c.restoreState()
 c.restoreState()
def base(num,title):
 c.setFillColor(color('Sal'));c.rect(0,0,W,H,fill=1,stroke=0)
 text(44,H-39,'NAUTAZ / IDENTIDAD',9,'Bold','Abisal');text(462,H-39,'VERSIÓN 2.1',8,'Regular','Canal')
 c.setStrokeColor(color('Borde'));c.line(44,H-54,W-44,H-54)
 text(44,H-101,title,23 if len(title)>30 else 26,'Bold');text(44,28,'Nautaz · Manual de marca',8,col='Canal');text(523,28,f'{num:02}',8,col='Canal')

def blocks(items,y=690,size=10.5):
 for st,body in items:
  text(44,y,st,12,'Bold','Abisal');y-=12;y=para(body,44,y,507,size,leading=size*1.5)-22
 return y
# cover
c.setFillColor(color('Abisal'));c.rect(0,0,W,H,fill=1,stroke=0)
text(44,793,'IDENTIDAD / 01',10,'SemiBold','Arena');symbol(171,385,250,'Sal');text(44,303,'Nautaz',59,'Bold','Sal');para('Navega con propósito.',47,260,450,18,'Bruma',26)
c.setStrokeColor(color('Canal'));c.line(44,150,551,150);text(44,121,'IDENTIDAD VISUAL Y MARCA',11,'Bold','Sal');text(44,96,'Referencia de diseño y desarrollo',11,col='Bruma');text(44,48,'21 OCT 2026 / V2.1',9,col='Arena');c.showPage()
for idx,(title,items) in enumerate(sections,2):
 base(idx,title)
 if title=='Exploración del símbolo':
  for j,label in enumerate(['A / Monograma','B / Mosaico','C / Paso']):
   x=44+j*174;c.setFillColor(color('Bruma'));c.roundRect(x,515,159,160,8,fill=1,stroke=0);text(x+13,533,label,10,'SemiBold')
   if j==0:
    c.setFillColor(color('Abisal'));c.setFont('Bold',85);c.drawString(x+43,565,'N')
   elif j==1:
    c.setFillColor(color('Abisal'))
    for xx,yy,ww,hh in [(x+35,610,36,42),(x+79,610,45,42),(x+35,567,36,35),(x+79,567,45,35)]:c.rect(xx,yy,ww,hh,fill=1,stroke=0)
   else:symbol(x+27,560,106)
  blocks(items,480)
 elif title=='Símbolo y construcción':
  symbol(58,458,220,grid=True);symbol(327,482,156)
  text(324,464,'Dos orillas / un paso',10,'SemiBold','Canal');blocks(items,424,size=10)
 elif title=='Versiones y tamaños':
  symbol(43,568,110);text(176,597,'Nautaz',36,'Bold');c.setFillColor(color('Abisal'));c.roundRect(443,590,80,80,16,fill=1,stroke=0);symbol(443,590,80,'Sal')
  for x,s in [(54,24),(103,32),(163,48)]:symbol(x,525,s)
  text(244,544,'Reducción / símbolo sin texto',9,col='Canal');blocks(items,492,size=10)
 elif title=='Paleta cromática':
  for j,(n,h) in enumerate(COL.items()):
   x=44+(j%5)*104;y=616-(j//5)*112;c.setFillColor(color(n));c.roundRect(x,y,91,67,5,fill=1,stroke=0);text(x,y-17,n,10,'SemiBold');text(x,y-32,'#'+h,9,col='Canal')
  blocks(items,419)
 elif title=='Contraste y accesibilidad':
  for j,(a,b) in enumerate(pairs):
   x=44+(j%2)*260;y=639-(j//2)*55;c.setFillColor(color(b));c.rect(x,y,247,43,fill=1,stroke=1);text(x+12,y+16,f'{a} / {b}  {contrast(a,b):.2f}:1',10,'SemiBold',a)
  blocks(items,492,size=10)
 elif title=='Tipografía':
  text(44,650,'Nautaz',48,'Bold','Abisal');text(44,612,'Aa Bb Cc 0123456789',25);text(44,583,'Observar. Navegar. Actuar.',16,'SemiBold','Canal');blocks(items,540,size=10)
 elif title=='Aplicación a la interfaz':
  c.setFillColor(color('Bruma'));c.roundRect(44,475,507,216,9,fill=1,stroke=0);text(58,668,'Nautaz',12,'Bold','Abisal');text(391,668,'2 espacios activos',9,col='Canal')
  for j,label in enumerate(['Checkout / DOM listo','Catálogo / Ejecutando']):
   x=56+j*246;c.setFillColor(color('Sal'));c.roundRect(x,489,237,158,5,fill=1,stroke=0);text(x+10,629,label,9,'SemiBold');c.setStrokeColor(color('Borde'));c.line(x,617,x+237,617)
   c.setFillColor(color('Bruma'));c.rect(x+12,548,82,55,fill=1,stroke=0)
   for dy,ww in [(590,105),(576,92),(562,75)]:c.setFillColor(color('Borde'));c.rect(x+106,dy,ww,5,fill=1,stroke=0)
   c.setFillColor(color('Canal'));c.roundRect(x+12,510,82,22,4,fill=1,stroke=0);text(x+21,517,'Ver producto',8,'SemiBold','Sal')
  text(44,459,'Maqueta conceptual; no representa una función ya implementada.',8,col='Canal');blocks(items,428,size=9.7)
 elif title=='Entrega, validación y referencias':blocks(items,695,size=9)
 else:blocks(items)
 c.showPage()
c.save()
print('Generated',P)
