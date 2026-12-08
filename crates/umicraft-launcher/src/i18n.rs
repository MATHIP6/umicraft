// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher's languages: English and French.
//!
//! Every text the window shows comes from here. Fixed texts are [`Text`]s and
//! the others are methods of [`Language`], so a text missing in one language
//! does not compile. The technical reason inside a warning (a network or file
//! error) stays as the library wrote it, in English.
//!
//! The language is chosen once at start ([`Language::detect`]): the
//! `--lang` option, else the client's own language setting so that the
//! launcher and the game agree, else the system's, else English.

use std::path::Path;

use serde::Deserialize;

use crate::channel::Channel;
use crate::worker::{Failure, Warning, LAUNCHER_URL};

/// A no-break space: French puts one before `:` and `;`.
const NBSP: char = '\u{a0}';

/// A language of the launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// English, the default.
    #[default]
    English,
    /// French.
    French,
}

impl Language {
    /// Every language, in the order a list would show them.
    pub const ALL: [Self; 2] = [Self::English, Self::French];

    /// The language of a code such as `fr`, `fr_FR`, `fr-CA` or
    /// `fr_FR.UTF-8`; `None` for a language the launcher does not have.
    ///
    /// ```
    /// use umicraft_launcher::i18n::Language;
    /// assert_eq!(Language::from_code("fr_FR.UTF-8"), Some(Language::French));
    /// assert_eq!(Language::from_code("en-GB"), Some(Language::English));
    /// assert_eq!(Language::from_code("de_DE"), None);
    /// ```
    #[must_use]
    pub fn from_code(code: &str) -> Option<Self> {
        let primary = code
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match primary.as_str() {
            "en" => Some(Self::English),
            "fr" => Some(Self::French),
            _ => None,
        }
    }

    /// The language to use: `option` (from `--lang`), else the client's
    /// language in `client_options` (its `options.toml`), else the `system`
    /// locale, else English. A missing or unreadable file, or a language the
    /// launcher lacks, passes to the next source.
    #[must_use]
    pub fn detect(option: Option<Self>, client_options: &Path, system: Option<&str>) -> Self {
        option
            .or_else(|| client_language(client_options))
            .or_else(|| system.and_then(Self::from_code))
            .unwrap_or_default()
    }

    /// A fixed text.
    #[must_use]
    pub fn text(self, text: Text) -> &'static str {
        match self {
            Self::English => text.english(),
            Self::French => text.french(),
        }
    }

    /// The name shown for `channel`.
    #[must_use]
    pub fn channel_name(self, channel: Channel) -> &'static str {
        match (self, channel) {
            (_, Channel::Stable) => "Stable",
            (Self::English, Channel::Beta) => "Beta",
            (Self::French, Channel::Beta) => "Bêta",
            (_, Channel::Nightly) => "Nightly",
        }
    }

    /// The selector's accessible name, `Channel: Stable`.
    #[must_use]
    pub fn channel_selector(self, channel: Channel) -> String {
        let name = self.channel_name(channel);
        match self {
            Self::English => format!("Channel: {name}"),
            Self::French => format!("Canal{NBSP}: {name}"),
        }
    }

    /// The one-line note under the versions on an unstable channel.
    #[must_use]
    pub fn channel_note(self, channel: Channel) -> Option<&'static str> {
        match (self, channel) {
            (_, Channel::Stable) => None,
            (Self::English, Channel::Beta) => {
                Some("Beta builds preview the next release and may have bugs.")
            }
            (Self::French, Channel::Beta) => {
                Some("Les bêtas préfigurent la prochaine version et peuvent avoir des bugs.")
            }
            (Self::English, Channel::Nightly) => {
                Some("Nightly builds are untested and may not work.")
            }
            (Self::French, Channel::Nightly) => {
                Some("Les nightly ne sont pas testées et peuvent ne pas fonctionner.")
            }
        }
    }

    /// The channel's description in the channel menu.
    #[must_use]
    pub fn channel_description(self, channel: Channel) -> &'static str {
        match (self, channel) {
            (Self::English, Channel::Stable) => {
                "Released, tested versions. Recommended for everyone."
            }
            (Self::French, Channel::Stable) => "Versions publiées et testées. Recommandé pour tous.",
            (Self::English, Channel::Beta) => {
                "Beta builds preview the next release and may have bugs."
            }
            (Self::French, Channel::Beta) => {
                "Les bêtas préfigurent la prochaine version et peuvent avoir des bugs."
            }
            (Self::English, Channel::Nightly) => {
                "Nightly builds are made from the latest code every night. They are untested and may not work."
            }
            (Self::French, Channel::Nightly) => {
                "Les nightly sont construites chaque nuit depuis le dernier code. Elles ne sont pas testées et peuvent ne pas fonctionner."
            }
        }
    }

    /// The status line while the channel is checked.
    #[must_use]
    pub fn checking_channel(self, channel: Channel) -> String {
        let name = self.channel_name(channel).to_lowercase();
        match self {
            Self::English => format!("Checking the {name} channel…"),
            Self::French => format!("Vérification du canal {name}…"),
        }
    }

    /// The downgrade sentence around its two versions: the text before the
    /// offered version, between the two, and after the installed one.
    #[must_use]
    pub fn downgrade_sentence(self, channel: Channel) -> [String; 3] {
        let name = self.channel_name(channel).to_lowercase();
        match self {
            Self::English => [
                format!("The {name} channel offers "),
                ", older than the installed ".to_owned(),
                ".".to_owned(),
            ],
            Self::French => [
                format!("Le canal {name} propose la "),
                ", plus ancienne que la version installée ".to_owned(),
                ".".to_owned(),
            ],
        }
    }

    /// The button that installs the older `version`.
    #[must_use]
    pub fn install_button(self, version: &str) -> String {
        match self {
            Self::English => format!("Install {version}"),
            Self::French => format!("Installer la {version}"),
        }
    }

    /// The button that keeps the installed `version`.
    #[must_use]
    pub fn keep_button(self, version: &str) -> String {
        match self {
            Self::English => format!("Keep {version}"),
            Self::French => format!("Garder la {version}"),
        }
    }

    /// A byte counter, `4.2 / 16.3 MB` or `4,2 / 16,3 Mo`.
    #[must_use]
    pub fn megabytes(self, done: u64, total: u64) -> String {
        let megabytes = |bytes: u64| self.decimal(bytes as f64 / 1_000_000.0);
        match self {
            Self::English => format!("{} / {} MB", megabytes(done), megabytes(total)),
            Self::French => format!("{} / {}{NBSP}Mo", megabytes(done), megabytes(total)),
        }
    }

    /// A file counter, `1234 / 3170 files`.
    #[must_use]
    pub fn files(self, done: u64, total: u64) -> String {
        match self {
            Self::English => format!("{done} / {total} files"),
            Self::French => format!("{done} / {total} fichiers"),
        }
    }

    /// `value` with one decimal, with the language's decimal separator.
    fn decimal(self, value: f64) -> String {
        let text = format!("{value:.1}");
        match self {
            Self::English => text,
            Self::French => text.replace('.', ","),
        }
    }

    /// The `launcher 0.1.0` caption next to the name.
    #[must_use]
    pub fn launcher_version(self, version: &str) -> String {
        match self {
            Self::English | Self::French => format!("launcher {version}"),
        }
    }

    /// A warning of the worker.
    #[must_use]
    pub fn warning(self, warning: &Warning) -> String {
        match (self, warning) {
            (Self::English, Warning::UpdateCheckFailed(reason)) => {
                format!("Update check failed: {reason}")
            }
            (Self::French, Warning::UpdateCheckFailed(reason)) => {
                format!("La recherche de mise à jour a échoué{NBSP}: {reason}")
            }
            (Self::English, Warning::AssetsIncomplete(reason)) => {
                format!("Mojang assets incomplete ({reason}); the game starts without them")
            }
            (Self::French, Warning::AssetsIncomplete(reason)) => {
                format!("Ressources Mojang incomplètes ({reason}){NBSP}; le jeu démarre sans elles")
            }
            (Self::English, Warning::InstallFailed { version, reason }) => {
                format!("Installing {version} failed: {reason}")
            }
            (Self::French, Warning::InstallFailed { version, reason }) => {
                format!("L'installation de la {version} a échoué{NBSP}: {reason}")
            }
            (_, Warning::LauncherTooOld { required }) => self.launcher_too_old(required),
        }
    }

    /// Why nothing can be launched.
    #[must_use]
    pub fn failure(self, failure: &Failure) -> String {
        match (self, failure) {
            (Self::English, Failure::CannotInstall(reason)) => {
                format!("Cannot install Umicraft: {reason}")
            }
            (Self::French, Failure::CannotInstall(reason)) => {
                format!("Impossible d'installer Umicraft{NBSP}: {reason}")
            }
            (Self::English, Failure::CannotLaunch(reason)) => {
                format!("Cannot start Umicraft: {reason}")
            }
            (Self::French, Failure::CannotLaunch(reason)) => {
                format!("Impossible de lancer Umicraft{NBSP}: {reason}")
            }
            (_, Failure::LauncherTooOld { required }) => self.launcher_too_old(required),
        }
    }

    fn launcher_too_old(self, required: &semver::Version) -> String {
        match self {
            Self::English => format!(
                "This release needs launcher {required} or newer: download it from {LAUNCHER_URL}"
            ),
            Self::French => format!(
                "Cette version demande le launcher {required} ou plus récent{NBSP}: téléchargez-le sur {LAUNCHER_URL}"
            ),
        }
    }

    /// The window when the launcher cannot start.
    #[must_use]
    pub fn startup_error(self, reason: &str) -> String {
        match self {
            Self::English => format!("The launcher cannot start: {reason}"),
            Self::French => format!("Le launcher ne peut pas démarrer{NBSP}: {reason}"),
        }
    }
}

/// The language of the client's `options.toml`, if the launcher has it.
fn client_language(path: &Path) -> Option<Language> {
    #[derive(Deserialize)]
    struct ClientOptions {
        language: Option<ClientLanguage>,
    }
    #[derive(Deserialize)]
    struct ClientLanguage {
        code: String,
    }
    let text = std::fs::read_to_string(path).ok()?;
    let options: ClientOptions = toml::from_str(&text).ok()?;
    Language::from_code(&options.language?.code)
}

/// The fixed texts of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Text {
    /// The caption of the channel selector.
    Channel,
    /// The caption of the installed version.
    Installed,
    /// The caption of the available version.
    Available,
    /// The link to the release notes.
    ReleaseNotes,
    /// No version installed.
    NoneInstalled,
    /// The available version is being checked.
    CheckingRelease,
    /// The available version is unknown, the check failed.
    UnknownOffline,
    /// The Play button.
    Play,
    /// The Retry button.
    Retry,
    /// The client download.
    DownloadingUmicraft,
    /// The local asset check.
    CheckingAssets,
    /// The Mojang version files are being resolved.
    FindingFiles,
    /// The Minecraft client jar download.
    DownloadingClientJar,
    /// The asset index download.
    DownloadingIndex,
    /// The asset objects download.
    DownloadingAssets,
    /// The downgrade choice waits.
    ChooseVersion,
    /// Play is available.
    ReadyToPlay,
    /// The client starts.
    Starting,
    /// Nothing can be launched.
    NothingToLaunch,
}

impl Text {
    fn english(self) -> &'static str {
        match self {
            Self::Channel => "Channel",
            Self::Installed => "Installed",
            Self::Available => "Available",
            Self::ReleaseNotes => "Release notes",
            Self::NoneInstalled => "none",
            Self::CheckingRelease => "checking…",
            Self::UnknownOffline => "unknown (offline)",
            Self::Play => "Play",
            Self::Retry => "Retry",
            Self::DownloadingUmicraft => "Downloading Umicraft",
            Self::CheckingAssets => "Checking the Minecraft 1.8.8 assets…",
            Self::FindingFiles => "Finding the Minecraft 1.8.8 files…",
            Self::DownloadingClientJar => "Downloading the Minecraft 1.8.8 client",
            Self::DownloadingIndex => "Downloading the asset index…",
            Self::DownloadingAssets => "Downloading the Minecraft assets",
            Self::ChooseVersion => "Choose a version to continue.",
            Self::ReadyToPlay => "Ready to play.",
            Self::Starting => "Starting Umicraft…",
            Self::NothingToLaunch => "Nothing to launch.",
        }
    }

    fn french(self) -> &'static str {
        match self {
            Self::Channel => "Canal",
            Self::Installed => "Installée",
            Self::Available => "Disponible",
            Self::ReleaseNotes => "Notes de version",
            Self::NoneInstalled => "aucune",
            Self::CheckingRelease => "vérification…",
            Self::UnknownOffline => "inconnue (hors ligne)",
            Self::Play => "Jouer",
            Self::Retry => "Réessayer",
            Self::DownloadingUmicraft => "Téléchargement d'Umicraft",
            Self::CheckingAssets => "Vérification des ressources de Minecraft 1.8.8…",
            Self::FindingFiles => "Recherche des fichiers de Minecraft 1.8.8…",
            Self::DownloadingClientJar => "Téléchargement de Minecraft 1.8.8",
            Self::DownloadingIndex => "Téléchargement de l'index des ressources…",
            Self::DownloadingAssets => "Téléchargement des ressources",
            Self::ChooseVersion => "Choisissez une version pour continuer.",
            Self::ReadyToPlay => "Prêt à jouer.",
            Self::Starting => "Lancement d'Umicraft…",
            Self::NothingToLaunch => "Rien à lancer.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_options(name: &str, text: Option<&str>) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("umicraft-i18n-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        let path = dir.join("options.toml");
        let _ = std::fs::remove_file(&path);
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
        }
        path
    }

    #[test]
    fn codes_map_to_languages_by_their_primary_tag() {
        for code in ["fr", "FR", "fr_FR", "fr-CA", "fr_BE.UTF-8", "fr@euro"] {
            assert_eq!(Language::from_code(code), Some(Language::French), "{code}");
        }
        for code in ["en", "en_US", "en-GB"] {
            assert_eq!(Language::from_code(code), Some(Language::English), "{code}");
        }
        for code in ["de_DE", "", "C", "POSIX"] {
            assert_eq!(Language::from_code(code), None, "{code}");
        }
    }

    #[test]
    fn the_option_then_the_client_then_the_system_decide() {
        let french_client = temp_options("client", Some("[language]\ncode = \"fr_FR\"\n"));
        let german_client = temp_options("german", Some("[language]\ncode = \"de_DE\"\n"));
        let broken = temp_options("broken", Some("[language"));
        let missing = temp_options("missing", None);

        let detect = Language::detect;
        assert_eq!(
            detect(Some(Language::English), &french_client, Some("fr_FR")),
            Language::English
        );
        assert_eq!(
            detect(None, &french_client, Some("en_US")),
            Language::French
        );
        // A client language the launcher lacks, or no usable file: the system.
        assert_eq!(
            detect(None, &german_client, Some("fr-FR")),
            Language::French
        );
        assert_eq!(detect(None, &broken, Some("fr-FR")), Language::French);
        assert_eq!(detect(None, &missing, Some("fr-FR")), Language::French);
        assert_eq!(detect(None, &missing, Some("de-DE")), Language::English);
        assert_eq!(detect(None, &missing, None), Language::English);
    }

    #[test]
    fn counters_use_the_language_s_units_and_decimal_separator() {
        assert_eq!(
            Language::English.megabytes(4_200_000, 16_300_000),
            "4.2 / 16.3 MB"
        );
        assert_eq!(
            Language::French.megabytes(4_200_000, 16_300_000),
            format!("4,2 / 16,3{NBSP}Mo")
        );
        assert_eq!(Language::French.files(12, 30), "12 / 30 fichiers");
    }

    #[test]
    fn worker_messages_keep_their_reason_and_the_releases_url() {
        let reason = "dns error".to_owned();
        for language in Language::ALL {
            let warning = language.warning(&Warning::UpdateCheckFailed(reason.clone()));
            assert!(warning.ends_with("dns error"), "{warning}");
            let too_old = language.failure(&Failure::LauncherTooOld {
                required: semver::Version::new(0, 2, 0),
            });
            assert!(
                too_old.contains("0.2.0") && too_old.ends_with(LAUNCHER_URL),
                "{too_old}"
            );
        }
        assert!(Language::French
            .failure(&Failure::CannotInstall(reason))
            .starts_with("Impossible d'installer"));
    }

    #[test]
    fn french_texts_differ_from_english_ones() {
        let all = [
            Text::Channel,
            Text::Installed,
            Text::Available,
            Text::ReleaseNotes,
            Text::NoneInstalled,
            Text::CheckingRelease,
            Text::UnknownOffline,
            Text::Play,
            Text::Retry,
            Text::DownloadingUmicraft,
            Text::CheckingAssets,
            Text::FindingFiles,
            Text::DownloadingClientJar,
            Text::DownloadingIndex,
            Text::DownloadingAssets,
            Text::ChooseVersion,
            Text::ReadyToPlay,
            Text::Starting,
            Text::NothingToLaunch,
        ];
        for text in all {
            assert_ne!(text.english(), text.french(), "{text:?} is not translated");
        }
    }
}
