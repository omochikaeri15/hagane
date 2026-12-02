use resand::res_value::{ResValue, ResValueType};
use resand::string_pool::StringPoolHandler;
use resand::xmltree::{XMLTree, XMLTreeNode};
use tracing::{debug, error};

use super::patch::Change;

const ROOT: &str = "manifest";
const APPLICATION: &str = "application";
const META: &str = "meta-data";
const PERMISSIONS: [&str; 2] = ["uses-permission", "uses-permission-sdk-23"];
const PERMISSION: &str = "uses-permission";
const NAME: &str = "name";
const VALUE: &str = "value";
const NAME_ID: u32 = 0x0101_0003;
const VALUE_ID: u32 = 0x0101_0024;
const RECORD: &str = "hagane.permissions";
const ADDED: char = '+';
const REMOVED: char = '-';
const NO_ROOT: &str = "AndroidManifest.xml has no manifest element";

pub(crate) fn apply(tree: &mut XMLTree, changes: &[(Change, String)], log: &impl Fn(String)) -> Result<bool, String> {
    let record = recorded(tree)?;

    for token in record.as_deref().unwrap_or_default().split_whitespace() {
        let mut marks = token.chars();

        match (marks.next(), marks.as_str()) {
            (Some(REMOVED), permission) if !present(tree, permission)? => {
                debug!(permission, "Restoring a permission an old patch removed");
                log(format!("Restoring {permission}"));
                add(tree, permission, PERMISSION, &[(NAME, NAME_ID, permission)], false)?;
            }
            (Some(ADDED), permission) => {
                debug!(permission, "Removing a permission an old patch added");
                log(format!("Removing {permission}, the old patch added it"));
                remove(tree, permission)?;
            }
            _ => {}
        }
    }

    let mut effective = Vec::new();

    for (change, permission) in changes {
        match change {
            Change::Remove if present(tree, permission)? => {
                debug!(permission = %permission, "The patch removes a permission");
                log(format!("The patch removes {permission}"));
                remove(tree, permission)?;
                effective.push(format!("{REMOVED}{permission}"));
            }
            Change::Add if !present(tree, permission)? => {
                debug!(permission = %permission, "The patch adds a permission");
                log(format!("The patch adds {permission}"));
                add(tree, permission, PERMISSION, &[(NAME, NAME_ID, permission)], false)?;
                effective.push(format!("{ADDED}{permission}"));
            }
            _ => {}
        }
    }

    if !effective.is_empty() {
        let value = effective.join(" ");
        add(tree, RECORD, META, &[(NAME, NAME_ID, RECORD), (VALUE, VALUE_ID, &value)], true)?;
    }

    Ok(record.is_some() || !effective.is_empty())
}

fn text(node: &XMLTreeNode, name: &str, pool: &StringPoolHandler) -> Option<String> {
    match &node.get_attribute(name, pool)?.typed_value.data {
        ResValueType::String(held) => held.resolve(pool).map(str::to_string),
        _ => None,
    }
}

fn is_record(node: &XMLTreeNode, pool: &StringPoolHandler) -> bool {
    node.element.name.resolve(pool) == Some(META) && text(node, NAME, pool).as_deref() == Some(RECORD)
}

fn declares(node: &XMLTreeNode, permission: &str, pool: &StringPoolHandler) -> bool {
    node.element.name.resolve(pool).is_some_and(|name| PERMISSIONS.contains(&name)) && text(node, NAME, pool).as_deref() == Some(permission)
}

fn recorded(tree: &mut XMLTree) -> Result<Option<String>, String> {
    let pool = &tree.string_pool;
    let Some(application) = tree.root.get_element_mut(&[ROOT, APPLICATION], pool) else {
        return Ok(None);
    };

    let record = application.children.iter().find(|node| is_record(node, pool)).and_then(|node| text(node, VALUE, pool));
    application.children.retain(|node| !is_record(node, pool));

    Ok(record)
}

fn present(tree: &XMLTree, permission: &str) -> Result<bool, String> {
    let pool = &tree.string_pool;
    let root = tree.root.get_element(&[ROOT], pool).ok_or(NO_ROOT)?;

    Ok(root.children.iter().any(|node| declares(node, permission, pool)))
}

fn remove(tree: &mut XMLTree, permission: &str) -> Result<(), String> {
    let pool = &tree.string_pool;
    let root = tree.root.get_element_mut(&[ROOT], pool).ok_or(NO_ROOT)?;

    root.children.retain(|node| !declares(node, permission, pool));
    Ok(())
}

fn add(tree: &mut XMLTree, label: &str, element: &str, attributes: &[(&str, u32, &str)], inside: bool) -> Result<(), String> {
    let pool = &mut tree.string_pool;
    let Some(root) = tree.root.get_element_mut(&[ROOT], pool) else {
        error!(label, "A permission change found no manifest element");
        return Err(NO_ROOT.to_string());
    };

    let space = root
        .children
        .iter()
        .find(|node| node.element.name.resolve(pool) == Some(PERMISSION))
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
        error!(label, "A permission record found no application element");
        return Err(format!("AndroidManifest.xml has no application element to note {label} in"));
    };

    application.add_child(node);
    Ok(())
}
