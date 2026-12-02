use resand::string_pool::StringPoolHandler;
use resand::xmltree::{XMLTree, XMLTreeNode};
use tracing::debug;

use super::patch::Change;
use super::record::{self, NAME, NAME_ID, NO_ROOT, ROOT};

const PERMISSIONS: [&str; 2] = ["uses-permission", "uses-permission-sdk-23"];
const PERMISSION: &str = "uses-permission";
const RECORD: &str = "hagane.permissions";
const ADDED: char = '+';
const REMOVED: char = '-';

pub(crate) fn apply(tree: &mut XMLTree, changes: &[(Change, String)], log: &impl Fn(String)) -> Result<bool, String> {
    let held = record::take(tree, RECORD);

    for token in held.as_deref().unwrap_or_default().split_whitespace() {
        let mut marks = token.chars();

        match (marks.next(), marks.as_str()) {
            (Some(REMOVED), permission) if !present(tree, permission)? => {
                debug!(permission, "Restoring a permission an old patch removed");
                log(format!("Restoring {permission}"));
                record::add(tree, permission, PERMISSION, &[(NAME, NAME_ID, permission)], false)?;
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
                record::add(tree, permission, PERMISSION, &[(NAME, NAME_ID, permission)], false)?;
                effective.push(format!("{ADDED}{permission}"));
            }
            _ => {}
        }
    }

    if !effective.is_empty() {
        record::put(tree, RECORD, &effective.join(" "))?;
    }

    Ok(held.is_some() || !effective.is_empty())
}

fn declares(node: &XMLTreeNode, permission: &str, pool: &StringPoolHandler) -> bool {
    node.element.name.resolve(pool).is_some_and(|name| PERMISSIONS.contains(&name)) && record::text(node, NAME, pool).as_deref() == Some(permission)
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
