use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use hail_proto::Secret;
use hail_proto::profile::{Account, Codec, CodecList, Policy};
use thiserror::Error;

pub const ENGINE_REMOVE_TIMEOUT: Duration = Duration::from_secs(2);

pub type EngineFuture<'a> = Pin<Box<dyn Future<Output = Result<(), EngineFailure>> + Send + 'a>>;

pub trait AccountEngine: Send + Sync {
    fn apply<'a>(
        &'a self,
        key: &'a str,
        line: &'a Line,
        credentials: SipCredentials,
    ) -> EngineFuture<'a>;

    fn remove<'a>(&'a self, key: &'a str) -> EngineFuture<'a>;
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct EngineFailure(pub String);

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LinePolicy {
    pub srtp_required: Option<bool>,
    pub allowed_codecs: Vec<Codec>,
    pub codecs: Option<CodecList>,
}

impl LinePolicy {
    pub(crate) fn from_policy(policy: &Policy) -> LinePolicy {
        LinePolicy {
            srtp_required: policy.srtp_required,
            allowed_codecs: policy.allowed_codecs.clone(),
            codecs: policy
                .codecs
                .as_ref()
                .and_then(|codecs| codecs.desktop.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub account: Account,
    pub policy: LinePolicy,
}

#[derive(Debug)]
pub struct SipCredentials {
    pub auth_user: String,
    pub password: Secret,
    pub realm: Option<String>,
}
