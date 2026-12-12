//! Settings are resolved for each invocation. CLI values take precedence
//! over the focused app profile, then the global defaults.
use crate::{CaptureScope, Cli, CommandName, Strategy, commands::Commands};
use anyhow::{Context, Result, ensure};
use clap::{ArgMatches, parser::ValueSource};
use serde::Deserialize;
use std::{
    collections::BTreeMap, fs::File, io::Read, os::unix::fs::MetadataExt, path::Path,
    sync::OnceLock,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color(pub f64, pub f64, pub f64);

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let input = String::deserialize(deserializer)?;
        let number = input
            .strip_prefix('#')
            .filter(|s| s.len() == 6 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            .and_then(|s| u32::from_str_radix(s, 16).ok())
            .ok_or_else(|| serde::de::Error::custom("expected a #RRGGBB color"))?;
        let channel = |shift: u32| f64::from((number >> shift) & 255) / 255.;
        Ok(Self(channel(16), channel(8), channel(0)))
    }
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Theme {
    background: Option<Color>,
    foreground: Option<Color>,
    accent: Option<Color>,
    font_size: Option<u8>,
    font_family: Option<String>,
}

pub struct Style {
    pub grid: crate::session::GridKeys,
    pub step_px: u8,
    pub accelerate: bool,
    pub precise: bool,
    pub background: Color,
    pub foreground: Color,
    pub accent: Color,
    pub font_size: f64,
    pub font_family: String,
    pub smooth_scroll: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            grid: Default::default(),
            step_px: 1,
            accelerate: true,
            precise: false,
            background: Color(1., 0.86, 0.32),
            foreground: Color(0.03, 0.06, 0.11),
            accent: Color(0.45, 0.97, 0.86),
            font_size: 16.,
            font_family: "monospace".into(),
            smooth_scroll: false,
        }
    }
}

static STYLE: OnceLock<Style> = OnceLock::new();
pub fn style() -> &'static Style {
    STYLE.get_or_init(Style::default)
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Hints {
    capture_scope: Option<CaptureScope>,
    min_confidence: Option<u8>,
    alphabet: Option<String>,
    strategy: Option<Strategy>,
    lang: Option<String>,
    reverse: Option<bool>,
    repeat: Option<bool>,
    refresh_ms: Option<u64>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Vim {
    capture_scope: Option<CaptureScope>,
    min_confidence: Option<u8>,
    language: Option<String>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Pointer {
    step_px: Option<u8>,
    accelerate: Option<bool>,
    precise: Option<bool>,
    smooth_ms: Option<u64>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Scroll {
    smooth: Option<bool>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Grid {
    row_keys: Option<String>,
    column_keys: Option<String>,
    subgrid_keys: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RecursiveGrid {
    keys: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Settings {
    grid: Grid,
    recursive_grid: RecursiveGrid,
    hints: Hints,
    vim: Vim,
    theme: Theme,
    pointer: Pointer,
    scroll: Scroll,
}

impl Settings {
    fn grid_settings(&self, grid: &mut crate::session::GridKeys) {
        for (src, dest) in [
            (&self.grid.row_keys, &mut grid.row_keys),
            (&self.grid.column_keys, &mut grid.column_keys),
            (&self.grid.subgrid_keys, &mut grid.subgrid_keys),
            (&self.recursive_grid.keys, &mut grid.recursive_keys),
        ] {
            if let Some(s) = src {
                dest.clone_from(s);
            }
        }
    }

    fn check(&self) -> Result<()> {
        let mut grid = crate::session::GridKeys::default();
        self.grid_settings(&mut grid);
        grid.check()?;
        if let Some(step) = self.pointer.step_px {
            ensure!((1..=100).contains(&step), "step_px must be 1..100");
        }

        for value in [self.hints.min_confidence, self.vim.min_confidence]
            .into_iter()
            .flatten()
        {
            ensure!(value <= 100, "min_confidence must be 0..100");
        }
        if let Some(alphabet) = &self.hints.alphabet {
            crate::session::alphabet_keys(alphabet)?;
        }
        if let Some(ms) = self.hints.refresh_ms {
            ensure!(
                ms == 0 || ms >= 500,
                "refresh_ms must be zero or at least 500"
            );
        }
        if let Some(ms) = self.pointer.smooth_ms {
            ensure!(ms <= 2000, "smooth_ms must be 0..2000");
        }
        if let Some(size) = self.theme.font_size {
            ensure!((10..=36).contains(&size), "theme.font_size must be 10..36");
        }
        if let Some(font) = &self.theme.font_family {
            ensure!(
                !font.trim().is_empty() && !font.contains('\0'),
                "invalid font family"
            );
        }
        for lang in [&self.hints.lang, &self.vim.language].into_iter().flatten() {
            ensure!(
                lang.split('+')
                    .all(|l| !l.is_empty()
                        && l.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')),
                "invalid OCR language"
            );
        }
        Ok(())
    }

    fn apply(self, cli: &mut Cli, args: &ArgMatches, style: &mut Style) {
        self.grid_settings(&mut style.grid);
        if let Some(v) = self.pointer.accelerate {
            style.accelerate = v;
        }
        if let Some(v) = self.pointer.precise {
            style.precise = v;
        }
        if let Some(v) = self.pointer.step_px {
            style.step_px = v;
        }
        let explicit = |name: &str| args.value_source(name) == Some(ValueSource::CommandLine);
        if cli.targets.is_none() {
            let (scope, confidence) = match cli.mode {
                CommandName::Hints => (self.hints.capture_scope, self.hints.min_confidence),
                CommandName::Vim => (self.vim.capture_scope, self.vim.min_confidence),
                _ => (None, None),
            };
            if !explicit("capture_scope")
                && let Some(scope) = scope
            {
                cli.capture_scope = scope;
            }
            if !explicit("min_confidence")
                && let Some(n) = confidence
            {
                cli.min_confidence = n;
            }
        }
        if cli.mode == CommandName::Hints {
            let h = self.hints;
            if !explicit("strategy")
                && cli.targets.is_none()
                && let Some(s) = h.strategy
            {
                cli.strategy = s
            }
            if !explicit("alphabet")
                && let Some(s) = h.alphabet
            {
                cli.alphabet = s
            }
            if !explicit("lang")
                && let Some(s) = h.lang
            {
                cli.lang = s
            }
            if !explicit("reverse")
                && let Some(v) = h.reverse
            {
                cli.reverse = v
            }
            if !explicit("refresh_ms")
                && cli.targets.is_none()
                && let Some(ms) = h.refresh_ms
            {
                cli.refresh_ms = ms
            }
            if !cli.once
                && !cli.dump
                && !explicit("repeat")
                && std::env::var_os("KEYDEX_MACRO_STEP").is_none()
                && let Some(v) = h.repeat
            {
                cli.repeat = v
            }
        }
        if cli.mode == CommandName::Vim
            && !explicit("lang")
            && let Some(s) = self.vim.language
        {
            cli.lang = s
        }
        if !explicit("smooth_ms")
            && let Some(ms) = self.pointer.smooth_ms
        {
            cli.smooth_ms = ms
        }
        if let Some(c) = self.theme.background {
            style.background = c
        }
        if let Some(c) = self.theme.foreground {
            style.foreground = c
        }
        if let Some(c) = self.theme.accent {
            style.accent = c
        }
        if let Some(n) = self.theme.font_size {
            style.font_size = n.into()
        }
        if let Some(f) = self.theme.font_family {
            style.font_family = f
        }
        if let Some(s) = self.scroll.smooth {
            style.smooth_scroll = s
        }
    }
}

#[derive(Default)]
struct Config {
    global: Settings,
    apps: BTreeMap<String, Settings>,
}

impl Config {
    fn parse(text: &str) -> Result<Self> {
        let mut table: toml::Table = toml::from_str(text)?;
        let apps: BTreeMap<String, Settings> = table
            .remove("apps")
            .map(|v| v.try_into())
            .transpose()?
            .unwrap_or_default();
        for (app, profile) in &apps {
            ensure!(!app.is_empty(), "empty app ID");
            profile
                .check()
                .with_context(|| format!("invalid profile {app}"))?;
        }
        if let Some(modes) = table.remove("modes") {
            for name in modes
                .as_table()
                .context("modes must be a TOML table")?
                .keys()
            {
                Commands::parse(name, text).with_context(|| format!("invalid mode {name}"))?;
            }
        }
        if table.remove("hooks").is_some() {
            crate::daemon::validate_hooks(text)?;
        }
        if table.remove("macros").is_some() {
            crate::daemon::validate_macros(text)?;
        }
        let global: Settings = toml::Value::Table(table).try_into()?;
        global.check()?;
        Ok(Self { global, apps })
    }
    fn load(path: &Path) -> Result<Self> {
        let mut input = File::open(path)?;
        let meta = input.metadata()?;
        ensure!(
            meta.is_file()
                && meta.uid() == rustix::process::geteuid().as_raw()
                && meta.mode() & 0o022 == 0,
            "config must be a regular file you own without group or other write access"
        );
        let mut text = String::new();
        input.read_to_string(&mut text)?;
        Self::parse(&text)
    }
}
pub fn validate(path: &Path) -> Result<()> {
    Config::load(path)
        .with_context(|| format!("invalid config {}", path.display()))
        .map(drop)
}
pub fn apply(cli: &mut Cli, args: &ArgMatches, path: &Path) -> Result<()> {
    if cli.config.is_none() && !path.try_exists()? {
        return Ok(());
    }
    let mut config =
        Config::load(path).with_context(|| format!("load config {}", path.display()))?;
    let mut style = Style::default();
    config.global.apply(cli, args, &mut style);
    if !config.apps.is_empty()
        && let Some(id) = crate::desktop::app_id()?
        && let Some(app) = config.apps.remove(&id)
    {
        app.apply(cli, args, &mut style);
    }
    let _ = STYLE.set(style);
    Ok(())
}

#[test]
fn explicit_flags_win_over_app_and_global_configuration() {
    use clap::{CommandFactory, FromArgMatches};
    let args = Cli::command().get_matches_from(["keydex", "hints", "--alphabet", "abc", "--once"]);
    let mut cli = Cli::from_arg_matches(&args).unwrap();
    let mut config = Config::parse(
        r##"
        [hints]
        alphabet="asd"
        repeat=true
        strategy="axtree"
        [apps.kitty.hints]
        alphabet="qw"
        strategy="contour"
        [apps.kitty.theme]
        foreground="#ff0080"
        "##,
    )
    .unwrap();
    let mut style = Style::default();
    config.global.apply(&mut cli, &args, &mut style);
    config
        .apps
        .remove("kitty")
        .unwrap()
        .apply(&mut cli, &args, &mut style);
    assert_eq!(cli.alphabet, "abc");
    assert!(!cli.repeat);
    assert_eq!(cli.strategy, Strategy::Contour);
    assert_eq!(style.foreground, Color(1., 0., 128. / 255.));
}

#[test]
fn validates_pointer_steps_and_shortcut_settings() {
    assert!(Config::parse("[pointer]\nstep_px=3\naccelerate=true\nprecise=true").is_ok());
    assert!(Config::parse("[pointer]\nstep_px=0").is_err());
    assert!(Config::parse("[pointer]\nstep_px=101").is_err());
}
