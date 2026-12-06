//! Spec 025: deterministic Gherkin — a static step registry written as Cucumber
//! Expressions, typed parameters, step arguments (DataTables/DocStrings), suggestions and
//! Cucumber Messages. Pure logic (TDD); the daemon calls live in `gherkin_runner`.

pub mod aliases;
pub mod args;
pub mod expr;
pub mod messages;
pub mod params;
pub mod steps;
pub mod suggest;
