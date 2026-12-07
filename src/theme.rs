//! Palette de l'interface alignée sur le schéma de couleurs KDE Plasma.
//!
//! Plasma ne publie pas de variable d'environnement simple pour ses couleurs :
//! elles vivent dans `kdeglobals` (groupe `[Colors:…]`), ou dans le fichier
//! `$XDG_DATA_DIRS/color-schemes/<ColorScheme>.colors` quand la configuration
//! ne fait que le référencer. On lit les deux, la configuration locale étant
//! prioritaire, et on retombe sur une palette sombre si rien n'est trouvé.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};

/// Couleur RVB opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rgb(u8, u8, u8);

impl Rgb {
    fn hex(self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }

    /// Luminance perçue dans `0.0..=1.0`, pour décider d'un texte clair ou sombre.
    fn luma(self) -> f32 {
        (0.299 * f32::from(self.0) + 0.587 * f32::from(self.1) + 0.114 * f32::from(self.2)) / 255.0
    }

    /// Interpolation linéaire : `t = 0.0` donne `self`, `t = 1.0` donne `other`.
    fn mix(self, other: Rgb, t: f32) -> Rgb {
        let channel = |a: u8, b: u8| -> u8 {
            let a = f32::from(a);
            let b = f32::from(b);
            (a + (b - a) * t.clamp(0.0, 1.0)).round().clamp(0.0, 255.0) as u8
        };
        Rgb(
            channel(self.0, other.0),
            channel(self.1, other.1),
            channel(self.2, other.2),
        )
    }

    /// Noir ou blanc, selon ce qui se lit le mieux sur cette couleur.
    fn contrasting_text(self) -> Rgb {
        if self.luma() > 0.55 {
            Rgb(28, 28, 28)
        } else {
            Rgb(255, 255, 255)
        }
    }
}

type Groups = HashMap<String, HashMap<String, String>>;

/// Palette finale exposée au QML, sous forme `#rrggbb`.
pub struct Theme {
    pub page: String,
    pub card: String,
    pub field: String,
    pub border: String,
    pub text: String,
    pub text_muted: String,
    pub text_strong: String,
    pub accent: String,
    pub accent_text: String,
    pub positive: String,
    pub negative: String,
    pub warning: String,
}

impl Theme {
    /// Palette historique de l'application, utilisée sans configuration KDE.
    fn fallback() -> Self {
        Self {
            page: "#0b1220".to_string(),
            card: "#1e293b".to_string(),
            field: "#0b1220".to_string(),
            border: "#334155".to_string(),
            text: "#e2e8f0".to_string(),
            text_muted: "#94a3b8".to_string(),
            text_strong: "#f8fafc".to_string(),
            accent: "#38bdf8".to_string(),
            accent_text: "#0b1220".to_string(),
            positive: "#22c55e".to_string(),
            negative: "#ef4444".to_string(),
            warning: "#eab308".to_string(),
        }
    }

    /// Construit la palette à partir des groupes `[Colors:…]` de KDE.
    ///
    /// Renvoie `None` si aucun fond de fenêtre n'est défini : la configuration
    /// existait mais n'était pas un schéma de couleurs exploitable.
    fn from_groups(groups: &Groups) -> Option<Self> {
        let page = color(groups, "Colors:Window", "BackgroundNormal")?;
        let text = color(groups, "Colors:Window", "ForegroundNormal")
            .or_else(|| color(groups, "Colors:View", "ForegroundNormal"))
            .unwrap_or(Rgb(222, 222, 222));

        // Breeze distingue le fond des fenêtres (Window) de celui des surfaces
        // (Button) et des zones de saisie (View) ; on s'appuie sur cet écart.
        let card = color(groups, "Colors:Button", "BackgroundNormal")
            .or_else(|| color(groups, "Colors:Window", "BackgroundAlternate"))
            .unwrap_or_else(|| page.mix(text, 0.06));
        let field = color(groups, "Colors:View", "BackgroundNormal")
            .unwrap_or_else(|| page.mix(text, 0.04));

        let border = card.mix(text, 0.22);
        let text_muted = color(groups, "Colors:Window", "ForegroundInactive")
            .unwrap_or_else(|| text.mix(page, 0.32));
        let text_strong = if page.luma() < 0.5 {
            text.mix(Rgb(255, 255, 255), 0.45)
        } else {
            text.mix(Rgb(0, 0, 0), 0.45)
        };

        let accent = color(groups, "Colors:Window", "DecorationFocus")
            .or_else(|| color(groups, "Colors:Selection", "BackgroundNormal"))
            .unwrap_or(Rgb(14, 165, 233));
        let accent_text = color(groups, "Colors:Selection", "ForegroundNormal")
            .unwrap_or_else(|| accent.contrasting_text());
        let positive =
            color(groups, "Colors:View", "ForegroundPositive").unwrap_or(Rgb(34, 197, 94));
        let negative =
            color(groups, "Colors:View", "ForegroundNegative").unwrap_or(Rgb(239, 68, 68));
        let warning =
            color(groups, "Colors:View", "ForegroundNeutral").unwrap_or(Rgb(245, 158, 11));

        Some(Self {
            page: page.hex(),
            card: card.hex(),
            field: field.hex(),
            border: border.hex(),
            text: text.hex(),
            text_muted: text_muted.hex(),
            text_strong: text_strong.hex(),
            accent: accent.hex(),
            accent_text: accent_text.hex(),
            positive: positive.hex(),
            negative: negative.hex(),
            warning: warning.hex(),
        })
    }
}

/// Lit la configuration KDE de l'utilisateur et en déduit la palette.
pub fn load() -> Theme {
    let mut groups = Groups::new();

    if let Some(text) = kdeglobals_path().and_then(|path| fs::read_to_string(path).ok()) {
        let kdeglobals = parse_ini(&text);
        // La configuration ne contient souvent que le nom du schéma ; les
        // couleurs sont alors dans le fichier `.colors` installé.
        if let Some(name) = kdeglobals
            .get("General")
            .and_then(|general| general.get("ColorScheme"))
        {
            if let Some(scheme) = find_scheme(name) {
                groups = scheme;
            }
        }
        merge_groups(&mut groups, kdeglobals);
    }

    Theme::from_groups(&groups).unwrap_or_else(Theme::fallback)
}

fn kdeglobals_path() -> Option<PathBuf> {
    let config = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| Path::new(&home).join(".config")))?;
    Some(config.join("kdeglobals"))
}

/// Chemins candidats d'un schéma de couleurs nommé, dans l'ordre de priorité.
fn scheme_candidates(name: &str) -> Vec<PathBuf> {
    let file = format!("{name}.colors");
    let mut dirs: Vec<PathBuf> = Vec::new();

    if let Some(data_home) = env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(data_home));
    }
    if let Some(home) = env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".local/share"));
    }
    if let Some(data_dirs) = env::var_os("XDG_DATA_DIRS") {
        dirs.extend(env::split_paths(&data_dirs));
    }
    dirs.push(PathBuf::from("/usr/share"));

    dirs.into_iter()
        .map(|dir| dir.join("color-schemes").join(&file))
        .collect()
}

fn find_scheme(name: &str) -> Option<Groups> {
    scheme_candidates(name)
        .iter()
        .find_map(|path| fs::read_to_string(path).ok())
        .map(|text| parse_ini(&text))
}

fn merge_groups(into: &mut Groups, from: Groups) {
    for (section, entries) in from {
        into.entry(section).or_default().extend(entries);
    }
}

fn color(groups: &Groups, section: &str, key: &str) -> Option<Rgb> {
    groups
        .get(section)?
        .get(key)
        .and_then(|value| parse_rgb(value))
}

/// Analyse `R,G,B` (format KDE) ou `#rrggbb` (format Qt).
fn parse_rgb(value: &str) -> Option<Rgb> {
    let value = value.trim();
    if let Some(hex) = value.strip_prefix('#') {
        if hex.len() != 6 {
            return None;
        }
        let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&hex[range], 16).ok();
        return Some(Rgb(channel(0..2)?, channel(2..4)?, channel(4..6)?));
    }
    let mut parts = value.split(',').map(|part| part.trim().parse::<u8>().ok());
    Some(Rgb(parts.next()??, parts.next()??, parts.next()??))
}

/// Analyseur INI minimal, suffisant pour `kdeglobals` et les `.colors`.
fn parse_ini(text: &str) -> Groups {
    let mut groups: Groups = HashMap::new();
    let mut current: Option<String> = None;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            current = Some(name.to_string());
        } else if let (Some(section), Some((key, value))) = (&current, line.split_once('=')) {
            groups
                .entry(section.clone())
                .or_default()
                .insert(key.trim().to_string(), value.trim().to_string());
        }
    }

    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    const DARK_SCHEME: &str = "\
[General]
ColorScheme=BreezeDark

[Colors:Button]
BackgroundNormal=54,61,67

[Colors:View]
BackgroundNormal=24,25,29
ForegroundNormal=222,222,222
ForegroundNegative=218,68,83
ForegroundNeutral=246,116,0
ForegroundPositive=39,174,96

[Colors:Selection]
BackgroundNormal=103,79,134
ForegroundNormal=255,255,255

[Colors:Window]
BackgroundNormal=40,46,51
ForegroundNormal=222,222,222
ForegroundInactive=194,194,194
DecorationFocus=137,103,179
";

    #[test]
    fn parses_kde_color_triplets() {
        assert_eq!(parse_rgb("40,46,51"), Some(Rgb(40, 46, 51)));
        assert_eq!(parse_rgb("#2a2e33"), Some(Rgb(42, 46, 51)));
        assert_eq!(parse_rgb("not a color"), None);
    }

    #[test]
    fn ignores_comments_and_keeps_sections_apart() {
        let groups = parse_ini("# comment\n[A]\nkey=1\n; other\n[B]\nkey=2\n");
        assert_eq!(groups["A"]["key"], "1");
        assert_eq!(groups["B"]["key"], "2");
    }

    #[test]
    fn derives_theme_from_dark_scheme() {
        let theme = Theme::from_groups(&parse_ini(DARK_SCHEME)).expect("schéma exploitable");
        assert_eq!(theme.page, "#282e33");
        assert_eq!(theme.card, "#363d43");
        assert_eq!(theme.field, "#18191d");
        assert_eq!(theme.text, "#dedede");
        assert_eq!(theme.text_muted, "#c2c2c2");
        assert_eq!(theme.accent, "#8967b3");
        assert_eq!(theme.accent_text, "#ffffff");
        assert_eq!(theme.positive, "#27ae60");
        assert_eq!(theme.negative, "#da4453");
        assert_eq!(theme.warning, "#f67400");
    }

    #[test]
    fn light_scheme_gets_lighter_strong_text_and_a_visible_border() {
        let light = "\
[Colors:Button]
BackgroundNormal=252,252,252

[Colors:View]
BackgroundNormal=255,255,255

[Colors:Window]
BackgroundNormal=239,240,241
ForegroundNormal=35,38,41
";
        let theme = Theme::from_groups(&parse_ini(light)).expect("schéma exploitable");
        assert_eq!(theme.page, "#eff0f1");
        assert_eq!(theme.card, "#fcfcfc");
        assert_eq!(theme.text, "#232629");
        assert_eq!(theme.text_strong, "#131517");
        assert_ne!(theme.border, theme.card);
        // Le texte reste lisible sur le fond clair.
        assert!(Rgb(35, 38, 41).luma() < 0.5);
    }

    #[test]
    fn unusable_configuration_falls_back_to_the_bundled_palette() {
        assert!(Theme::from_groups(&parse_ini("[General]\nColorScheme=BreezeDark\n")).is_none());
        let fallback = Theme::fallback();
        assert_eq!(fallback.page, "#0b1220");
        assert_eq!(fallback.accent, "#38bdf8");
    }

    #[test]
    fn scheme_candidates_prefer_the_user_data_directory() {
        let candidates = scheme_candidates("BreezeDark");
        assert!(candidates.len() >= 2);
        assert!(candidates
            .iter()
            .all(|p| p.ends_with("color-schemes/BreezeDark.colors")));
    }

    #[test]
    fn contrasting_text_flips_on_light_backgrounds() {
        assert_eq!(Rgb(255, 255, 255).contrasting_text(), Rgb(28, 28, 28));
        assert_eq!(Rgb(16, 16, 16).contrasting_text(), Rgb(255, 255, 255));
    }
}
