# language: es
@s025
Característica: Vocabulario 025 en español

  Antecedentes:
    Dado un espacio limpio de 1280 por 900
    Y la aplicación de fixture en "/form"

  Escenario: Formulario en español
    Cuando completo el formulario:
      | campo | valor             |
      | Email | luis@example.test |
    Y completo el campo "Clave" con el secreto PASSWORD
    Y selecciono "Lisboa" en "Ciudad"
    Y marco "Acepto los términos"
    Y desmarco "Boletín"
    Entonces el checkbox "Acepto los términos" está marcado
    Y el checkbox "Boletín" está desmarcado
    Y el campo "Email" tiene el valor "luis@example.test"
    Cuando hago clic en "Enviar"
    Entonces aparece "Enviado: luis@example.test / Lisboa / términos=true / boletín=false / clave=ok"
    Y el título es "Fixture 025"
    Y la URL contiene "/form"
    Y no aparece "Error grave"
    Y veo el heading "Formulario 025"
    Y veo 3 elementos con rol row
    Y veo las filas:
      | Luis | 37 | Lisboa |

  Escenario: Ratón, arrastre, adjunto, texto y plan
    Cuando espero al button "Más tarde"
    Y pulso el button "Más tarde"
    Entonces aparece "Más tarde pulsado"
    Cuando paso el ratón por "Menú"
    Entonces aparece "Submenú abierto"
    Cuando arrastro "Tarea A" hasta "Hecho"
    Entonces aparece "Hecho: Tarea A"
    Cuando adjunto "cv.txt" en "Archivo"
    Entonces aparece "Subido: cv.txt"
    Cuando hago clic en "Notas"
    Y escribo:
      """
      línea uno
      línea dos
      """
    Entonces aparece "línea uno línea dos"
    Y ejecuto el plan:
      ```json
      {"steps": [{"op": "press", "key": "Tab"}]}
      ```
    Y espero 200 ms
