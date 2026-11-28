// SPDX-License-Identifier: MIT OR Apache-2.0

//! The launcher's command line.
//!
//! ```text
//! umicraft-launcher [--channel stable|beta|nightly] [--lang en|fr] [-- <client arguments>]
//! ```
//!
//! Everything after `--` goes to the client unchanged (for example `--name` or a
//! server address). The rest happens in the window: a downgrade is confirmed
//! there and the client starts on Play.

use std::ffi::OsString;

use crate::channel::Channel;
use crate::i18n::Language;

/// The usage text.
pub const USAGE: &str = "usage: umicraft-launcher [--channel stable|beta|nightly] [--lang en|fr] [-- <client arguments>]
  --channel NAME  follow this channel from now on (default: the saved one, else stable)
  --lang CODE     the window's language (default: the game's, else the system's, else en)";

/// The parsed command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    /// The channel to switch to, `None` to keep the saved one.
    pub channel: Option<Channel>,
    /// The window's language, `None` to detect it.
    pub language: Option<Language>,
    /// Arguments passed through to the client.
    pub client_args: Vec<OsString>,
}

impl LaunchOptions {
    /// Parses the arguments after the program name.
    ///
    /// ```
    /// use umicraft_launcher::channel::Channel;
    /// use umicraft_launcher::options::LaunchOptions;
    /// let options = LaunchOptions::parse(["--channel", "beta", "--", "--name", "me"].map(Into::into)).unwrap();
    /// assert_eq!(options.channel, Some(Channel::Beta));
    /// assert_eq!(options.client_args.len(), 2);
    /// ```
    ///
    /// # Errors
    ///
    /// A message for an unknown option, a missing or unknown channel, or a
    /// non-UTF-8 launcher option.
    pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            let Some(text) = arg.to_str() else {
                return Err(format!("invalid option {arg:?}"));
            };
            match text {
                "--" => {
                    options.client_args.extend(args);
                    break;
                }
                "--channel" => {
                    let name = args.next().ok_or("--channel needs a value")?;
                    let name = name.to_string_lossy();
                    let channel = Channel::from_name(&name)
                        .ok_or_else(|| format!("unknown channel {name:?}"))?;
                    options.channel = Some(channel);
                }
                "--lang" => {
                    let code = args.next().ok_or("--lang needs a value")?;
                    let code = code.to_string_lossy();
                    let language = Language::from_code(&code)
                        .ok_or_else(|| format!("unknown language {code:?} (en or fr)"))?;
                    options.language = Some(language);
                }
                _ => return Err(format!("unknown option {text:?}")),
            }
        }
        Ok(options)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<LaunchOptions, String> {
        LaunchOptions::parse(args.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_keep_the_saved_channel() {
        assert_eq!(parse(&[]), Ok(LaunchOptions::default()));
    }

    #[test]
    fn parses_every_option_and_passes_the_rest_through() {
        let options = parse(&[
            "--channel",
            "nightly",
            "--lang",
            "fr",
            "--",
            "--channel",
            "x",
        ]);
        assert_eq!(
            options,
            Ok(LaunchOptions {
                channel: Some(Channel::Nightly),
                language: Some(Language::French),
                client_args: vec!["--channel".into(), "x".into()],
            })
        );
    }

    #[test]
    fn rejects_unknown_options_and_channels() {
        assert!(parse(&["--frobnicate"]).is_err());
        assert!(parse(&["--channel"]).is_err());
        assert!(parse(&["--channel", "alpha"]).is_err());
        assert!(parse(&["--lang"]).is_err());
        assert!(parse(&["--lang", "de"]).is_err());
        // The options of the text front end are gone with it.
        assert!(parse(&["--yes"]).is_err());
        assert!(parse(&["--no-launch"]).is_err());
    }
}
