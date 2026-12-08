@known-failure
Feature: Checkout (fails on purpose)

  The fixture app never confirms a payment: this suite shows what a red run looks like in CI
  (exit code 1, a JUnit <failure type="assertion">, a CTRF "failed" test and an HTML report).

  Background:
    Given a clean space of 1280 by 800

  Scenario: The checkout page loads
    Given the fixture app at "/checkout"
    Then I see "Payment pending"

  Scenario: Paying confirms the order
    Given the fixture app at "/checkout"
    When I click the button "Pay now"
    Then I see "Order confirmed"
