use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A published version: `X.Y.Z`, or its beta `X.Y.Z-beta.N`. Nothing else is one: neither a local
/// build's `0.0.0-local` nor the release that holds the emulators, `cores-1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version {
    number: [u32; 3],
    beta: Option<u32>,
}

impl Version {
    pub fn is_beta(self) -> bool {
        self.beta.is_some()
    }
}

impl FromStr for Version {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let refused = || format!("{text:?} is not a version");
        let number = |part: &str| {
            let plain = part.bytes().all(|byte| byte.is_ascii_digit());
            plain.then(|| part.parse().ok()).flatten()
        };
        let (core, beta) = match text.split_once('-') {
            Some((core, rest)) => {
                let beta = rest.strip_prefix("beta.").and_then(number);
                (core, Some(beta.ok_or_else(refused)?))
            }
            None => (text, None),
        };
        let parts: Option<Vec<u32>> = core.split('.').map(number).collect();
        let number = parts.and_then(|parts| parts.try_into().ok());
        Ok(Self {
            number: number.ok_or_else(refused)?,
            beta,
        })
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        // A release comes after all its betas.
        let rank = |version: &Self| (version.number, version.beta.unwrap_or(u32::MAX));
        rank(self).cmp(&rank(other))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.number;
        write!(f, "{major}.{minor}.{patch}")?;
        match self.beta {
            Some(beta) => write!(f, "-beta.{beta}"),
            None => Ok(()),
        }
    }
}

impl TryFrom<String> for Version {
    type Error = String;

    fn try_from(text: String) -> Result<Self, String> {
        text.parse()
    }
}

impl From<Version> for String {
    fn from(version: Version) -> Self {
        version.to_string()
    }
}
