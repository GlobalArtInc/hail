use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInStep {
    Address,
    Resolving,
    Methods,
    Challenge,
    Browser,
    Provisioning,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodKind {
    Challenge,
    Browser,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MethodWire {
    pub id: String,
    pub label: String,
    pub kind: MethodKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Secret,
    Otp,
    Choice,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChoiceOptionWire {
    pub value: String,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldWire {
    pub name: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
    pub options: Option<Vec<ChoiceOptionWire>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StepErrorWire {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChallengeWire {
    pub step_id: String,
    pub message: Option<String>,
    pub error: Option<StepErrorWire>,
    pub fields: Vec<FieldWire>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInFailure {
    NotFound,
    Tls,
    Offline,
    NeedsUpdate,
    Unavailable,
    Rejected,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignInWire {
    pub step: SignInStep,
    pub address: String,
    pub domain: Option<String>,
    pub organisation: Option<String>,
    pub methods: Vec<MethodWire>,
    pub challenge: Option<ChallengeWire>,
    pub failure: Option<SignInFailure>,
    pub required_version: Option<String>,
    pub busy: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after_secs: Option<u32>,
}

impl Default for SignInWire {
    fn default() -> SignInWire {
        SignInWire {
            step: SignInStep::Address,
            address: String::new(),
            domain: None,
            organisation: None,
            methods: Vec::new(),
            challenge: None,
            failure: None,
            required_version: None,
            busy: false,
            retry_after_secs: None,
        }
    }
}
