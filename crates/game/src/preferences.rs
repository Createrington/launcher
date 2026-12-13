use launcher_api::ReleaseLevel;
use serde::{de::DeserializeOwned, Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::{
    game_window::WhilePlaying, notices::LauncherUpdates, sources::ContentSite, stored::LastView,
};

macro_rules! plain_settings {
    ($(
        $(#[$attribute:meta])*
        $setting:ident: $kind:ty = $default:expr,
    )*) => {
        /// The launcher settings the window shows exactly as they are stored, each declared once in `plain_settings!` with its type and its default. The file holds the ones the player chose, the window gets them all.
        #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
        #[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
        #[serde(rename_all = "camelCase", default)]
        pub struct Preferences {
            $(
                $(#[$attribute])*
                pub $setting: $kind,
            )*
        }

        impl Default for Preferences {
            fn default() -> Self {
                Self {
                    $($setting: $default,)*
                }
            }
        }

        /// The ones of `Preferences` the player changed. A field left out keeps what is stored.
        #[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
        #[cfg_attr(feature = "bindings", derive(ts_rs::TS))]
        #[serde(rename_all = "camelCase")]
        pub struct PreferencesChange {
            $(
                #[cfg_attr(feature = "bindings", ts(optional))]
                pub $setting: Option<$kind>,
            )*
        }

        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Chosen<'a> {
            $(
                #[serde(skip_serializing_if = "Option::is_none")]
                $setting: Option<&'a $kind>,
            )*
        }

        impl Preferences {
            /// Takes over every setting `change` names.
            pub(crate) fn apply(&mut self, change: PreferencesChange) {
                $(
                    if let Some(chosen) = change.$setting {
                        self.$setting = chosen;
                    }
                )*
            }

            /// Writes the settings that are not at their default, so the file holds only what the player chose.
            pub(crate) fn write_chosen<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                let defaults = Self::default();
                Chosen {
                    $($setting: (self.$setting != defaults.$setting).then_some(&self.$setting),)*
                }
                .serialize(serializer)
            }
        }
    };
}

plain_settings! {
    /// Whether the game of every instance without a choice of its own starts in fullscreen.
    fullscreen: bool = false,
    #[serde(deserialize_with = "readable")]
    while_playing: WhilePlaying = WhilePlaying::default(),
    /// Whether the window minimised for the game comes back once the game closes.
    back_after_game: bool = true,
    /// Whether the worlds played are backed up once the game of every instance without a choice of its own has ended. Off until the player turns it on.
    backups_on_exit: bool = false,
    discord_presence: bool = true,
    /// Whether Discord is told the modpack's name and icon.
    discord_shows_modpack: bool = true,
    /// Whether Discord is told the server the launcher started the game on. Off until the player turns it on: the address may be a private one.
    discord_shows_server: bool = false,
    #[serde(deserialize_with = "readable")]
    start_page: StartPage = StartPage::default(),
    servers_shown: bool = true,
    saves_shown: bool = true,
    screenshots_shown: bool = true,
    schematics_shown: bool = true,
    /// Whether the Add instance window offers the Createrington packs.
    createrington_packs_shown: bool = true,
    /// Whether the Add content and Add instance windows offer CurseForge. Never off together with `modrinth_shown`.
    curseforge_shown: bool = true,
    /// Whether the Add content and Add instance windows offer Modrinth.
    modrinth_shown: bool = true,
    /// The site the Add content and Add instance windows open on.
    #[serde(deserialize_with = "readable")]
    default_site: ContentSite = ContentSite::default(),
    /// The least finished files that count as updates and as a project's newest. Everything until chosen otherwise.
    #[serde(deserialize_with = "readable")]
    update_releases: ReleaseLevel = ReleaseLevel::default(),
    /// Whether the open modpack's content is checked for updates as soon as the launcher opens it, instead of once its Contents page is opened. Off until the player turns it on.
    content_updates_on_start: bool = false,
    #[serde(deserialize_with = "readable")]
    launcher_updates: LauncherUpdates = LauncherUpdates::default(),
    /// Whether the release notes open by themselves after an update.
    release_notes_shown: bool = true,
    finished_notifications: bool = true,
    update_notifications: bool = true,
    crash_notifications: bool = true,
    failure_notifications: bool = true,
    /// Whether a wanted notice also becomes a desktop notification while the window is in the background.
    desktop_notifications: bool = true,
    /// Whether the window wears the system's frame instead of the launcher's own title bar.
    system_window_frame: bool = false,
    /// Whether the launcher's own debug lines are written to its log.
    verbose_logging: bool = false,
    /// Whether an AI client the player runs may call the launcher's tools. Off until the player turns it on.
    ai_clients: bool = false,
    /// Whether an AI client may read the diagnostic report and the logs. They name the computer, the instances and the settings, so not until the player says so.
    #[serde(deserialize_with = "readable")]
    ai_client_logs: Permission = Permission::default(),
    /// Whether an AI client may change what the instances hold. Asked each time until the player chooses otherwise.
    #[serde(deserialize_with = "readable")]
    ai_client_instances: Permission = Permission::Ask,
    #[serde(deserialize_with = "readable")]
    reduce_motion: ReduceMotion = ReduceMotion::default(),
    #[serde(deserialize_with = "readable")]
    theme: Theme = Theme::default(),
    #[serde(deserialize_with = "readable")]
    language: Language = Language::default(),
}

/// What the window shows when the launcher opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum StartPage {
    /// The Library or the modpack that was open when the launcher closed.
    #[default]
    LastOpened,
    Library,
}

/// What the player lets an AI client do in one area of the launcher: nothing, each time after asking in the window, or without asking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    #[default]
    Off,
    Ask,
    Allow,
}

/// Whether the fades and slides of the window play: as the system asks, always reduced, or always played.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum ReduceMotion {
    #[default]
    System,
    On,
    Off,
}

/// The colours of the window: dark, pure black for OLED screens, light, or as the system is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    Dark,
    Oled,
    Light,
    System,
}

/// The language of the window's texts, as a code like `sk`. English until chosen otherwise. Which languages there are is the window's to know: a code it has no texts for shows English.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export, type = "string"))]
#[serde(transparent)]
pub struct Language(String);

impl Language {
    const ENGLISH: &'static str = "en";
    const LONGEST: usize = 16;

    /// The code. It holds letters, digits and hyphens only, so it can be written into a script as it is.
    pub fn code(&self) -> &str {
        &self.0
    }

    fn is_code(text: &str) -> bool {
        (2..=Self::LONGEST).contains(&text.len())
            && text.starts_with(|first: char| first.is_ascii_lowercase())
            && text
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-')
    }
}

impl Default for Language {
    fn default() -> Self {
        Self(Self::ENGLISH.to_owned())
    }
}

impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let code = String::deserialize(deserializer)?;
        if Self::is_code(&code) {
            Ok(Self(code))
        } else {
            Err(serde::de::Error::custom("not the code of a language"))
        }
    }
}

/// The size of the window's text and controls in percent, a step of the range a player can choose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct InterfaceScale(u32);

impl InterfaceScale {
    /// The scale a launcher starts with.
    pub(crate) const DEFAULT: u32 = 100;
    /// The smallest scale a player can choose.
    pub(crate) const LEAST: u32 = 80;
    /// The largest scale a player can choose.
    pub(crate) const MOST: u32 = 150;
    /// The steps between the scales a player can choose.
    pub(crate) const STEP: u32 = 10;

    /// The scale within the range and on a step nearest to `wanted`.
    pub fn nearest(wanted: f64) -> Self {
        if !wanted.is_finite() {
            return Self::default();
        }
        let step = f64::from(Self::STEP);
        let stepped = (wanted / step).round() * step;
        Self(stepped.clamp(f64::from(Self::LEAST), f64::from(Self::MOST)) as u32)
    }

    pub(crate) fn percent(self) -> u32 {
        self.0
    }

    /// The zoom of the window's page, 1 at 100 percent.
    pub fn factor(self) -> f64 {
        f64::from(self.0) / 100.0
    }
}

impl Default for InterfaceScale {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

impl<'de> Deserialize<'de> for InterfaceScale {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let stored = Value::deserialize(deserializer)?;
        Ok(stored.as_f64().map_or_else(Self::default, Self::nearest))
    }
}

/// The Interface scale setting as the window shows it: the scale in effect and the range and step it can be moved in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct InterfaceScaleSetting {
    pub percent: u32,
    pub min: u32,
    pub max: u32,
    pub step: u32,
}

impl From<InterfaceScale> for InterfaceScaleSetting {
    fn from(scale: InterfaceScale) -> Self {
        Self {
            percent: scale.percent(),
            min: InterfaceScale::LEAST,
            max: InterfaceScale::MOST,
            step: InterfaceScale::STEP,
        }
    }
}

/// What the window opens on: the view of the last run, and whether the Library is in front of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct Opening {
    pub last: LastView,
    pub library: bool,
}

impl Opening {
    pub(crate) fn of(last: LastView, page: StartPage) -> Self {
        let library = page == StartPage::Library || last == LastView::Library;
        Self { last, library }
    }
}

/// A stored value this launcher reads, or the default when it cannot read it, so a value of a newer launcher leaves the other settings alone.
pub(crate) fn readable<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let stored = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(stored).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_is_moved_onto_the_nearest_step_within_the_range() {
        for (wanted, percent) in [
            (100.0, 100),
            (114.0, 110),
            (115.0, 120),
            (50.0, 80),
            (400.0, 150),
            (f64::NAN, 100),
        ] {
            assert_eq!(
                InterfaceScale::nearest(wanted).percent(),
                percent,
                "{wanted}"
            );
        }
        assert!((InterfaceScale::nearest(120.0).factor() - 1.2).abs() < f64::EPSILON);
    }

    #[test]
    fn a_language_is_a_code_that_can_stand_in_a_script() {
        for code in ["en", "sk", "pt-BR", "zh-Hans", "fil"] {
            let language: Language = serde_json::from_value(Value::from(code)).unwrap();
            assert_eq!(language.code(), code);
        }
        for refused in [
            "",
            "s",
            "Sk",
            "sk\";alert(1)//",
            "sk<script>",
            "sk sk",
            "a-very-long-code-of-a-language",
        ] {
            assert!(
                serde_json::from_value::<Language>(Value::from(refused)).is_err(),
                "{refused}"
            );
        }
        assert!(serde_json::from_value::<Language>(Value::from(7)).is_err());
        assert_eq!(Language::default().code(), "en");
    }

    #[test]
    fn a_language_this_launcher_cannot_read_is_english_and_leaves_the_rest() {
        let stored: Preferences =
            serde_json::from_str(r#"{"language":"<b>","theme":"light"}"#).unwrap();
        assert_eq!(stored.language, Language::default());
        assert_eq!(stored.theme, Theme::Light);

        let chosen: Preferences = serde_json::from_str(r#"{"language":"sk"}"#).unwrap();
        assert_eq!(chosen.language.code(), "sk");
        let written = serde_json::to_value(Written(&chosen)).unwrap();
        assert_eq!(written, serde_json::json!({ "language": "sk" }));
    }

    struct Written<'a>(&'a Preferences);

    impl Serialize for Written<'_> {
        fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            self.0.write_chosen(serializer)
        }
    }

    #[test]
    fn the_library_start_page_opens_on_the_library_and_keeps_the_last_modpack() {
        let modpack = LastView::Instance {
            id: "a1b2".parse().unwrap(),
        };
        assert_eq!(
            Opening::of(modpack.clone(), StartPage::LastOpened),
            Opening {
                last: modpack.clone(),
                library: false
            }
        );
        assert_eq!(
            Opening::of(modpack.clone(), StartPage::Library),
            Opening {
                last: modpack,
                library: true
            }
        );
        assert!(Opening::of(LastView::Library, StartPage::LastOpened).library);
    }
}
