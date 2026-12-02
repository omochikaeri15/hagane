use resand::res_value::{ResValue, ResValueType};
use resand::string_pool::StringPoolHandler;
use resand::xmltree::{XMLTree, XMLTreeNode};
use tracing::error;

pub(super) const ROOT: &str = "manifest";
pub(super) const APPLICATION: &str = "application";
pub(super) const NAME: &str = "name";
pub(super) const NAME_ID: u32 = 0x0101_0003;
pub(super) const NO_ROOT: &str = "AndroidManifest.xml has no manifest element";
const META: &str = "meta-data";
const VALUE: &str = "value";
const VALUE_ID: u32 = 0x0101_0024;
const ANCHOR: &str = "uses-permission";

pub(super) fn text(node: &XMLTreeNode, name: &str, pool: &StringPoolHandler) -> Option<String> {
    match &node.get_attribute(name, pool)?.typed_value.data {
        ResValueType::String(held) => held.resolve(pool).map(str::to_string),
        _ => None,
    }
}

fn is_record(node: &XMLTreeNode, record: &str, pool: &StringPoolHandler) -> bool {
    node.element.name.resolve(pool) == Some(META) && text(node, NAME, pool).as_deref() == Some(record)
}

pub(super) fn take(tree: &mut XMLTree, record: &str) -> Option<String> {
    let pool = &tree.string_pool;
    let application = tree.root.get_element_mut(&[ROOT, APPLICATION], pool)?;

    let value = application.children.iter().find(|node| is_record(node, record, pool)).and_then(|node| text(node, VALUE, pool));
    application.children.retain(|node| !is_record(node, record, pool));

    value
}

pub(super) fn put(tree: &mut XMLTree, record: &str, value: &str) -> Result<(), String> {
    add(tree, record, META, &[(NAME, NAME_ID, record), (VALUE, VALUE_ID, value)], true)
}

pub(super) fn add(tree: &mut XMLTree, label: &str, element: &str, attributes: &[(&str, u32, &str)], inside: bool) -> Result<(), String> {
    let pool = &mut tree.string_pool;
    let Some(root) = tree.root.get_element_mut(&[ROOT], pool) else {
        error!(label, "A manifest change found no manifest element");
        return Err(NO_ROOT.to_string());
    };

    let space = root
        .children
        .iter()
        .find(|node| node.element.name.resolve(pool) == Some(ANCHOR))
        .and_then(|node| node.get_attribute(NAME, pool))
        .or_else(|| root.get_element(&[ROOT, APPLICATION], pool).and_then(|application| application.element.attributes.first()))
        .map(|held| held.ns);

    let Some(space) = space else {
        error!(label, "No android namespace to name a new manifest element with");
        return Err(format!("AndroidManifest.xml has no android namespace to add {label} with"));
    };

    let mut node = XMLTreeNode::new().with_name_str(element.into(), pool).with_line_number(0);

    for (name, id, value) in attributes {
        let placed = node.insert_attribute((*name).into(), ResValue::new_str((*value).into(), pool), pool, tree.resource_map.as_mut(), Some((*id).into()));
        placed.ns = space;
    }

    if !inside {
        let at = root.children.iter().position(|held| held.element.name.resolve(pool) == Some(APPLICATION)).unwrap_or(root.children.len());
        root.children.insert(at, node);
        return Ok(());
    }

    let Some(application) = root.get_element_mut(&[ROOT, APPLICATION], pool) else {
        error!(label, "A manifest record found no application element");
        return Err(format!("AndroidManifest.xml has no application element to note {label} in"));
    };

    application.add_child(node);
    Ok(())
}
