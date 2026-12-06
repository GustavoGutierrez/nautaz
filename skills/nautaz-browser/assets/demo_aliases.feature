@demo
Feature: Project aliases, a shared space per Rule and secrets in a plan (spec 031)
  # Run with the aliases of steps.nautaz.json:
  #   nautaz gherkin demo_aliases.feature --steps steps.nautaz.json \
  #     --base-url http://127.0.0.1:8080 --secret PASSWORD=... --step-timeout 9000

  Background:
    Given a clean space of 1024 by 700

  @shared-space
  Rule: One signed-in session for every scenario of this Rule
    Background:
      Given I log in as "ana" with secret PASSWORD

    Scenario: The session is open
      Then I see "Bienvenido ana"

    Scenario: The same space keeps the session cookie
      When I navigate to "/session"
      Then I see "session=ana"

  Rule: Each scenario gets a clean space
    Scenario: Notes in a contenteditable field
      Given the fixture app at "/editable"
      When I write the note "hola mundo" in "Comentario"
      Then I see "Eco: hola mundo"

    Scenario: Secrets inside a JSON plan
      Given the fixture app at "/secret-form"
      When I click "Clave"
      And I run the plan:
        ```json
        {"steps": [
          {"op": "type", "text": "${secret_PASSWORD}"},
          {"op": "press", "key": "Tab"},
          {"op": "type", "text": "${secret_PIN}"}
        ]}
        ```
      And I click the button "Enviar"
      Then I see "clave=ok pin=ok"
