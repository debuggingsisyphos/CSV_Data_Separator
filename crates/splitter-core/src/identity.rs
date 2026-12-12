use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::hash::{BuildHasher, RandomState};
use std::time::SystemTime;

const ID_HEX_LENGTH: usize = 12;
const SHORT_HASH_LENGTH: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ContentHash(String);

impl ContentHash {
    pub fn of(bytes: &[u8]) -> Self {
        let digest = Sha256::digest(bytes);
        Self(digest.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn short(&self) -> &str {
        &self.0[..SHORT_HASH_LENGTH]
    }

    fn id_part(&self) -> &str {
        &self.0[..ID_HEX_LENGTH]
    }
}

impl fmt::Display for ContentHash {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

fn random_id_part() -> String {
    let random = RandomState::new().hash_one(SystemTime::now());
    format!("{random:0ID_HEX_LENGTH$x}")[..ID_HEX_LENGTH].to_string()
}

macro_rules! prefixed_id {
    ($name:ident, $prefix:literal) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn generate() -> Self {
                Self(format!(concat!($prefix, "_{}"), random_id_part()))
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

prefixed_id!(RecipeId, "rcp");
prefixed_id!(StepId, "stp");
prefixed_id!(ProposalId, "prp");
prefixed_id!(SessionId, "ses");

impl ProposalId {
    pub fn from_content(content: &str) -> Self {
        Self(format!(
            "prp_{}",
            ContentHash::of(content.as_bytes()).id_part()
        ))
    }
}

pub fn now_timestamp() -> String {
    jiff::Timestamp::now()
        .round(jiff::Unit::Second)
        .expect("rounding the current time to seconds cannot overflow")
        .to_string()
}
