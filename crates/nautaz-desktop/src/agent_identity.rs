//! Spec 042: which mark and short name identify a client in the window (the «who acts»
//! chip, «Agentes», the Activity filter and the «Conectar mi agente» assistant).
//!
//! The provenance label is self-reported (MCP `clientInfo.name`, `NAUTAZ_CLIENT_NAME`): the
//! mark only helps people recognise it, never decides anything, and the raw label stays in
//! the tooltip. No egui here; `agent_icons.rs` draws the marks.

use crate::i18n::Locale;
use nautaz_protocol::Via;

/// The mark drawn next to a client name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AgentKind {
    /// Anthropic's Claude mark (Claude Code, Claude Desktop, claude.ai).
    Claude,
    /// OpenAI's mark (Codex has no mark of its own).
    Codex,
    Cursor,
    /// Any other MCP host (the Model Context Protocol mark).
    Mcp,
    /// `nautaz cli`, a Gherkin run or a local client without identity.
    Terminal,
    /// The window itself (the person) or Nautaz's own work (group sync).
    Nautaz,
}

impl AgentKind {
    pub fn id(self) -> &'static str {
        match self {
            AgentKind::Claude => "claude",
            AgentKind::Codex => "codex",
            AgentKind::Cursor => "cursor",
            AgentKind::Mcp => "mcp",
            AgentKind::Terminal => "terminal",
            AgentKind::Nautaz => "nautaz",
        }
    }
}

fn lower(label: &str) -> String {
    label.trim().to_ascii_lowercase()
}

/// The mark of a provenance label. `via`, when known, decides the fallback of an unknown
/// name: a terminal for the CLI, Gherkin, socket or stdin, the MCP mark otherwise.
pub fn agent_kind(label: &str, via: Option<Via>) -> AgentKind {
    let name = lower(label);
    match name.as_str() {
        "user" | "group" => return AgentKind::Nautaz,
        "local" | "cli" | "gherkin" => return AgentKind::Terminal,
        _ => {}
    }
    if name.starts_with("claude") {
        AgentKind::Claude
    } else if name.starts_with("codex") {
        AgentKind::Codex
    } else if name.starts_with("cursor") {
        AgentKind::Cursor
    } else {
        match via {
            Some(Via::Cli | Via::Gherkin | Via::Socket | Via::Stdin) => AgentKind::Terminal,
            Some(Via::Ui | Via::Group) => AgentKind::Nautaz,
            Some(Via::Mcp) | None => AgentKind::Mcp,
        }
    }
}

/// Short, readable name of a provenance label: «Claude Code», «Codex», «Tú (ventana)»…
/// Unknown names are shown as they came (text only).
pub fn agent_name(locale: Locale, label: &str) -> String {
    let es = locale == Locale::Es;
    let pick = |es_text: &str, en_text: &str| if es { es_text } else { en_text }.to_owned();
    let name = lower(label);
    match name.as_str() {
        "user" => return pick("Tú (ventana)", "You (window)"),
        "local" => return pick("Cliente local", "Local client"),
        // Spec 043-A: a review group's own sync (no client asked for it).
        "group" => return pick("Grupo (sincronización)", "Group (sync)"),
        "cli" => return pick("Terminal (CLI)", "Terminal (CLI)"),
        "gherkin" => return "Gherkin".into(),
        _ => {}
    }
    if name == "claude-code" || name.starts_with("claude-code-") || name == "claude code" {
        "Claude Code".into()
    } else if name.starts_with("claude") {
        "Claude".into()
    } else if name.starts_with("codex") {
        "Codex".into()
    } else if name.starts_with("cursor") {
        "Cursor".into()
    } else {
        label.to_owned()
    }
}

/// Tooltip line with the raw self-reported identity: `clientInfo: claude-code 2.1.339`.
pub fn raw_identity(label: &str, version: Option<&str>) -> String {
    match version.filter(|v| !v.is_empty()) {
        Some(version) => format!("clientInfo: {label} {version}"),
        None => format!("clientInfo: {label}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s042_client_names_map_to_marks() {
        for (label, kind) in [
            ("claude-code", AgentKind::Claude),
            ("claude-ai", AgentKind::Claude),
            ("Claude-Desktop", AgentKind::Claude),
            ("codex-mcp-client", AgentKind::Codex),
            ("codex", AgentKind::Codex),
            ("cursor-vscode", AgentKind::Cursor),
            ("Cursor", AgentKind::Cursor),
            ("cli", AgentKind::Terminal),
            ("local", AgentKind::Terminal),
            ("gherkin", AgentKind::Terminal),
            ("user", AgentKind::Nautaz),
            ("group", AgentKind::Nautaz),
            ("windsurf", AgentKind::Mcp),
        ] {
            assert_eq!(agent_kind(label, None), kind, "{label}");
        }
        // Unknown names follow the channel they came through.
        assert_eq!(agent_kind("my-script", Some(Via::Cli)), AgentKind::Terminal);
        assert_eq!(agent_kind("my-host", Some(Via::Mcp)), AgentKind::Mcp);
        // A known name wins over the channel (NAUTAZ_CLIENT_NAME=claude-code over the CLI).
        assert_eq!(agent_kind("claude-code", Some(Via::Cli)), AgentKind::Claude);
        // Lookalikes only borrow the mark; the raw name stays in the tooltip.
        assert_eq!(agent_kind("claudette", None), AgentKind::Claude);
    }

    #[test]
    fn s042_client_names_read_as_products() {
        assert_eq!(agent_name(Locale::Es, "claude-code"), "Claude Code");
        assert_eq!(agent_name(Locale::En, "claude-ai"), "Claude");
        assert_eq!(agent_name(Locale::En, "codex-mcp-client"), "Codex");
        assert_eq!(agent_name(Locale::Es, "cursor-vscode"), "Cursor");
        assert_eq!(agent_name(Locale::Es, "user"), "Tú (ventana)");
        assert_eq!(agent_name(Locale::En, "user"), "You (window)");
        assert_eq!(agent_name(Locale::Es, "local"), "Cliente local");
        assert_eq!(agent_name(Locale::En, "local"), "Local client");
        assert_eq!(agent_name(Locale::Es, "group"), "Grupo (sincronización)");
        assert_eq!(agent_name(Locale::En, "group"), "Group (sync)");
        assert_eq!(agent_name(Locale::Es, "cli"), "Terminal (CLI)");
        assert_eq!(agent_name(Locale::En, "my-host"), "my-host");
    }

    #[test]
    fn s042_raw_identity_keeps_the_self_reported_name() {
        assert_eq!(
            raw_identity("claude-code", Some("2.1.339")),
            "clientInfo: claude-code 2.1.339"
        );
        assert_eq!(
            raw_identity("codex-mcp-client", None),
            "clientInfo: codex-mcp-client"
        );
        assert_eq!(raw_identity("x", Some("")), "clientInfo: x");
        assert_eq!(AgentKind::Claude.id(), "claude");
    }
}
