//! ARQ-08: workspace dependency boundaries.
//!
//! These checks read `cargo metadata --no-deps`, so they see the real resolved graph
//! (including optional dependencies) instead of parsing manifest text. The rules mirror the
//! table in `docs/arquitectura/01-arquitectura-objetivo.md`: arrows point to the core, the
//! core knows nobody, and an adapter knows the port while the port ignores the adapter.
//!
//! Adding a justified edge means updating the table and this file in the same change.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::sync::OnceLock;

/// Exact workspace-internal edges (normal dependencies only).
const ALLOWED_INTERNAL: &[(&str, &[&str])] = &[
    (
        "nautaz",
        &[
            "nautaz-cef",
            "nautaz-desktop",
            "nautaz-download",
            "nautaz-engines",
            "nautaz-interfaces",
            "nautaz-protocol",
            "nautaz-runtime",
            "nautaz-theme",
            "nautaz-update",
        ],
    ),
    ("nautaz-protocol", &[]),
    ("nautaz-runtime", &["nautaz-protocol"]),
    ("nautaz-theme", &["nautaz-protocol"]),
    (
        "nautaz-cef",
        &[
            "nautaz-import",
            "nautaz-protocol",
            "nautaz-runtime",
            "nautaz-theme",
        ],
    ),
    // Spec 052 (C03): `nautaz credentials` opens the sealed vault of `nautaz-import`.
    (
        "nautaz-interfaces",
        &["nautaz-import", "nautaz-protocol", "nautaz-runtime"],
    ),
    // Spec 052 (C03): the «Credenciales» settings section writes the sealed vault.
    (
        "nautaz-desktop",
        &[
            "nautaz-import",
            "nautaz-protocol",
            "nautaz-runtime",
            "nautaz-theme",
        ],
    ),
    // F46: leaf crate; verifies and installs local files only.
    ("nautaz-update", &[]),
    // Spec 059: the only crate that fetches releases, behind the port of `nautaz-update`.
    ("nautaz-download", &["nautaz-update"]),
    // Specs 055/056: engine packages from local files; names from the protocol, signatures
    // from `nautaz-update`.
    ("nautaz-engines", &["nautaz-protocol", "nautaz-update"]),
    // Spec 047: the Firefox executor only shares the contract with Nautaz.
    ("nautaz-firefox", &["nautaz-protocol"]),
    // Spec 017: reads browser profiles; only the wire types of the protocol.
    ("nautaz-import", &["nautaz-protocol"]),
];

/// Crates that must never appear as a normal dependency of the given workspace crate.
const FORBIDDEN: &[(&str, &[&str])] = &[
    (
        "nautaz-protocol",
        &["cef", "eframe", "gherkin", "ureq", "wgpu"],
    ),
    ("nautaz-runtime", &["cef", "eframe", "gherkin", "wgpu"]),
    ("nautaz-theme", &["cef", "eframe", "wgpu"]),
    (
        "nautaz-cef",
        &["nautaz-desktop", "nautaz-interfaces", "ureq"],
    ),
    ("nautaz-interfaces", &["nautaz-cef", "nautaz-desktop"]),
    // Spec 056 (M17): the window sees pages through `nautaz_runtime::window` only.
    (
        "nautaz-desktop",
        &[
            "cef",
            "nautaz-cef",
            "nautaz-download",
            "nautaz-engines",
            "nautaz-interfaces",
        ],
    ),
    // F46 never fetches: no HTTP client, no CEF, no UI.
    (
        "nautaz-update",
        &[
            "cef",
            "eframe",
            "ureq",
            "wgpu",
            "nautaz-cef",
            "nautaz-runtime",
        ],
    ),
    // Spec 059: it downloads; it neither decides nor installs.
    (
        "nautaz-download",
        &["cef", "eframe", "wgpu", "nautaz-engines", "nautaz-runtime"],
    ),
    // Specs 055/056: no engine linked, no UI, and no network in this unit.
    (
        "nautaz-engines",
        &[
            "cef",
            "eframe",
            "gherkin",
            "ureq",
            "wgpu",
            "zbus",
            "nautaz-cef",
            "nautaz-desktop",
            "nautaz-interfaces",
            "nautaz-runtime",
        ],
    ),
    // Spec 047: a process of its own that only talks to the Firefox it starts.
    (
        "nautaz-firefox",
        &[
            "cef",
            "eframe",
            "gherkin",
            "ureq",
            "wgpu",
            "nautaz-cef",
            "nautaz-desktop",
            "nautaz-engines",
            "nautaz-interfaces",
            "nautaz-runtime",
        ],
    ),
    // Spec 017: local files and the session bus only; no HTTP, no engine, no UI.
    (
        "nautaz-import",
        &[
            "cef",
            "eframe",
            "gherkin",
            "ureq",
            "wgpu",
            "nautaz-cef",
            "nautaz-runtime",
        ],
    ),
];

struct WorkspaceEdges {
    /// Normal dependencies restricted to workspace members.
    internal: BTreeMap<String, BTreeSet<String>>,
    /// Every normal dependency, external crates included.
    all: BTreeMap<String, BTreeSet<String>>,
}

fn workspace_edges() -> &'static WorkspaceEdges {
    static EDGES: OnceLock<WorkspaceEdges> = OnceLock::new();
    EDGES.get_or_init(load_edges)
}

fn load_edges() -> WorkspaceEdges {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let output = Command::new(cargo)
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).expect("parse cargo metadata");
    let packages = metadata["packages"]
        .as_array()
        .expect("cargo metadata packages");
    let members: BTreeSet<String> = packages
        .iter()
        .map(|package| package["name"].as_str().expect("package name").to_string())
        .collect();
    let mut internal = BTreeMap::new();
    let mut all = BTreeMap::new();
    for package in packages {
        let name = package["name"].as_str().expect("package name").to_string();
        let dependencies: BTreeSet<String> = package["dependencies"]
            .as_array()
            .expect("package dependencies")
            .iter()
            // `kind` is null for normal dependencies; dev/build edges are not part of
            // the runtime architecture.
            .filter(|dependency| dependency["kind"].is_null())
            .map(|dependency| {
                dependency["name"]
                    .as_str()
                    .expect("dependency name")
                    .to_string()
            })
            .collect();
        let own: BTreeSet<String> = dependencies
            .iter()
            .filter(|dependency| members.contains(*dependency))
            .cloned()
            .collect();
        internal.insert(name.clone(), own);
        all.insert(name, dependencies);
    }
    WorkspaceEdges { internal, all }
}

#[test]
fn workspace_internal_edges_match_the_architecture() {
    let edges = workspace_edges();
    for (krate, allowed) in ALLOWED_INTERNAL {
        let actual = edges
            .internal
            .get(*krate)
            .unwrap_or_else(|| panic!("workspace package `{krate}` not found"));
        let allowed: BTreeSet<String> = allowed.iter().map(|name| name.to_string()).collect();
        let unexpected: Vec<_> = actual.difference(&allowed).collect();
        let missing: Vec<_> = allowed.difference(actual).collect();
        assert!(
            unexpected.is_empty() && missing.is_empty(),
            "`{krate}` internal edges drifted: unexpected {unexpected:?}, missing {missing:?}. \
             Update docs/arquitectura/01-arquitectura-objetivo.md and this test together."
        );
    }
}

#[test]
fn forbidden_edges_are_absent() {
    let edges = workspace_edges();
    for (krate, forbidden) in FORBIDDEN {
        let actual = edges
            .all
            .get(*krate)
            .unwrap_or_else(|| panic!("workspace package `{krate}` not found"));
        for name in *forbidden {
            assert!(
                !actual.contains(*name),
                "`{krate}` must not depend on `{name}`; see docs/arquitectura/01-arquitectura-objetivo.md"
            );
        }
    }
}

/// Workspace crates reachable from `roots`, roots included.
fn reachable(roots: &[&'static str]) -> BTreeSet<&'static str> {
    let edges = workspace_edges();
    let mut pending = roots.to_vec();
    let mut seen = BTreeSet::new();
    while let Some(krate) = pending.pop() {
        if seen.insert(krate) {
            pending.extend(edges.internal[krate].iter().map(String::as_str));
        }
    }
    seen
}

/// Spec 057: `serve`, the CLI, MCP, Gherkin and `doctor` work with no browser engine, so
/// nothing they are made of may reach CEF or the window, not even through another crate.
#[test]
fn n01_engine_less_crates_never_reach_cef() {
    let edges = workspace_edges();
    let seen = reachable(&[
        "nautaz-download",
        "nautaz-engines",
        "nautaz-firefox",
        "nautaz-interfaces",
        "nautaz-runtime",
        "nautaz-update",
    ]);
    for krate in &seen {
        assert!(
            !["nautaz-cef", "nautaz-desktop"].contains(krate) && !edges.all[*krate].contains("cef"),
            "`{krate}` is part of the engine-less build and reaches CEF"
        );
    }
    assert!(seen.contains("nautaz-protocol"));
}

/// Spec 056 (M17): the window opens with no engine, so nothing it is made of may reach one.
#[test]
fn m17_the_window_never_reaches_cef() {
    let edges = workspace_edges();
    let seen = reachable(&["nautaz-desktop"]);
    for krate in &seen {
        assert!(
            *krate != "nautaz-cef" && !edges.all[*krate].contains("cef"),
            "`{krate}` is part of the window and reaches CEF"
        );
    }
    assert!(seen.contains("nautaz-runtime"));
}
