use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use resand::xmltree::XMLTree;
use tracing::{debug, error, warn};

use super::merge::Table;
use super::{patch, record};

const RECORD: &str = "hagane.strings";
const SPLIT: char = '=';
const SPLIT_ESCAPED: &str = "%3D";

pub(crate) struct Retitled {
    pub(crate) manifest: bool,
    pub(crate) table: bool,
}

pub(crate) fn apply(tree: &mut XMLTree, table: Option<&Path>, wanted: &BTreeMap<String, String>, log: &impl Fn(String)) -> Result<Retitled, String> {
    let held = record::take(tree, RECORD);

    if held.is_none() && wanted.is_empty() {
        return Ok(Retitled { manifest: false, table: false });
    }

    let Some(path) = table else {
        if wanted.is_empty() {
            warn!("An old patch changed strings, but this APK has no resource table to restore them in");
            return Ok(Retitled { manifest: true, table: false });
        }

        error!("The patch sets strings, but the APK has no resource table");
        return Err("The patch sets strings, but this APK has no resources.arsc".to_string());
    };

    let failed = |reason: String| {
        error!(path = %path.display(), reason = %reason, "The resource table cannot be edited");
        format!("Could not change the APK's strings: {reason}")
    };

    let bytes = fs::read(path).map_err(|reason| failed(reason.to_string()))?;
    let mut parsed = Table::parse(&bytes).map_err(failed)?;

    for token in held.as_deref().unwrap_or_default().split_whitespace() {
        let Some((name, text)) = token.split_once(SPLIT) else { continue; };
        let (name, text) = (decoded(name), decoded(text));

        if parsed.set_string(&name, &text).map_err(failed)?.is_some() {
            debug!(name = %name, "Restoring a string an old patch changed");
            log(format!("Restoring the string {name}"));
        } else {
            warn!(name = %name, "A string an old patch changed is gone from the APK");
        }
    }

    let mut effective = Vec::new();

    for (name, text) in wanted {
        let Some(previous) = parsed.set_string(name, text).map_err(failed)? else {
            error!(name = %name, "The patch sets a string the APK does not have");
            return Err(format!("The patch sets the string {name}, which this APK does not have"));
        };

        if previous != *text {
            debug!(name = %name, "The patch sets a string");
            log(format!("The patch sets the string {name}"));
            effective.push(format!("{}{SPLIT}{}", patch::escape(name).replace(SPLIT, SPLIT_ESCAPED), patch::escape(&previous)));
        }
    }

    fs::write(path, parsed.write().map_err(failed)?).map_err(|reason| failed(reason.to_string()))?;

    if !effective.is_empty() {
        record::put(tree, RECORD, &effective.join(" "))?;
    }

    Ok(Retitled { manifest: held.is_some() || !effective.is_empty(), table: true })
}

fn decoded(token: &str) -> String {
    patch::unescape(token).ok().and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_else(|| token.to_string())
}
