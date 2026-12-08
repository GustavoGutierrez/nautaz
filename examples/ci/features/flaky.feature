@flaky
Feature: Release banner (passes on the second attempt)

  The fixture app says «Ready to ship» only from the second visit of each viewport width, so
  with retries this scenario is flaky: it fails once and its failed attempt stays in the
  results and the report next to the pass.

  Scenario: The release banner is ready
    Given the fixture app at "/flaky"
    Then I see "Ready to ship"
