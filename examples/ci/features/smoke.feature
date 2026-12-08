@smoke
Feature: Shop smoke

  Background:
    Given a clean space of 1280 by 800

  Scenario: Sign in and reach the cart
    Given the fixture app at "/login"
    When I fill "Email" with "qa@example.test"
    And I fill "Password" with secret "PASSWORD"
    And I click the button "Sign in"
    Then I see "Welcome back"
    And the URL contains "/cart"
    And the title is "Your cart"

  Scenario: The cart links to the checkout
    Given the fixture app at "/cart"
    When I select "Express" in "Shipping"
    And I click the link "Checkout"
    Then I see "Payment pending"
