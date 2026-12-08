use std::ffi::OsString;
use std::path::PathBuf;

use hail_core::secrets::SecretStoreChoice;

pub const ALLOW_LOOPBACK_HTTP: &str = "--allow-loopback-http";

pub const USAGE: &str = "usage:
  hail-cli run [--data-dir DIR] [--secret-store auto|login-keychain|memory]
               [--audio platform|files:DIR] [--sip-ca FILE]... [--allow-loopback-http]
  hail-cli discover [--allow-loopback-http] ADDRESS
  hail-cli version
  hail-cli --help";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioChoice {
    Platform,
    Files(PathBuf),
}

impl AudioChoice {
    pub fn parse(text: &str) -> Result<AudioChoice, UsageError> {
        if text == "platform" {
            return Ok(AudioChoice::Platform);
        }
        let dir = text
            .strip_prefix("files:")
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
            .ok_or_else(|| {
                usage("the audio setting is not platform or files:DIR with an absolute DIR")
            })?;
        Ok(AudioChoice::Files(dir))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOptions {
    pub data_dir: Option<PathBuf>,
    pub secret_store: Option<SecretStoreChoice>,
    pub audio: Option<AudioChoice>,
    pub sip_ca: Vec<PathBuf>,
    pub allow_loopback_http: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Run(RunOptions),
    Discover {
        address: String,
        allow_loopback_http: bool,
    },
    Version,
    Help,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

fn usage(message: impl Into<String>) -> UsageError {
    UsageError(message.into())
}

fn text(value: OsString, what: &str) -> Result<String, UsageError> {
    value
        .into_string()
        .map_err(|_| usage(format!("{what} is not valid UTF-8")))
}

fn split_flag(argument: OsString) -> (OsString, Option<OsString>) {
    let Some(text) = argument.to_str() else {
        return (argument, None);
    };
    match text.split_once('=') {
        Some((name, value)) if name.starts_with("--") => {
            (OsString::from(name), Some(OsString::from(value)))
        }
        _ => (argument, None),
    }
}

fn parse_run(rest: impl Iterator<Item = OsString>) -> Result<RunOptions, UsageError> {
    let mut options = RunOptions {
        data_dir: None,
        secret_store: None,
        audio: None,
        sip_ca: Vec::new(),
        allow_loopback_http: false,
    };
    let mut rest = rest;
    while let Some(argument) = rest.next() {
        let (name, inline) = split_flag(argument);
        let name = text(name, "an option")?;
        let mut value = |name: &str| {
            inline
                .clone()
                .or_else(|| rest.next())
                .ok_or_else(|| usage(format!("{name} needs a value")))
        };
        match name.as_str() {
            "--data-dir" => {
                let value = value("--data-dir")?;
                if value.is_empty() || options.data_dir.replace(PathBuf::from(value)).is_some() {
                    return Err(usage("--data-dir needs one non-empty value"));
                }
            }
            "--secret-store" => {
                let value = text(value("--secret-store")?, "the secret store name")?;
                let choice = value.parse().map_err(|_| {
                    usage("unknown secret store: expected auto, login-keychain or memory")
                })?;
                if options.secret_store.replace(choice).is_some() {
                    return Err(usage("--secret-store was given twice"));
                }
            }
            "--audio" => {
                let value = text(value("--audio")?, "the audio setting")?;
                if options.audio.replace(AudioChoice::parse(&value)?).is_some() {
                    return Err(usage("--audio was given twice"));
                }
            }
            "--sip-ca" => {
                let value = value("--sip-ca")?;
                if value.is_empty() {
                    return Err(usage("--sip-ca needs a non-empty value"));
                }
                options.sip_ca.push(PathBuf::from(value));
            }
            ALLOW_LOOPBACK_HTTP => {
                if inline.is_some() {
                    return Err(usage("--allow-loopback-http takes no value"));
                }
                options.allow_loopback_http = true;
            }
            _ => return Err(usage("unknown option for run")),
        }
    }
    Ok(options)
}

fn parse_discover(arguments: impl Iterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut address: Option<String> = None;
    let mut allow_loopback_http = false;
    for argument in arguments {
        let argument = text(argument, "an argument")?;
        if argument == ALLOW_LOOPBACK_HTTP {
            allow_loopback_http = true;
        } else if argument.starts_with("--") {
            return Err(usage("unknown option for discover"));
        } else if address.replace(argument).is_some() {
            return Err(usage("discover takes one address"));
        }
    }
    let address = address.ok_or_else(|| usage("discover needs an address"))?;
    Ok(Command::Discover {
        address,
        allow_loopback_http,
    })
}

pub fn parse(arguments: impl IntoIterator<Item = OsString>) -> Result<Command, UsageError> {
    let mut arguments = arguments.into_iter();
    let Some(first) = arguments.next() else {
        return Err(usage("a subcommand is required"));
    };
    let first = text(first, "the subcommand")?;
    match first.as_str() {
        "run" => parse_run(arguments).map(Command::Run),
        "discover" => parse_discover(arguments),
        "version" => match arguments.next() {
            None => Ok(Command::Version),
            Some(_) => Err(usage("version takes no arguments")),
        },
        "--help" | "-h" | "help" => Ok(Command::Help),
        _ => Err(usage("unknown subcommand")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(arguments: &[&str]) -> Result<Command, UsageError> {
        parse(arguments.iter().map(OsString::from))
    }

    #[test]
    fn run_takes_both_option_spellings() {
        let expected = Command::Run(RunOptions {
            data_dir: Some(PathBuf::from("/tmp/d")),
            secret_store: Some(SecretStoreChoice::Memory),
            audio: None,
            sip_ca: Vec::new(),
            allow_loopback_http: false,
        });
        assert_eq!(
            parsed(&["run", "--data-dir", "/tmp/d", "--secret-store=memory"]),
            Ok(expected.clone())
        );
        assert_eq!(
            parsed(&["run", "--secret-store", "memory", "--data-dir=/tmp/d"]),
            Ok(expected)
        );
    }

    #[test]
    fn engine_options_and_the_loopback_flag_are_read() {
        assert_eq!(
            parsed(&[
                "run",
                "--audio=files:/a/b",
                "--sip-ca",
                "one.pem",
                "--sip-ca=two.pem",
                "--allow-loopback-http",
            ]),
            Ok(Command::Run(RunOptions {
                data_dir: None,
                secret_store: None,
                audio: Some(AudioChoice::Files(PathBuf::from("/a/b"))),
                sip_ca: vec![PathBuf::from("one.pem"), PathBuf::from("two.pem")],
                allow_loopback_http: true,
            }))
        );
        assert_eq!(
            parsed(&["discover", "--allow-loopback-http", "x.example"]),
            Ok(Command::Discover {
                address: "x.example".to_owned(),
                allow_loopback_http: true,
            })
        );
    }

    #[test]
    fn anything_else_is_a_usage_error() {
        for arguments in [
            &[][..],
            &["frobnicate"],
            &["run", "--password", "x"],
            &["run", "--data-dir"],
            &["run", "--data-dir", "a", "--data-dir", "b"],
            &["run", "--secret-store", "file"],
            &["run", "stray"],
            &["run", "--audio", "speakers"],
            &["run", "--audio", "files:relative/dir"],
            &["run", "--audio", "files:"],
            &["run", "--audio", "platform", "--audio", "platform"],
            &["run", "--sip-ca", ""],
            &["run", "--allow-loopback-http=yes"],
            &["discover"],
            &["discover", "a", "b"],
            &["discover", "--insecure", "a"],
            &["discover", "--allow-loopback-http"],
            &["version", "now"],
        ] {
            assert!(parsed(arguments).is_err(), "{arguments:?}");
        }
    }
}
