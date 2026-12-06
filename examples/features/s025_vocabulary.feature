@s025
Feature: Spec 025 vocabulary

  Background:
    Given a clean space of 1280 by 900
    And the fixture app at "/form"

  Scenario: Typed steps, a late element and refs under DOM mutations
    Then the title is "Fixture 025"
    And the URL is "/form"
    And I see the heading "Formulario 025"
    When I wait for the button "Más tarde"
    And I click the button "Más tarde"
    Then I see "Más tarde pulsado"
    And I do not see "Error grave"

  Scenario: Form table, select, idempotent check and assertions
    When I fill the form:
      | field  | value            |
      | Email  | ana@example.test |
      | Nombre | Ana              |
    And I fill the form:
      | field | secret   |
      | Clave | PASSWORD |
    And I select "Madrid" in "Ciudad"
    And I check "Acepto los términos"
    And I check "Acepto los términos"
    And I check "Boletín"
    And I uncheck "Boletín"
    Then the checkbox "Acepto los términos" is checked
    And the checkbox "Boletín" is unchecked
    And the field "Email" has value "ana@example.test"
    When I click "Enviar"
    Then I see "Enviado: ana@example.test / Madrid / términos=true / boletín=false / clave=ok"

  Scenario: DocString typing and an embedded plan
    When I click "Notas"
    And I type:
      """
      hola
      mundo
      """
    Then I see "hola mundo"
    And I run the plan:
      ```json
      {"steps": [
        {"op": "expect", "assert": {"kind": "title", "title": "Fixture 025", "match": "equals"}},
        {"op": "press", "key": "Tab"}
      ]}
      ```

  Scenario: Hover, drag and upload
    When I hover "Menú"
    Then I see "Submenú abierto"
    When I drag "Tarea A" to "Hecho"
    Then I see "Hecho: Tarea A"
    When I upload "cv.txt" to "Archivo"
    Then I see "Subido: cv.txt"

  Scenario: Rows and counts
    Then I see the rows:
      | Ana  | 42 | Madrid |
      | Luis | 37 | Lisboa |
    And I see 3 elements with role row
    And I press Tab
