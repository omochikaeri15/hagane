use tracing::warn;

use crate::domains::settings::UserKeys;

pub(crate) enum Fault {
    Missing,
    Mismatch,
}

impl Fault {
    pub(crate) fn explain(&self) -> &'static str {
        match self {
            Self::Missing => "Missing keys, add them at Settings > General > Manage Keys",
            Self::Mismatch => "The keys do not match their expected hash. If they changed recently, turn off Enforce Key Validation in Settings > General",
        }
    }
}

pub(crate) fn load(enforce_validation: bool) -> Result<UserKeys, Fault> {
    let user_keys = UserKeys::load();

    if user_keys.is_empty() {
        warn!("No game keys are set");
        return Err(Fault::Missing);
    }

    if enforce_validation && !user_keys.validate().iter().all(|&(k, iv)| k && iv) {
        warn!("The game keys do not match their expected hash");
        return Err(Fault::Mismatch);
    }

    Ok(user_keys)
}

pub(crate) fn verify(enforce_validation: bool, emit_log: &(dyn Fn(String) + Sync)) -> Result<UserKeys, String> {
    emit_log("Validating keys...".to_string());

    match load(enforce_validation) {
        Ok(user_keys) => {
            if enforce_validation {
                emit_log("Keys validated.".to_string());
            }

            Ok(user_keys)
        }
        Err(Fault::Missing) => {
            emit_log("ERROR: Missing keys. Add keys at Settings > General > Manage Keys".to_string());
            Err("Missing keys".to_string())
        }
        Err(Fault::Mismatch) => {
            emit_log("ERROR: Keys do not match expected hash. Make sure you have the correct keys.".to_string());
            emit_log("If the keys have recently changed, you can continue by disabling Enforce Key Validation in Settings > General".to_string());
            Err("Validation failed".to_string())
        }
    }
}
