//! Optional style overrides for the native Markdown view.

use cpui_render::Color;
use winc_config::Json;
use winc_syntax::TokenKind;

macro_rules! roles {
    ($($role:ident : $key:literal),+ $(,)?) => {
        /// A configurable element in the Markdown view.
        #[derive(Clone, Copy)]
        pub enum Role {
            $(#[doc = concat!("The `", $key, "` color.")] $role,)+
            #[doc(hidden)]
            Count,
        }

        impl Role {
            fn parse(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$role),)+
                    _ => None,
                }
            }
        }
    };
}

roles!(
    Text: "text", Muted: "muted", Heading: "heading", Strong: "strong", Strike: "strike",
    Link: "link", ExternalLink: "externalLink", Quote: "quote", QuoteBorder: "quoteBorder",
    ListMarker: "listMarker", Rule: "rule", InlineCode: "inlineCode",
    InlineCodeBackground: "inlineCodeBackground", CodeBackground: "codeBackground",
    TableHead: "tableHead", TableFrame: "tableFrame", TableLine: "tableLine",
    Highlight: "highlight", Selection: "selection", TaskFill: "taskFill",
    TaskCheck: "taskCheck", TaskBorder: "taskBorder",
    CodeText: "codeText", CodeKeyword: "codeKeyword", CodeType: "codeType",
    CodeFunction: "codeFunction", CodeString: "codeString", CodeNumber: "codeNumber",
    CodeComment: "codeComment", CodeTag: "codeTag", CodeInserted: "codeInserted",
    CodeDeleted: "codeDeleted", CodeBuiltin: "codeBuiltin", CodeOperator: "codeOperator",
    CodeDecorator: "codeDecorator", CodeInterpolation: "codeInterpolation",
    CodeEscape: "codeEscape", CodeMacro: "codeMacro", CodeProperty: "codeProperty",
    CodeVariable: "codeVariable", CodeParameter: "codeParameter", CodeConstant: "codeConstant",
    CodeNamespace: "codeNamespace", CodeAttribute: "codeAttribute",
);

/// User overrides, with omitted values inheriting the stock Markdown style.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkdownTheme {
    colors: [Option<Color>; Role::Count as usize],
    /// Whether ordinary blockquotes use italic prose.
    pub quote_italic: bool,
}

impl Default for MarkdownTheme {
    fn default() -> Self {
        Self {
            colors: [None; Role::Count as usize],
            quote_italic: false,
        }
    }
}

impl MarkdownTheme {
    /// Parse a Markdown theme JSON or JSONC.
    ///
    /// # Errors
    ///
    /// Returns an error for invalid JSON, an unknown field or an invalid value.
    pub fn parse(text: &str) -> Result<Self, String> {
        let (json, _) = Json::parse_jsonc(text).ok_or("expected valid JSON")?;
        let root = json.as_object().ok_or("expected an object")?;
        let mut theme = Self::default();
        for (key, value) in root {
            match key.as_str() {
                "quoteItalic" => {
                    theme.quote_italic = value.as_bool().ok_or("quoteItalic must be a boolean")?
                }
                "colors" => {
                    for (name, value) in value.as_object().ok_or("colors must be an object")? {
                        let role =
                            Role::parse(name).ok_or_else(|| format!("unknown color: {name}"))?;
                        theme.colors[role as usize] = Some(
                            value
                                .as_str()
                                .and_then(super::custom::parse_color)
                                .ok_or_else(|| format!("invalid hex color: {name}"))?,
                        );
                    }
                }
                _ => return Err(format!("unknown field: {key}")),
            }
        }
        Ok(theme)
    }

    /// Return the override, if any, for an element.
    pub fn color(&self, role: Role) -> Option<Color> {
        self.colors.get(role as usize).copied().flatten()
    }

    /// Return the override for a fenced code syntax token.
    pub fn code_token(&self, kind: TokenKind) -> Option<Color> {
        self.color(match kind {
            TokenKind::Text => Role::CodeText,
            TokenKind::Keyword => Role::CodeKeyword,
            TokenKind::Type => Role::CodeType,
            TokenKind::Function => Role::CodeFunction,
            TokenKind::String => Role::CodeString,
            TokenKind::Number => Role::CodeNumber,
            TokenKind::Comment => Role::CodeComment,
            TokenKind::Tag => Role::CodeTag,
            TokenKind::Inserted => Role::CodeInserted,
            TokenKind::Deleted => Role::CodeDeleted,
            TokenKind::Builtin => Role::CodeBuiltin,
            TokenKind::Operator => Role::CodeOperator,
            TokenKind::Decorator => Role::CodeDecorator,
            TokenKind::Interpolation => Role::CodeInterpolation,
            TokenKind::Escape => Role::CodeEscape,
            TokenKind::Macro => Role::CodeMacro,
            TokenKind::Property => Role::CodeProperty,
            TokenKind::Variable => Role::CodeVariable,
            TokenKind::Parameter => Role::CodeParameter,
            TokenKind::Constant => Role::CodeConstant,
            TokenKind::Namespace => Role::CodeNamespace,
            TokenKind::Attribute => Role::CodeAttribute,
            _ => return None,
        })
    }

    /// Return task box fill, checkmark and border overrides, in that order.
    pub fn task_colors(&self) -> [Option<Color>; 3] {
        [Role::TaskFill, Role::TaskCheck, Role::TaskBorder].map(|role| self.color(role))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_theme_inherits_and_invalid_theme_is_rejected() {
        let theme = MarkdownTheme::parse(
            r##"{"colors":{"heading":"#abc","highlight":"#11223380"},"quoteItalic":true}"##,
        )
        .unwrap();
        assert_eq!(theme.color(Role::Heading), Some(Color::hex(0xaabbcc)));
        assert_eq!(
            theme.color(Role::Highlight),
            Some(Color::hex(0x112233).alpha(128.0 / 255.0))
        );
        assert_eq!(theme.color(Role::Strong), None);
        assert!(theme.quote_italic);
        for bad in [
            "[]",
            r#"{"colors":{"heading":"blue"}}"#,
            r##"{"colors":{"headnig":"#000"}}"##,
            r#"{"quoteItalic":1}"#,
        ] {
            assert!(MarkdownTheme::parse(bad).is_err(), "{bad}");
        }
    }
}
