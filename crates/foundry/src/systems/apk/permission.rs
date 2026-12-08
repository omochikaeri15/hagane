use resand::string_pool::StringPoolHandler;
use resand::xmltree::{XMLTree, XMLTreeNode};
use tracing::debug;

use super::patch::Change;
use super::record::{self, NAME, NAME_ID, NO_ROOT, ROOT, Value};

const PERMISSIONS: [&str; 2] = ["uses-permission", "uses-permission-sdk-23"];
const PERMISSION: &str = "uses-permission";

pub(crate) fn apply(tree: &mut XMLTree, changes: &[(Change, String)]) -> Result<(usize, usize), String> {
    let (mut removed, mut added) = (0, 0);

    for (change, permission) in changes {
        match change {
            Change::Remove if present(tree, permission)? => {
                debug!(permission = %permission, "The patch removes a permission");
                remove(tree, permission)?;
                removed += 1;
            }
            Change::Add if !present(tree, permission)? => {
                debug!(permission = %permission, "The patch adds a permission");
                record::add(tree, permission, PERMISSION, &[(NAME, NAME_ID, Value::Text(permission))], false)?;
                added += 1;
            }
            _ => {}
        }
    }

    Ok((removed, added))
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
