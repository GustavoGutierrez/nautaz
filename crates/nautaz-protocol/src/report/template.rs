//! Spec 044-A: named-placeholder renderer for the report templates.
//!
//! A template is plain text with `{{name}}` placeholders (`[a-z0-9_]+`). Values are either
//! text, which is always HTML-escaped, or [`SafeHtml`], which is inserted as is and can
//! only be built inside this crate (escaped text, trusted templates and fragments rendered
//! by this same function). A placeholder without a value, a value without a placeholder,
//! a duplicate value and a malformed placeholder are errors: a template typo never renders
//! silently.

use super::super::*;

/// HTML that is safe to insert raw. Only this crate builds it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SafeHtml(String);
impl SafeHtml {
    /// Escaped text.
    pub fn text(text: &str) -> Self {
        Self(html_escape_text(text))
    }
    /// Trusted markup from this crate (templates, validated fragments).
    pub(crate) fn trusted(markup: impl Into<String>) -> Self {
        Self(markup.into())
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
    pub fn into_string(self) -> String {
        self.0
    }
    pub fn push(&mut self, other: &SafeHtml) {
        self.0.push_str(&other.0);
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn join(parts: impl IntoIterator<Item = SafeHtml>) -> SafeHtml {
        let mut out = SafeHtml::default();
        for part in parts {
            out.push(&part);
        }
        out
    }
}

/// One placeholder value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slot {
    /// Escaped on insertion.
    Text(String),
    /// Inserted raw.
    Html(SafeHtml),
}
impl From<&str> for Slot {
    fn from(text: &str) -> Self {
        Slot::Text(text.to_string())
    }
}
impl From<String> for Slot {
    fn from(text: String) -> Self {
        Slot::Text(text)
    }
}
impl From<SafeHtml> for Slot {
    fn from(html: SafeHtml) -> Self {
        Slot::Html(html)
    }
}

/// Escape text for HTML element content and double/single-quoted attribute values.
pub fn html_escape_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn template_error(message: String) -> CommandError {
    CommandError::new("REPORT_TEMPLATE_INVALID", message)
}

/// Render `template` with `slots`. See the module docs for the rules.
pub fn render_template(template: &str, slots: &[(&str, Slot)]) -> Result<SafeHtml, CommandError> {
    render_template_with(template, slots, &|_| None)
}

/// Like [`render_template`], plus `fallback` for names that have no explicit slot (the
/// report uses it for the `t_*` chrome strings). A name neither gives is an error.
pub fn render_template_with(
    template: &str,
    slots: &[(&str, Slot)],
    fallback: &dyn Fn(&str) -> Option<Slot>,
) -> Result<SafeHtml, CommandError> {
    let mut values: std::collections::BTreeMap<&str, (&Slot, bool)> = Default::default();
    for (name, slot) in slots {
        if values.insert(name, (slot, false)).is_some() {
            return Err(template_error(format!(
                "duplicate value for {{{{{name}}}}}"
            )));
        }
    }
    let mut out = String::with_capacity(template.len() + 256);
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            return Err(template_error("unterminated placeholder".into()));
        };
        let name = &after[..end];
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        {
            return Err(template_error(format!(
                "malformed placeholder {{{{{name}}}}}"
            )));
        }
        let resolved;
        let slot = match values.get_mut(name) {
            Some((slot, used)) => {
                *used = true;
                *slot
            }
            None => {
                resolved = fallback(name)
                    .ok_or_else(|| template_error(format!("missing value for {{{{{name}}}}}")))?;
                &resolved
            }
        };
        match slot {
            Slot::Text(text) => out.push_str(&html_escape_text(text)),
            Slot::Html(html) => out.push_str(html.as_str()),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    if let Some((name, _)) = values.iter().find(|(_, (_, used))| !used) {
        return Err(template_error(format!("unused value {name:?}")));
    }
    Ok(SafeHtml(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn e01_text_slots_are_escaped_and_html_slots_are_raw() {
        let out = render_template(
            "<p title=\"{{t}}\">{{t}}</p>{{h}}",
            &[
                ("t", Slot::from("<script>alert('x')</script> & \"q\"")),
                ("h", Slot::Html(SafeHtml::trusted("<b>ok</b>"))),
            ],
        )
        .unwrap();
        assert_eq!(
            out.as_str(),
            "<p title=\"&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;q&quot;\">&lt;script&gt;alert(&#39;x&#39;)&lt;/script&gt; &amp; &quot;q&quot;</p><b>ok</b>"
        );
    }

    #[test]
    fn e01_missing_unused_duplicate_and_malformed_placeholders_fail() {
        let code = |r: Result<SafeHtml, CommandError>| r.unwrap_err().code;
        assert_eq!(
            code(render_template("{{a}}", &[])),
            "REPORT_TEMPLATE_INVALID"
        );
        assert_eq!(
            code(render_template("x", &[("a", Slot::from("1"))])),
            "REPORT_TEMPLATE_INVALID"
        );
        assert_eq!(
            code(render_template(
                "{{a}}",
                &[("a", Slot::from("1")), ("a", Slot::from("2"))]
            )),
            "REPORT_TEMPLATE_INVALID"
        );
        assert_eq!(
            code(render_template("{{A-b}}", &[])),
            "REPORT_TEMPLATE_INVALID"
        );
        assert_eq!(code(render_template("{{a", &[])), "REPORT_TEMPLATE_INVALID");
    }

    #[test]
    fn e01_fallback_resolves_names_without_slots_and_escapes_them() {
        let fallback = |name: &str| (name == "t_x").then(|| Slot::from("<x>"));
        let out =
            render_template_with("{{t_x}}{{a}}", &[("a", Slot::from("1"))], &fallback).unwrap();
        assert_eq!(out.as_str(), "&lt;x&gt;1");
        assert!(render_template_with("{{t_y}}", &[], &fallback).is_err());
    }

    #[test]
    fn e01_value_text_is_not_reinterpreted_as_placeholders() {
        let out = render_template(
            "{{a}}|{{b}}",
            &[("a", Slot::from("{{b}}")), ("b", Slot::from("x"))],
        )
        .unwrap();
        assert_eq!(out.as_str(), "{{b}}|x");
        assert_eq!(SafeHtml::text("a<b").as_str(), "a&lt;b");
    }
}
