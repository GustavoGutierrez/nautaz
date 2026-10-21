# language: es
@smoke
Característica: Login de agente

  Antecedentes:
    Dado un espacio limpio de 800 por 600

  Esquema del escenario: Login válido
    Dado la aplicación de fixture en "/form"
    Cuando completo el campo "Email" con "<email>"
    Y completo el campo "Password" con el secreto "PASSWORD"
    Y pulso el botón "Entrar"
    Entonces aparece "Bienvenido"
    Y la URL contiene "/form"
    Y capturo evidencia
    Y no hay errores JavaScript no permitidos

    Ejemplos:
      | email          |
      | a@example.test |
      | b@example.test |

  @skip
  Escenario: Escenario excluido por tag
    Dado este paso no existe
