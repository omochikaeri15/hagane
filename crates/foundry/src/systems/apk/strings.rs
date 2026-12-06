use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use tracing::{debug, error};

use super::merge::Table;

pub(crate) fn apply(table: Option<&Path>, wanted: &BTreeMap<String, String>) -> Result<bool, String> {
    if wanted.is_empty() {
        return Ok(false);
    }

    let Some(path) = table else {
        error!("The patch sets strings, but the APK has no resource table");
        return Err("The patch sets strings, but this APK has no resources.arsc".to_string());
    };

    let failed = |reason: String| {
        error!(path = %path.display(), reason = %reason, "The resource table cannot be edited");
        format!("Could not change the APK's strings: {reason}")
    };

    let bytes = fs::read(path).map_err(|reason| failed(reason.to_string()))?;
    let mut parsed = Table::parse(&bytes).map_err(failed)?;
    let mut changed = false;

    for (name, text) in wanted {
        let Some(previous) = parsed.set_string(name, text).map_err(failed)? else {
            error!(name = %name, "The patch sets a string the APK does not have");
            return Err(format!("The patch sets the string {name}, which this APK does not have"));
        };

        if previous != *text {
            debug!(name = %name, "The patch sets a string");
            changed = true;
        }
    }

    if changed {
        fs::write(path, parsed.write().map_err(failed)?).map_err(|reason| failed(reason.to_string()))?;
    }

    Ok(changed)
}
