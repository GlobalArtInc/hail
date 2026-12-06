mod error;
mod escape;
mod host;
mod sip;
mod tel;

#[cfg(test)]
mod fuzz_tests;
#[cfg(test)]
mod tests;

pub use error::UriError;

pub const MAX_URI_LEN: usize = 512;
pub const MAX_HOST_LEN: usize = 253;
pub const MAX_NUMBER_SYMBOLS: usize = 32;
pub const SCHEMES: [&str; 4] = ["tel", "sip", "sips", "callto"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Destination {
    Number(String),
    Sip(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialTarget {
    destination: Destination,
    display: String,
}

impl DialTarget {
    pub fn destination(&self) -> &Destination {
        &self.destination
    }

    pub fn display(&self) -> &str {
        &self.display
    }

    pub fn to_uri(&self) -> String {
        match &self.destination {
            Destination::Number(number) => tel::uri(number),
            Destination::Sip(uri) => uri.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scheme {
    Tel,
    Sip,
    Sips,
    Callto,
}

impl Scheme {
    fn of(name: &str) -> Option<Scheme> {
        [Scheme::Tel, Scheme::Sip, Scheme::Sips, Scheme::Callto]
            .into_iter()
            .zip(SCHEMES)
            .find(|(_, known)| name.eq_ignore_ascii_case(known))
            .map(|(scheme, _)| scheme)
    }
}

pub fn has_supported_scheme(input: &str) -> bool {
    input
        .split_once(':')
        .is_some_and(|(scheme, _)| Scheme::of(scheme).is_some())
}

pub fn parse(input: &str) -> Result<DialTarget, UriError> {
    if input.is_empty() {
        return Err(UriError::Empty);
    }
    if input.len() > MAX_URI_LEN {
        return Err(UriError::TooLong);
    }
    if !input.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(UriError::IllegalCharacter);
    }
    let (scheme, rest) = input.split_once(':').ok_or(UriError::UnsupportedScheme)?;
    let target = match Scheme::of(scheme).ok_or(UriError::UnsupportedScheme)? {
        Scheme::Tel => tel::parse(rest)?,
        Scheme::Sip => sip::parse(rest, false)?,
        Scheme::Sips => sip::parse(rest, true)?,
        Scheme::Callto => callto(rest)?,
    };
    if target.to_uri().len() > MAX_URI_LEN {
        return Err(UriError::TooLong);
    }
    Ok(target)
}

fn callto(rest: &str) -> Result<DialTarget, UriError> {
    if let Some((scheme, inner)) = rest.split_once(':') {
        return match Scheme::of(scheme) {
            Some(Scheme::Sip) => sip::parse(inner, false),
            Some(Scheme::Sips) => sip::parse(inner, true),
            Some(Scheme::Tel | Scheme::Callto) | None => Err(UriError::UnsupportedScheme),
        };
    }
    tel::parse(rest)
}
