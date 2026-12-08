use std::collections::BTreeMap;

use resand::res_value::{ResValue, ResValueType};
use resand::xmltree::XMLTree;
use tracing::debug;

use super::record::{self, APPLICATION, META, NAME, NAME_ID, ROOT, VALUE, VALUE_ID, Value};

const RESOURCE: &str = "resource";

pub(super) fn apply(tree: &mut XMLTree, wanted: &BTreeMap<String, String>) -> Result<usize, String> {
    let mut changed = 0;

    for (name, text) in wanted {
        changed += usize::from(set(tree, name, typed(text))?);
    }

    Ok(changed)
}

fn typed(text: &str) -> Value<'_> {
    match text {
        "true" => Value::Typed(ResValueType::IntBoolean(true.into())),
        "false" => Value::Typed(ResValueType::IntBoolean(false.into())),
        _ => integer(text).map_or(Value::Text(text), |number| Value::Typed(ResValueType::IntDec(number.cast_unsigned()))),
    }
}

fn integer(text: &str) -> Option<i32> {
    let digits = text.strip_prefix('-').unwrap_or(text);

    (!digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit())).then(|| text.parse().ok()).flatten()
}

fn set(tree: &mut XMLTree, name: &str, value: Value<'_>) -> Result<bool, String> {
    let XMLTree { root, string_pool: pool, resource_map, .. } = &mut *tree;
    let Some(node) = root
        .get_element_mut(&[ROOT, APPLICATION], pool)
        .and_then(|application| application.children.iter_mut().find(|node| record::is_meta(node, name, pool)))
    else {
        debug!(name = %name, "The patch adds meta-data");
        record::add(tree, name, META, &[(NAME, NAME_ID, Value::Text(name)), (VALUE, VALUE_ID, value)], true)?;
        return Ok(true);
    };

    let resourced = node.get_attribute(RESOURCE, pool).is_some();
    let same = node.get_attribute(VALUE, pool).is_some_and(|held| match (held.typed_value.data, value) {
        (ResValueType::String(text), Value::Text(wanted)) => text.resolve(pool) == Some(wanted),
        (data, Value::Typed(wanted)) => data == wanted,
        _ => false,
    });

    if same && !resourced {
        return Ok(false);
    }

    let Some(space) = node.get_attribute(NAME, pool).map(|named| named.ns) else {
        return Err(format!("The meta-data {name} in AndroidManifest.xml has no android namespace"));
    };

    debug!(name = %name, "The patch replaces meta-data");
    node.element.attributes.retain(|attribute| attribute.name.resolve(pool) != Some(RESOURCE));

    let value = match value {
        Value::Text(text) => ResValue::new_str(text.into(), pool),
        Value::Typed(data) => ResValue::new(data),
    };
    let placed = node.insert_attribute(VALUE.into(), value, pool, resource_map.as_mut(), Some(VALUE_ID.into()));
    placed.ns = space;

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(text: &str) -> Result<ResValueType, &str> {
        match typed(text) {
            Value::Typed(data) => Ok(data),
            Value::Text(text) => Err(text),
        }
    }

    // Firebase reads these with getBoolean, which ignores a string "true".
    #[test]
    fn a_value_is_typed_as_aapt_would() {
        assert_eq!(kind("true"), Ok(ResValueType::IntBoolean(true.into())));
        assert_eq!(kind("false"), Ok(ResValueType::IntBoolean(false.into())));
        assert_eq!(kind("12"), Ok(ResValueType::IntDec(12)));
        assert_eq!(kind("-5"), Ok(ResValueType::IntDec(0xFFFF_FFFB)));

        for text in ["True", "+5", "1.5", "-", "2147483648", "0x10", "on"] {
            assert_eq!(kind(text), Err(text));
        }
    }
}
