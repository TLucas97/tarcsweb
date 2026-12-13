#![allow(dead_code)]

pub(crate) mod backdrop;
pub(crate) mod carbon;
pub(crate) mod fades;

use gpui::{App, AssetSource, Hsla, IntoElement, Pixels, RenderOnce, Styled, Window, px, rgb, rgba};
use gpui_component::{
    Theme, ThemeMode,
    highlighter::{HighlightTheme, SyntaxColors, ThemeStyle},
};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, OnceLock},
};

pub const UI_FONT: &str = "Lexend";
pub const CODE_FONT: &str = "CaskaydiaCove Nerd Font Mono";

/// Drop-in for gpui_component's `Tooltip::new(..).build(..)` whose text wraps at about 320px and grows in height
/// (web: [data-tip]::after). Theirs keeps the text on one line, past any width set on the box.
pub(crate) struct Tip(gpui::SharedString);

impl Tip {
    pub(crate) fn new(text: impl Into<gpui::SharedString>) -> Self {
        Self(text.into())
    }

    pub(crate) fn build(self, window: &mut Window, cx: &mut App) -> gpui::AnyView {
        use gpui::ParentElement as _;
        let text = self.0;
        gpui_component::tooltip::Tooltip::element(move |_, _| gpui::div().max_w(px(296.)).child(text.clone()))
            .build(window, cx)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct FontChoice {
    pub id: &'static str,
    pub label: &'static str,
    pub family: &'static str,
}

impl FontChoice {
    const fn new(id: &'static str, label: &'static str, family: &'static str) -> Self {
        Self { id, label, family }
    }

    pub fn find(saved: Option<&str>) -> Option<Self> {
        let saved = saved?;
        // Older desktop builds saved the picker label instead of the web ID.
        FONT_CHOICES
            .iter()
            .chain([&LEGACY_CODE_CHOICE])
            .copied()
            .find(|choice| saved == choice.id || saved == choice.label)
    }
}

/// Older desktop pickers offered the code font for App and Messages; a saved one keeps working, off the web list.
const LEGACY_CODE_CHOICE: FontChoice = FontChoice::new("caskaydia", CODE_FONT, CODE_FONT);

pub(crate) const FONT_CHOICES: [FontChoice; 17] = [
    FontChoice::new("lexend", "Lexend", UI_FONT),
    FontChoice::new("noto-serif", "Noto Serif", "Noto Serif App"),
    FontChoice::new("dyslexic", "OpenDyslexic", "Dyslexic Tight"),
    FontChoice::new("roboto-mono", "Roboto Mono", "Roboto Mono"),
    FontChoice::new("roboto-slab", "Roboto Slab", "Roboto Slab"),
    FontChoice::new("bebas", "Bebas Neue", "Bebas Neue"),
    FontChoice::new("jetbrains-mono", "JetBrains Mono", "JetBrains Mono"),
    FontChoice::new("fira-code", "Fira Code", "Fira Code"),
    FontChoice::new("bricolage", "Bricolage Grotesque", "Bricolage Grotesque"),
    FontChoice::new("maven", "Maven Pro", "Maven Pro"),
    FontChoice::new("shantell", "Shantell Sans", "Shantell Sans"),
    FontChoice::new("geist", "Geist", "Geist"),
    FontChoice::new("figtree", "Figtree", "Figtree"),
    FontChoice::new("plex-sans", "IBM Plex Sans", "IBM Plex Sans"),
    FontChoice::new("atkinson-next", "Atkinson Hyperlegible Next", "Atkinson Hyperlegible Next"),
    FontChoice::new("literata", "Literata", "Literata"),
    FontChoice::new("newsreader", "Newsreader", "Newsreader"),
];
pub const OUT: [f32; 4] = [0.23, 1.0, 0.32, 1.0];
pub const EASE: [f32; 4] = [0.25, 0.1, 0.25, 1.0];
pub const EASE_IN_OUT: [f32; 4] = [0.42, 0.0, 0.58, 1.0];
pub const EMPHASIZED: [f32; 4] = [0.4, 0.0, 0.2, 1.0];
pub const GAP: f32 = 12.;

gpui_kit_assets::icon_assets!(ConversationAssets, [GitBranch, Volume2, ArrowDownToLine, FileDiff, Square, Loader]);

#[derive(IntoElement)]
pub(crate) struct ConversationIcon(pub gpui_kit_assets::IconName, pub Pixels);

impl RenderOnce for ConversationIcon {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let path = self.0.path();
        let mut svg = gpui::svg();
        if let Ok(Some(data)) = ConversationAssets.load(path.as_ref()) {
            svg = svg.data(&data);
        }
        svg.size(self.1)
            .flex_shrink_0()
            .text_color(window.text_style().color)
    }
}

pub fn bezier(curve: [f32; 4], t: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    let [x1, y1, x2, y2] = curve;
    let point =
        |p: f32, a, b| 3. * a * p * (1. - p).powi(2) + 3. * b * p * p * (1. - p) + p.powi(3);
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let mid = (lo + hi) / 2.;
        if point(mid, x1, x2) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    point((lo + hi) / 2., y1, y2)
}

#[derive(Default)]
pub struct HoverFade {
    pub hovered: bool,
    target: bool,
    transition: Option<(f32, std::time::Instant)>,
}

impl HoverFade {
    fn value(&self, seconds: f32) -> (f32, bool) {
        let target = if self.target { 1. } else { 0. };
        if let Some((from, at)) = self.transition {
            let fraction = at.elapsed().as_secs_f32() / seconds;
            if fraction < 1. {
                return (from + (target - from) * bezier(EASE, fraction), true);
            }
        }
        (target, false)
    }

    pub fn opacity(&mut self, shown: bool, window: &Window, cx: &App) -> f32 {
        self.opacity_over(shown, 0.14, window, cx)
    }

    pub fn opacity_over(&mut self, shown: bool, seconds: f32, window: &Window, cx: &App) -> f32 {
        if self.target != shown {
            self.transition =
                (!cx.reduce_motion()).then(|| (self.value(seconds).0, std::time::Instant::now()));
            self.target = shown;
        }
        let (value, ongoing) = self.value(seconds);
        if ongoing {
            window.request_animation_frame();
        }
        value
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
    #[default]
    Carbon,
    Forest,
    Kanagawa,
    Flexoki,
    Gruvbox,
    Nord,
    Mist,
}

impl Appearance {
    pub fn is_light(self) -> bool {
        matches!(self, Self::Light | Self::Mist)
    }

    pub fn from_env() -> Self {
        match std::env::var("TARCSWEB_GPUI_THEME").as_deref() {
            Ok("light") => Self::Light,
            Ok("dark") => Self::Dark,
            Ok("forest") => Self::Forest,
            Ok("kanagawa") => Self::Kanagawa,
            Ok("flexoki") => Self::Flexoki,
            Ok("gruvbox") => Self::Gruvbox,
            Ok("nord") => Self::Nord,
            Ok("mist") => Self::Mist,
            _ => Self::Carbon,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Light => Self::Dark,
            Self::Dark => Self::Carbon,
            Self::Carbon => Self::Forest,
            Self::Forest => Self::Kanagawa,
            Self::Kanagawa => Self::Flexoki,
            Self::Flexoki => Self::Gruvbox,
            Self::Gruvbox => Self::Nord,
            Self::Nord => Self::Mist,
            Self::Mist => Self::Light,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Light => crate::i18n::tr("Light"),
            Self::Dark => crate::i18n::tr("Dark"),
            Self::Carbon => crate::i18n::tr("Carbon"),
            Self::Forest => crate::i18n::tr("Forest"),
            Self::Kanagawa => crate::i18n::tr("Kanagawa"),
            Self::Flexoki => crate::i18n::tr("Flexoki"),
            Self::Gruvbox => crate::i18n::tr("Gruvbox"),
            Self::Nord => crate::i18n::tr("Nord"),
            Self::Mist => crate::i18n::tr("Mist"),
        }
    }

    pub fn token(self, name: &str) -> Option<&'static str> {
        let tokens = TOKENS.get_or_init(load_tokens);
        tokens[self as usize].get(name)
            .or_else(|| if self.is_light() { None } else { tokens[Self::Dark as usize].get(name) })
            .or_else(|| tokens[Self::Light as usize].get(name))
            .copied()
    }

    pub fn color(self, name: &str) -> Option<Hsla> {
        let hex = self.token(name)?.strip_prefix('#')?;
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            3 => Some(
                rgb(((value & 0xf00) << 8 | (value & 0x0f0) << 4 | (value & 0x00f)) * 17).into(),
            ),
            6 => Some(rgb(value).into()),
            8 => Some(rgba(value).into()),
            _ => None,
        }
    }

    pub fn syntax_theme(self) -> Arc<HighlightTheme> {
        static THEMES: OnceLock<[Arc<HighlightTheme>; 9]> = OnceLock::new();
        let themes = THEMES.get_or_init(|| {
            [
                Self::Light, Self::Dark, Self::Carbon, Self::Forest, Self::Kanagawa, Self::Flexoki, Self::Gruvbox, Self::Nord,
                Self::Mist,
            ].map(|appearance| {
                let mut theme = if appearance.is_light() {
                    HighlightTheme::default_light()
                } else {
                    HighlightTheme::default_dark()
                }
                .as_ref()
                .clone();
                let token = |name, fallback| -> Option<ThemeStyle> {
                    let color = appearance.token(name).unwrap_or(fallback);
                    serde_json::from_value(serde_json::json!({ "color": color })).ok()
                };
                let keyword = token("--tk-kw", "#8a4f9e");
                let function = token("--tk-fn", "#2f6690");
                let string = token("--green", "#3f7a45");
                let punctuation = token("--muted", "#6f6c63");
                let comment = token("--faint", "#6f6c63");
                let number = token("--red", "#9f2f2d");
                let mut colors = SyntaxColors::default();
                colors.keyword = keyword;
                colors.boolean = keyword;
                colors.variable_special = keyword;
                colors.tag = keyword;
                colors.function = function;
                colors.constructor = function;
                colors.attribute = function;
                colors.type_ = function;
                colors.property = function;
                colors.string = string;
                colors.string_regex = string;
                colors.string_special_symbol = string;
                colors.string_escape = number;
                colors.number = number;
                colors.operator = punctuation;
                colors.punctuation = punctuation;
                colors.punctuation_bracket = punctuation;
                colors.punctuation_delimiter = punctuation;
                colors.comment = comment;
                colors.comment_doc = comment;
                theme.style.syntax = colors;
                Arc::new(theme)
            })
        });
        themes[self as usize].clone()
    }
}

type CssTokens = HashMap<&'static str, &'static str>;
static TOKENS: OnceLock<[CssTokens; 9]> = OnceLock::new();

fn load_tokens() -> [CssTokens; 9] {
    let css = include_str!("../../../web/src/styles.css");
    let root = |selector: &str| {
        let mut tokens = CssTokens::new();
        for (at, _) in css.match_indices(selector) {
            let Some((declarations, _)) = css[at + selector.len()..].split_once('}') else {
                continue;
            };
            for declaration in declarations.split(';') {
                if let Some((name, value)) = declaration.trim().split_once(':')
                    && name.starts_with("--")
                {
                    tokens.insert(name.trim(), value.trim());
                }
            }
        }
        tokens
    };
    let mut base = root(":root{");
    base.extend(root(":root,.conv,.input,.fx-stage,.wt,.wg-layer{"));
    [
        base,
        root(":root[data-theme=dark]{"),
        root(":root[data-theme=dark][data-skin=carbon]{"),
        root(":root[data-theme=dark][data-skin=forest]{"),
        root(":root[data-theme=dark][data-skin=kanagawa]{"),
        root(":root[data-theme=dark][data-skin=flexoki]{"),
        root(":root[data-theme=dark][data-skin=gruvbox]{"),
        root(":root[data-theme=dark][data-skin=nord]{"),
        root(":root[data-theme=light][data-skin=mist]{"),
    ]
}

#[derive(Clone, Copy, Default)]
pub enum TextScale {
    Small,
    #[default]
    Medium,
    Large,
    ExtraLarge,
}

impl TextScale {
    /// The web applies this scale to reading surfaces and the composer.
    pub fn multiplier(self) -> f32 {
        match self {
            Self::Small => 0.82,
            Self::Medium => 0.9,
            Self::Large => 1.,
            Self::ExtraLarge => 1.12,
        }
    }

    /// The web leaves the surrounding interface at a fixed scale.
    pub fn shell_ratio(self) -> f32 {
        1.
    }

    /// Keep explicit shell sizes in their original pixels.
    pub fn shell(self, base: f32) -> Pixels {
        px(base * self.shell_ratio())
    }

    pub fn size(self, role: TypeRole) -> Pixels {
        // Keep the Native's default role sizes as the fixed interface sizes.
        role.scaled(Self::Medium.multiplier())
    }

    /// Match the web type roles inside the conversation and composer.
    pub fn reading_size(self, role: TypeRole) -> Pixels {
        role.scaled(self.multiplier())
    }
}

pub enum TypeRole {
    Caption,
    Meta,
    Ui,
    Body,
    Heading,
}

impl TypeRole {
    pub(crate) fn scaled(self, scale: f32) -> Pixels {
        px(match self {
            Self::Caption => (12. * scale).max(12.),
            Self::Meta => (13. * scale).max(12.),
            Self::Ui => (14. * scale).max(12.),
            Self::Body => 15. * scale,
            Self::Heading => 17. * scale,
        })
    }
}

/// The embedded faces of a family. GPUI matches weights against individual faces on Linux, hence the instances.
fn family_faces(family: &str) -> &'static [&'static [u8]] {
    macro_rules! faces {
        ($($name:literal),+ $(,)?) => {{
            const FACES: &[&[u8]] = &[$(include_bytes!(concat!("../../fonts/", $name))),+];
            FACES
        }};
    }
    match family {
        UI_FONT => faces![
            "lexend-latin.ttf",
            "lexend-latin-ext.ttf",
            "lexend-medium.ttf",
            "lexend-semibold.ttf",
            "lexend-bold.ttf",
        ],
        CODE_FONT => faces!["CaskaydiaCoveNerdFontMono-Regular.ttf", "CaskaydiaCoveNerdFontMono-Bold.ttf"],
        "Noto Serif App" => faces![
            "noto-serif-400.ttf",
            "noto-serif-500.ttf",
            "noto-serif-700.ttf",
            "noto-serif-400-italic.ttf",
            "noto-serif-700-italic.ttf",
        ],
        "Dyslexic Tight" => faces![
            "dyslexic-tight-400.ttf",
            "dyslexic-tight-700.ttf",
            "dyslexic-tight-400-italic.ttf",
            "dyslexic-tight-700-italic.ttf",
        ],
        "Bebas Neue" => faces!["bebas-neue-latin.ttf"],
        "Bricolage Grotesque" => faces![
            "instances/bricolage-grotesque-latin-400.ttf",
            "instances/bricolage-grotesque-latin-500.ttf",
            "instances/bricolage-grotesque-latin-600.ttf",
            "instances/bricolage-grotesque-latin-700.ttf",
            "bricolage-grotesque-latin.ttf",
        ],
        "Fira Code" => faces![
            "instances/fira-code-latin-400.ttf",
            "instances/fira-code-latin-500.ttf",
            "instances/fira-code-latin-600.ttf",
            "instances/fira-code-latin-700.ttf",
            "fira-code-latin.ttf",
        ],
        "JetBrains Mono" => faces![
            "instances/jetbrains-mono-latin-500.ttf",
            "instances/jetbrains-mono-latin-600.ttf",
            "instances/jetbrains-mono-latin-700.ttf",
            "instances/jetbrains-mono-latin-italic-700.ttf",
            "jetbrains-mono-latin.ttf",
            "jetbrains-mono-latin-italic.ttf",
        ],
        "Maven Pro" => faces![
            "instances/maven-pro-latin-500.ttf",
            "instances/maven-pro-latin-600.ttf",
            "instances/maven-pro-latin-700.ttf",
            "maven-pro-latin.ttf",
        ],
        "Roboto Mono" => faces![
            "instances/roboto-mono-latin-500.ttf",
            "instances/roboto-mono-latin-600.ttf",
            "instances/roboto-mono-latin-700.ttf",
            "instances/roboto-mono-latin-italic-700.ttf",
            "roboto-mono-latin.ttf",
            "roboto-mono-latin-italic.ttf",
        ],
        "Roboto Slab" => faces![
            "instances/roboto-slab-latin-500.ttf",
            "instances/roboto-slab-latin-600.ttf",
            "instances/roboto-slab-latin-700.ttf",
            "roboto-slab-latin.ttf",
        ],
        "Shantell Sans" => faces![
            "instances/shantell-sans-latin-400.ttf",
            "instances/shantell-sans-latin-500.ttf",
            "instances/shantell-sans-latin-600.ttf",
            "instances/shantell-sans-latin-700.ttf",
            "instances/shantell-sans-latin-italic-400.ttf",
            "instances/shantell-sans-latin-italic-700.ttf",
            "shantell-sans-latin.ttf",
            "shantell-sans-latin-italic.ttf",
        ],
        "Geist" => faces![
            "instances/geist-400.ttf",
            "instances/geist-500.ttf",
            "instances/geist-600.ttf",
            "instances/geist-700.ttf",
        ],
        "Figtree" => faces![
            "instances/figtree-400.ttf",
            "instances/figtree-500.ttf",
            "instances/figtree-600.ttf",
            "instances/figtree-700.ttf",
        ],
        "IBM Plex Sans" => faces![
            "instances/plex-sans-400.ttf",
            "instances/plex-sans-500.ttf",
            "instances/plex-sans-600.ttf",
            "instances/plex-sans-700.ttf",
        ],
        "Atkinson Hyperlegible Next" => faces![
            "instances/atkinson-next-400.ttf",
            "instances/atkinson-next-500.ttf",
            "instances/atkinson-next-600.ttf",
            "instances/atkinson-next-700.ttf",
        ],
        "Literata" => faces![
            "instances/literata-400.ttf",
            "instances/literata-500.ttf",
            "instances/literata-600.ttf",
            "instances/literata-700.ttf",
            "instances/literata-italic-400.ttf",
            "instances/literata-italic-500.ttf",
            "instances/literata-italic-600.ttf",
            "instances/literata-italic-700.ttf",
        ],
        "Newsreader" => faces![
            "instances/newsreader-400.ttf",
            "instances/newsreader-500.ttf",
            "instances/newsreader-600.ttf",
            "instances/newsreader-700.ttf",
            "instances/newsreader-italic-400.ttf",
            "instances/newsreader-italic-500.ttf",
            "instances/newsreader-italic-600.ttf",
            "instances/newsreader-italic-700.ttf",
        ],
        _ => &[],
    }
}

#[allow(dead_code)] // Wave 2 wires the block renderers.
pub(crate) mod block_motion;
pub(crate) mod dialog;
#[allow(dead_code)] // Wave 2 mounts the layer and migrates its callers.
pub(crate) mod focus_overlay;
pub(crate) mod tooltip;

static LOADED_FAMILIES: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// Loads the embedded families not loaded yet, in one call since each one resets GPUI's font cache.
pub fn load_font_families(families: &[&str], cx: &App) {
    let mut loaded = LOADED_FAMILIES.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut fonts = Vec::new();
    for family in families {
        if !loaded.iter().any(|done| done == family) {
            loaded.push((*family).to_owned());
            fonts.extend(family_faces(family).iter().map(|face| Cow::Borrowed(*face)));
        }
    }
    if fonts.is_empty() {
        return;
    }
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("App fonts could not be loaded: {error}");
    }
}

/// Only the families the saved preferences use load at startup; Settings loads a newly picked one.
pub fn install_fonts(cx: &App) {
    let prefs = crate::panels::NativePreferences::load();
    load_font_families(&[UI_FONT, CODE_FONT, &prefs.app_font(), &prefs.message_font()], cx);
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub appearance: Appearance,
    pub bg: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub line: Hsla,
    pub soft: Hsla,
    pub surface: Hsla,
    pub hover: Hsla,
    pub line2: Hsla,
    pub fill: Hsla,
    pub on_fill: Hsla,
    pub accent: Hsla,
    pub accent_text: Hsla,
    pub selection: Hsla,
    pub amber: Hsla,
    pub amber_bg: Hsla,
    pub amber_line: Hsla,
    pub red: Hsla,
}

impl Palette {
    pub fn new(appearance: Appearance) -> Self {
        let tokens = [
            "--bg",
            "--ink",
            "--muted",
            "--faint",
            "--line",
            "--soft",
            "--surface",
            "--hover",
            "--line2",
            "--fill",
            "--on-fill",
            "--coral",
            "--accent-text",
            "--amber",
            "--amberT",
            "--amberL",
            "--red",
        ];
        let [
            bg,
            ink,
            muted,
            faint,
            line,
            soft,
            surface,
            hover,
            line2,
            fill,
            on_fill,
            accent,
            accent_text,
            amber,
            amber_bg,
            amber_line,
            red,
        ] = tokens.map(|name| {
            appearance
                .color(name)
                .unwrap_or_else(|| panic!("Invalid color token {name}"))
        });
        Self {
            appearance,
            bg,
            ink,
            muted,
            faint,
            line,
            soft,
            surface,
            hover,
            line2,
            fill,
            on_fill,
            accent,
            accent_text,
            selection: match appearance {
                Appearance::Light => rgba(0xb7841f38).into(),
                Appearance::Dark => rgba(0xe8b64c4d).into(),
                _ => accent.opacity(0.28),
            },
            amber,
            amber_bg,
            amber_line,
            red,
        }
    }

    pub fn install(self, window: &mut Window, cx: &mut App) {
        Theme::change(
            if !self.appearance.is_light() {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            },
            Some(window),
            cx,
        );
        Theme::update(cx, |theme| {
            theme.font_family = UI_FONT.into();
            theme.mono_font_family = CODE_FONT.into();
            theme.mono_font_size = px(12.);
            theme.font_size = px(16.);
            theme.background = self.bg;
            theme.foreground = self.ink;
            theme.muted = self.soft;
            theme.muted_foreground = self.faint;
            theme.accent = self.soft;
            theme.accent_foreground = self.ink;
            theme.border = self.line2;
            theme.input = self.line2;
            theme.primary = self.fill;
            theme.primary_foreground = self.on_fill;
            theme.secondary_hover = self.hover;
            // A quiet focus edge, like the web's `box-shadow: 0 0 0 1px var(--muted)`; the caret still carries the accent.
            theme.ring = self.muted.opacity(0.7);
            // The kit's 3px outer band gets clipped by dialog bodies; a tinted 1px edge matches the web.
            theme.focus_ring = false;
            theme.link = self.accent_text;
            theme.selection = self.selection;
            theme.caret = self.accent;
            // Stock popovers (pickers nested in dialogs, dropdown menus) take the web `.pop` surface, not the kit's near-black.
            theme.popover = self.surface;
            theme.popover_foreground = self.ink;
            // The web `--scrim` behind every compact dialog; the kit default is a lighter 20%.
            theme.overlay = match self.appearance {
                Appearance::Light => Hsla::from(gpui::rgb(0x2b2a27)).opacity(0.10),
                Appearance::Dark => gpui::black().opacity(0.35),
                Appearance::Carbon => gpui::black().opacity(0.55),
                Appearance::Mist => Hsla::from(rgb(0x1e2830)).opacity(0.16),
                _ => gpui::black().opacity(0.5),
            };
        });
    }
}
