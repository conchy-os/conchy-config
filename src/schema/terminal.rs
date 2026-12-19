//! Channel `terminal`: terminal experience configuration
//! (`~/.config/conchy/terminal.kdl` and `/usr/share/conchy/defaults/terminal.kdl`).

use anyhow::Result;
use kdl::{KdlDocument, KdlValue};

/// Startup fetch mode executed when opening an interactive terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum FetchMode {
    /// Static 3D Void logo paired with Conchy system info.
    #[default]
    #[serde(rename = "3d-static")]
    ThreeDStatic,
    /// Animated 3D Void logo paired with Conchy system info.
    #[serde(rename = "3d-animated")]
    ThreeDAnimated,
    /// Standard fastfetch output.
    #[serde(rename = "fastfetch")]
    Fastfetch,
    /// Disable startup fetch output.
    #[serde(rename = "off")]
    Off,
}

impl FetchMode {
    pub const ALL: [Self; 4] = [
        Self::ThreeDStatic,
        Self::ThreeDAnimated,
        Self::Fastfetch,
        Self::Off,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::ThreeDStatic => "3d-static",
            Self::ThreeDAnimated => "3d-animated",
            Self::Fastfetch => "fastfetch",
            Self::Off => "off",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "3d-static" => Self::ThreeDStatic,
            "3d-animated" => Self::ThreeDAnimated,
            "fastfetch" => Self::Fastfetch,
            "off" => Self::Off,
            _ => return None,
        })
    }
}

/// Starship prompt style preset managed by Conchy OS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PromptPreset {
    /// Powerline-style directory and Git context with status and tools on the right.
    #[default]
    Informative,
    /// Compact single-line prompt with directory and git branch.
    Minimal,
    /// Two-line developer prompt with context on line 1 and input cursor on line 2.
    TwoLine,
    /// Pure ASCII prompt without Nerd Font glyphs.
    Plain,
}

impl PromptPreset {
    pub const ALL: [Self; 4] = [Self::Informative, Self::Minimal, Self::TwoLine, Self::Plain];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Informative => "informative",
            Self::Minimal => "minimal",
            Self::TwoLine => "two-line",
            Self::Plain => "plain",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "informative" => Self::Informative,
            "minimal" => Self::Minimal,
            "two-line" => Self::TwoLine,
            "plain" => Self::Plain,
            _ => return None,
        })
    }
}

/// Declarative terminal configuration parsed from `terminal.kdl`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerminalConfig {
    pub fetch_mode: FetchMode,
    pub show_logo: bool,
    pub prompt_preset: PromptPreset,
    pub auto_herdr: bool,
}

impl Default for TerminalConfig {
    fn default() -> Self {
        Self {
            fetch_mode: FetchMode::ThreeDStatic,
            show_logo: true,
            prompt_preset: PromptPreset::Informative,
            auto_herdr: true,
        }
    }
}

/// Default KDL template for `terminal.kdl`.
pub fn default_terminal_kdl() -> &'static str {
    r#"// ==============================================================================
// Conchy OS - Terminal & Shell Experience Configuration
// Location: ~/.config/conchy/terminal.kdl or /usr/share/conchy/defaults/terminal.kdl
// ==============================================================================

fetch-mode "3d-static"       // 3d-static, 3d-animated, fastfetch, off
show-logo true               // Show 3D Void / distribution logo in fetch output
prompt-preset "informative"  // informative, minimal, two-line, plain
auto-herdr true              // Auto-start herdr on interactive terminal launch
"#
}

/// Renders a [`TerminalConfig`] into a clean KDL document string.
pub fn render_terminal_kdl(config: &TerminalConfig) -> String {
    format!(
        r#"// ==============================================================================
// Conchy OS - Terminal & Shell Experience Configuration
// Location: ~/.config/conchy/terminal.kdl or /usr/share/conchy/defaults/terminal.kdl
// ==============================================================================

fetch-mode "{}"
show-logo {}
prompt-preset "{}"
auto-herdr {}
"#,
        config.fetch_mode.as_str(),
        config.show_logo,
        config.prompt_preset.as_str(),
        config.auto_herdr,
    )
}

/// Parses `terminal.kdl` into [`TerminalConfig`]. Unknown or invalid values fall
/// back to their defaults.
pub fn parse_terminal_config(doc: &KdlDocument) -> Result<TerminalConfig> {
    let mut cfg = TerminalConfig::default();

    // Support an optional `terminal { ... }` wrapper if written manually, with
    // top-level nodes taking precedence.
    if let Some(children) = doc.get("terminal").and_then(|n| n.children()) {
        apply_scope(children, &mut cfg);
    }
    apply_scope(doc, &mut cfg);

    Ok(cfg)
}

fn apply_scope(doc: &KdlDocument, cfg: &mut TerminalConfig) {
    if let Some(mode) = arg_str(doc, "fetch-mode").and_then(|s| FetchMode::parse(&s)) {
        cfg.fetch_mode = mode;
    }
    if let Some(b) = arg_bool(doc, "show-logo") {
        cfg.show_logo = b;
    }
    if let Some(preset) = arg_str(doc, "prompt-preset").and_then(|s| PromptPreset::parse(&s)) {
        cfg.prompt_preset = preset;
    }
    if let Some(b) = arg_bool(doc, "auto-herdr") {
        cfg.auto_herdr = b;
    }
}

fn arg_bool(doc: &KdlDocument, key: &str) -> Option<bool> {
    match doc.get_arg(key)? {
        KdlValue::Bool(b) => Some(*b),
        _ => None,
    }
}

fn arg_str(doc: &KdlDocument, key: &str) -> Option<String> {
    match doc.get_arg(key)? {
        KdlValue::String(s) | KdlValue::RawString(s) => Some(s.clone()),
        _ => None,
    }
}

/// Renders a complete, valid Starship TOML configuration for the given preset.
pub fn render_starship_toml(preset: PromptPreset) -> &'static str {
    match preset {
        PromptPreset::Informative => {
            r#"# Managed by Conchy OS (;config -> Terminal)
# Preset: informative

"$schema" = 'https://starship.rs/config-schema.json'
add_newline = false
command_timeout = 500

format = "$os$directory$git_branch$git_status$git_state$character"
right_format = "$status$cmd_duration$jobs$direnv$container$python$conda$nodejs$rust$golang$ruby$php$lua$java$dotnet$terraform$kubernetes$aws$azure$gcloud$username$hostname$time"

[os]
disabled = false
style = "fg:#111318 bg:#b6c2ce"
format = "[](fg:#b6c2ce)[ $symbol ]($style)[](fg:#b6c2ce)"

[os.symbols]
Void = ""

[directory]
truncation_length = 4
truncate_to_repo = true
style = "fg:#111318 bg:#56d4dd bold"
read_only = " "
format = "[](fg:#56d4dd)[ $path$read_only ]($style)[](fg:#56d4dd) "

[git_branch]
format = "[](fg:#6bc46d)[ $symbol$branch ]($style)[](fg:#6bc46d) "
style = "fg:#111318 bg:#6bc46d bold"
symbol = " "

[git_status]
format = '([$all_status$ahead_behind]($style) )'
style = "bold yellow"
conflicted = "=$count "
ahead = "⇡$count "
behind = "⇣$count "
diverged = "⇡$ahead_count ⇣$behind_count "
untracked = "?$count "
stashed = '\$ $count '
modified = "!$count "
staged = "+$count "
renamed = "»$count "
deleted = "✘$count "

[git_state]
format = "[$state( $progress_current/$progress_total)]($style) "

[status]
disabled = false
format = "[$symbol$status]($style) "
symbol = "✘ "

[cmd_duration]
min_time = 2000
format = "[󱎫 $duration]($style) "
style = "bold yellow"

[jobs]
format = "[$symbol$number]($style) "
symbol = " "
number_threshold = 1

[direnv]
disabled = false

[python]
format = '[$symbol$version( \($virtualenv\))]($style) '

[kubernetes]
disabled = false

[azure]
disabled = false

[username]
show_always = false
format = "[$user]($style)@"

[hostname]
ssh_only = true
format = "[$hostname]($style) "

[time]
disabled = false
time_format = "%H:%M:%S"
format = "[](fg:#4a5260)[  $time ](fg:#e6edf3 bg:#4a5260)[](fg:#4a5260)"

[character]
success_symbol = "[❯](bold green)"
error_symbol = "[❯](bold red)"
vimcmd_symbol = "[❮](bold green)"
"#
        }
        PromptPreset::Minimal => {
            r#"# Managed by Conchy OS (;config -> Terminal)
# Preset: minimal

"$schema" = 'https://starship.rs/config-schema.json'
add_newline = false
command_timeout = 500

format = "$directory$git_branch$character"

[directory]
truncation_length = 2
truncate_to_repo = true
style = "bold cyan"

[git_branch]
format = "[$branch]($style) "
style = "purple"

[character]
success_symbol = "[❯](bold green)"
error_symbol = "[❯](bold red)"
vimcmd_symbol = "[❮](bold green)"
"#
        }
        PromptPreset::TwoLine => {
            r#"# Managed by Conchy OS (;config -> Terminal)
# Preset: two-line

"$schema" = 'https://starship.rs/config-schema.json'
add_newline = true
command_timeout = 500

format = """$username$hostname$directory$git_branch$git_status$rust$python$nodejs$golang$cmd_duration
$character"""

[username]
show_always = false
format = "[$user]($style)@"
style_user = "bold dimmed white"

[hostname]
ssh_only = true
format = "[$hostname]($style) "
style = "bold dimmed green"

[directory]
truncation_length = 4
truncate_to_repo = true
style = "bold cyan"

[git_branch]
format = "on [$symbol$branch]($style) "
style = "bold purple"

[git_status]
format = '([$all_status$ahead_behind]($style) )'
style = "bold yellow"

[rust]
format = "via [$symbol($version )]($style)"

[python]
format = "via [$symbol($version )]($style)"

[nodejs]
format = "via [$symbol($version )]($style)"

[golang]
format = "via [$symbol($version )]($style)"

[cmd_duration]
min_time = 2000
format = "took [$duration]($style) "
style = "bold yellow"

[character]
success_symbol = "[❯](bold green)"
error_symbol = "[❯](bold red)"
vimcmd_symbol = "[❮](bold green)"
"#
        }
        PromptPreset::Plain => {
            r#"# Managed by Conchy OS (;config -> Terminal)
# Preset: plain

"$schema" = 'https://starship.rs/config-schema.json'
add_newline = false
command_timeout = 500

format = "$directory$git_branch$character"

[directory]
truncation_length = 3
truncate_to_repo = true
read_only = " [ro]"
style = "bold white"

[git_branch]
symbol = ""
format = "([$branch]($style)) "
style = "dimmed white"

[character]
success_symbol = "[>](bold white)"
error_symbol = "[!](bold red)"
vimcmd_symbol = "[<](bold white)"
"#
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_document_matches_default_struct() {
        let doc: KdlDocument = default_terminal_kdl().parse().unwrap();
        assert_eq!(
            parse_terminal_config(&doc).unwrap(),
            TerminalConfig::default()
        );
    }

    #[test]
    fn parses_values_and_ignores_invalid_ones() {
        let doc: KdlDocument = r#"
            fetch-mode "3d-animated"
            show-logo false
            prompt-preset "two-line"
            auto-herdr false
        "#
        .parse()
        .unwrap();
        let cfg = parse_terminal_config(&doc).unwrap();
        assert_eq!(cfg.fetch_mode, FetchMode::ThreeDAnimated);
        assert!(!cfg.show_logo);
        assert_eq!(cfg.prompt_preset, PromptPreset::TwoLine);
        assert!(!cfg.auto_herdr);

        let bad_doc: KdlDocument = r#"
            fetch-mode "unknown-mode"
            show-logo "yes"
            prompt-preset "fancy"
            auto-herdr 1
        "#
        .parse()
        .unwrap();
        assert_eq!(
            parse_terminal_config(&bad_doc).unwrap(),
            TerminalConfig::default()
        );
    }

    #[test]
    fn round_trips_all_variants() {
        for fetch_mode in FetchMode::ALL {
            for prompt_preset in PromptPreset::ALL {
                for show_logo in [false, true] {
                    for auto_herdr in [false, true] {
                        let expected = TerminalConfig {
                            fetch_mode,
                            show_logo,
                            prompt_preset,
                            auto_herdr,
                        };
                        let rendered = render_terminal_kdl(&expected);
                        let doc: KdlDocument = rendered.parse().unwrap();
                        let parsed = parse_terminal_config(&doc).unwrap();
                        assert_eq!(parsed, expected, "rendered:\n{rendered}");
                    }
                }
            }
        }
    }

    #[test]
    fn renders_distinct_managed_starship_presets() {
        let mut rendered = Vec::new();
        for preset in PromptPreset::ALL {
            let toml = render_starship_toml(preset);
            assert!(
                toml.starts_with("# Managed by Conchy OS (;config -> Terminal)\n"),
                "missing managed header for {preset:?}"
            );
            assert!(toml.contains(&format!("# Preset: {}", preset.as_str())));
            assert!(toml.contains("[character]"));
            assert!(toml.contains("format ="));
            assert!(!rendered.contains(&toml), "duplicate preset {preset:?}");
            rendered.push(toml);
        }
    }
}
