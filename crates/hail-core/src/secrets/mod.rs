mod account;
mod choice;
#[cfg(target_os = "macos")]
mod entitlement;
#[cfg(target_os = "linux")]
mod freedesktop;
#[cfg(any(target_os = "macos", target_os = "ios"))]
mod keychain;
mod open;
#[cfg(test)]
mod testing;
mod text;

pub use self::choice::{SECRET_STORE_ENV, SecretStoreChoice, UnknownSecretStore};
pub use self::open::{Backend, open_secret_store};

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
const SERVICE: &str = "dev.globalart.hail";
