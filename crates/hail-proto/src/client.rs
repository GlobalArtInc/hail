use std::fmt;

use sfv::{DictSerializer, Dictionary, KeyRef, ListEntry, Parser, StringRef, TokenRef};

use crate::capabilities::Capability;
use crate::device::Platform;

pub const HEADER_NAME: &str = "Hail-Client";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientInfo {
    pub app: String,
    pub version: String,
    pub core: String,
    pub platform: Platform,
    pub caps: Vec<Capability>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClientInfoError {
    Syntax,
    Missing(&'static str),
    WrongType(&'static str),
    Unencodable(&'static str),
}

impl fmt::Display for ClientInfoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax => f.write_str("Hail-Client is not a structured field dictionary"),
            Self::Missing(key) => write!(f, "Hail-Client lacks `{key}`"),
            Self::WrongType(key) => write!(f, "Hail-Client member `{key}` has the wrong type"),
            Self::Unencodable(key) => write!(f, "Hail-Client member `{key}` cannot be encoded"),
        }
    }
}

impl std::error::Error for ClientInfoError {}

fn entry<'a>(dictionary: &'a Dictionary, name: &str) -> Option<&'a ListEntry> {
    dictionary
        .iter()
        .find(|(key, _)| key.as_str() == name)
        .map(|(_, value)| value)
}

fn string_member(dictionary: &Dictionary, name: &'static str) -> Result<String, ClientInfoError> {
    match entry(dictionary, name).ok_or(ClientInfoError::Missing(name))? {
        ListEntry::Item(item) => item
            .bare_item
            .as_string()
            .map(|value| value.as_str().to_owned())
            .ok_or(ClientInfoError::WrongType(name)),
        ListEntry::InnerList(_) => Err(ClientInfoError::WrongType(name)),
    }
}

fn token_member(dictionary: &Dictionary, name: &'static str) -> Result<String, ClientInfoError> {
    match entry(dictionary, name).ok_or(ClientInfoError::Missing(name))? {
        ListEntry::Item(item) => item
            .bare_item
            .as_token()
            .map(|value| value.as_str().to_owned())
            .ok_or(ClientInfoError::WrongType(name)),
        ListEntry::InnerList(_) => Err(ClientInfoError::WrongType(name)),
    }
}

fn key(name: &'static str) -> Result<&'static KeyRef, ClientInfoError> {
    KeyRef::from_str(name).map_err(|_| ClientInfoError::Unencodable(name))
}

fn string_value<'a>(name: &'static str, value: &'a str) -> Result<&'a StringRef, ClientInfoError> {
    StringRef::from_str(value).map_err(|_| ClientInfoError::Unencodable(name))
}

fn token_value<'a>(name: &'static str, value: &'a str) -> Result<&'a TokenRef, ClientInfoError> {
    TokenRef::from_str(value).map_err(|_| ClientInfoError::Unencodable(name))
}

impl ClientInfo {
    pub fn parse(value: &str) -> Result<Self, ClientInfoError> {
        let dictionary: Dictionary = Parser::new(value)
            .parse()
            .map_err(|_| ClientInfoError::Syntax)?;
        let caps = match entry(&dictionary, "caps") {
            None => Vec::new(),
            Some(ListEntry::InnerList(list)) => list
                .items
                .iter()
                .filter_map(|item| item.bare_item.as_token())
                .map(|token| Capability::from(token.as_str()))
                .filter(Capability::is_known)
                .collect(),
            Some(ListEntry::Item(_)) => return Err(ClientInfoError::WrongType("caps")),
        };
        Ok(Self {
            app: string_member(&dictionary, "app")?,
            version: string_member(&dictionary, "version")?,
            core: string_member(&dictionary, "core")?,
            platform: Platform::from(token_member(&dictionary, "platform")?),
            caps,
        })
    }

    pub fn to_header(&self) -> Result<String, ClientInfoError> {
        let mut serializer = DictSerializer::new();
        let _ = serializer.bare_item(key("app")?, string_value("app", &self.app)?);
        let _ = serializer.bare_item(key("version")?, string_value("version", &self.version)?);
        let _ = serializer.bare_item(key("core")?, string_value("core", &self.core)?);
        let _ = serializer.bare_item(
            key("platform")?,
            token_value("platform", self.platform.as_str())?,
        );
        let tokens = self
            .caps
            .iter()
            .map(|cap| token_value("caps", cap.as_str()))
            .collect::<Result<Vec<_>, _>>()?;
        let mut list = serializer.inner_list(key("caps")?);
        for token in tokens {
            let _ = list.bare_item(token);
        }
        drop(list);
        serializer.finish().ok_or(ClientInfoError::Syntax)
    }
}
