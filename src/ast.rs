use anyhow::{bail, Context, Result};
use kdl::{KdlDocument, KdlEntry, KdlNode, KdlValue};

/// Navigates a KdlDocument using a dot-separated path (e.g. "layout.gaps" or "session.socket-wait-timeout")
/// and returns the value as a String if found.
pub fn get_value(doc: &KdlDocument, path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('.').collect();
    if parts.is_empty() {
        return None;
    }

    let mut current_doc = doc;
    for (i, &part) in parts.iter().enumerate() {
        let is_last = i == parts.len() - 1;

        if is_last {
            // Check if node exists and has an argument value
            if let Some(val) = current_doc.get_arg(part) {
                return Some(kdl_value_to_string(val));
            }
            // Or node exists and has a child or prop with this name
            if let Some(node) = current_doc.get(part) {
                // If the node has entries, take the first entry's value
                if let Some(entry) = node.entries().first() {
                    return Some(kdl_value_to_string(entry.value()));
                }
            }
            return None;
        } else {
            // Intermediate node: navigate into its children
            let node = current_doc.get(part)?;
            current_doc = node.children()?;
        }
    }

    None
}

/// Sets or creates a property at the specified dot-separated path.
/// Automatically infers bool, integer, float, or string.
pub fn set_value(doc: &mut KdlDocument, path: &str, raw_value: &str) -> Result<()> {
    let parts: Vec<&str> = path.split('.').collect();
    if parts.is_empty() {
        bail!("Path cannot be empty");
    }

    let val = parse_raw_value(raw_value);

    let mut current_doc = doc;
    for (i, &part) in parts.iter().enumerate() {
        let is_last = i == parts.len() - 1;

        if is_last {
            // Find existing node or create one
            if let Some(existing_node) = current_doc.get_mut(part) {
                // Update first argument or replace entry
                if let Some(entry) = existing_node.entries_mut().first_mut() {
                    *entry = KdlEntry::new(val);
                } else {
                    existing_node.push(KdlEntry::new(val));
                }
            } else {
                // Create new node with argument
                let mut node = KdlNode::new(part);
                node.push(KdlEntry::new(val));
                current_doc.nodes_mut().push(node);
            }
            return Ok(());
        } else {
            // Ensure intermediate node exists
            if current_doc.get(part).is_none() {
                let mut new_node = KdlNode::new(part);
                new_node.ensure_children();
                current_doc.nodes_mut().push(new_node);
            }

            let node = current_doc
                .get_mut(part)
                .with_context(|| format!("Failed to access node {}", part))?;
            current_doc = node.ensure_children();
        }
    }

    Ok(())
}

/// Removes a property at the specified dot-separated path, pruning any ancestor
/// blocks left empty without comments. Returns `true` if a node was removed.
pub fn remove_value(doc: &mut KdlDocument, path: &str) -> bool {
    let parts: Vec<&str> = path.split('.').collect();
    if parts.is_empty() || parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    remove_in(doc, &parts)
}

fn remove_in(doc: &mut KdlDocument, parts: &[&str]) -> bool {
    let Some((first, rest)) = parts.split_first() else {
        return false;
    };
    let Some(pos) = doc.nodes().iter().position(|n| n.name().value() == *first) else {
        return false;
    };
    if rest.is_empty() {
        doc.nodes_mut().remove(pos);
        return true;
    }

    let node = &mut doc.nodes_mut()[pos];
    let removed = match node.children_mut() {
        Some(children) => remove_in(children, rest),
        None => false,
    };
    if removed && is_vacant_block(node) {
        doc.nodes_mut().remove(pos);
    }
    removed
}

fn is_vacant_block(node: &KdlNode) -> bool {
    node.entries().is_empty()
        && node.ty().is_none()
        && node.children().is_some_and(|children| {
            children.nodes().is_empty()
                && !has_comment(children.leading())
                && !has_comment(children.trailing())
        })
}

fn has_comment(text: Option<&str>) -> bool {
    text.is_some_and(|s| s.contains("//") || s.contains("/*"))
}

/// Merges `overlay` onto `base` at the KDL node level, preserving comments from `overlay`.
pub fn merge_documents(base: &KdlDocument, overlay: &KdlDocument) -> KdlDocument {
    let mut merged = base.clone();
    merge_documents_mut(&mut merged, overlay);
    merged
}

/// Merges `overlay` into `base` in place at the KDL node level.
pub fn merge_documents_mut(base: &mut KdlDocument, overlay: &KdlDocument) {
    // List blocks (`- ...`) are replaced as a whole sequence rather than merged element-wise.
    if overlay.nodes().iter().any(|n| n.name().value() == "-") {
        *base = overlay.clone();
        return;
    }

    for o_node in overlay.nodes() {
        let name = o_node.name().value();

        if let Some(key) = keyed_block_key(o_node) {
            if let Some(pos) = base
                .nodes()
                .iter()
                .position(|b| b.name().value() == name && keyed_block_key(b) == Some(key))
            {
                merge_matching_node(&mut base.nodes_mut()[pos], o_node);
            } else {
                base.nodes_mut().push(o_node.clone());
            }
            continue;
        }

        if is_repeatable_node(base, name) {
            base.nodes_mut().push(o_node.clone());
            continue;
        }

        if let Some(pos) = base
            .nodes()
            .iter()
            .position(|b| b.name().value() == name && keyed_block_key(b).is_none())
        {
            merge_matching_node(&mut base.nodes_mut()[pos], o_node);
        } else {
            base.nodes_mut().push(o_node.clone());
        }
    }
}

fn keyed_block_key(node: &KdlNode) -> Option<&str> {
    node.children()?;
    let first = node.entries().first()?;
    if first.name().is_some() {
        return None;
    }
    first.value().as_string()
}

fn is_repeatable_node(base: &KdlDocument, name: &str) -> bool {
    matches!(
        name,
        "window-rule"
            | "layer-rule"
            | "spawn-at-startup"
            | "spawn-sh-at-startup"
            | "workspace"
            | "include"
    ) || base
        .nodes()
        .iter()
        .filter(|n| n.name().value() == name && keyed_block_key(n).is_none())
        .count()
        > 1
}

fn merge_matching_node(base_node: &mut KdlNode, overlay_node: &KdlNode) {
    let both_blocks = overlay_node.children().is_some()
        && base_node.children().is_some()
        && overlay_node.entries().len() == base_node.entries().len()
        && overlay_node.ty() == base_node.ty();

    if both_blocks {
        if let (Some(base_children), Some(overlay_children)) =
            (base_node.children_mut(), overlay_node.children())
        {
            merge_documents_mut(base_children, overlay_children);
        }
        if let Some(leading) = overlay_node.leading() {
            if !leading.trim().is_empty() {
                base_node.set_leading(leading);
            }
        }
        if let Some(trailing) = overlay_node.trailing() {
            if !trailing.trim().is_empty() {
                base_node.set_trailing(trailing);
            }
        }
    } else {
        *base_node = overlay_node.clone();
    }
}

/// Recursively traverses a KdlDocument and returns all leaf properties as (dot_path, value) pairs.
pub fn list_values(doc: &KdlDocument) -> Vec<(String, String)> {
    let mut results = Vec::new();
    traverse_nodes(doc.nodes(), "", &mut results);
    results
}

fn traverse_nodes(nodes: &[KdlNode], prefix: &str, results: &mut Vec<(String, String)>) {
    for node in nodes {
        let name = node.name().value();
        let current_path = if prefix.is_empty() {
            name.to_string()
        } else {
            format!("{}.{}", prefix, name)
        };

        // If the node has entries (values), record them
        if let Some(first) = node.entries().first() {
            results.push((current_path.clone(), kdl_value_to_string(first.value())));
        }

        // If the node has children, recurse
        if let Some(children) = node.children() {
            traverse_nodes(children.nodes(), &current_path, results);
        }
    }
}

/// Converts a KdlValue to its clean string representation
pub fn kdl_value_to_string(val: &KdlValue) -> String {
    match val {
        KdlValue::RawString(s) | KdlValue::String(s) => s.clone(),
        KdlValue::Base10(i) | KdlValue::Base2(i) | KdlValue::Base8(i) | KdlValue::Base16(i) => {
            i.to_string()
        }
        KdlValue::Base10Float(f) => f.to_string(),
        KdlValue::Bool(b) => b.to_string(),
        KdlValue::Null => "null".to_string(),
    }
}

/// Parses a string into the most appropriate KdlValue
pub fn parse_raw_value(s: &str) -> KdlValue {
    if s == "true" {
        return KdlValue::Bool(true);
    }
    if s == "false" {
        return KdlValue::Bool(false);
    }
    if s == "null" {
        return KdlValue::Null;
    }
    if let Ok(i) = s.parse::<i64>() {
        return KdlValue::Base10(i);
    }
    if let Ok(f) = s.parse::<f64>() {
        return KdlValue::Base10Float(f);
    }
    // Default to string
    KdlValue::String(s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_get_value_flat_and_nested() {
        let input = r#"
// Top level comment
socket-wait-timeout 10
autostart true

layout {
    gaps 16
    center-focused-column "never"
}
"#;
        let doc: KdlDocument = input.parse().unwrap();

        assert_eq!(
            get_value(&doc, "socket-wait-timeout"),
            Some("10".to_string())
        );
        assert_eq!(get_value(&doc, "autostart"), Some("true".to_string()));
        assert_eq!(get_value(&doc, "layout.gaps"), Some("16".to_string()));
        assert_eq!(
            get_value(&doc, "layout.center-focused-column"),
            Some("never".to_string())
        );
        assert_eq!(get_value(&doc, "nonexistent"), None);
        assert_eq!(get_value(&doc, "layout.nonexistent"), None);
    }

    #[test]
    fn test_set_value_existing() {
        let input = r#"
layout {
    gaps 16
}
"#;
        let mut doc: KdlDocument = input.parse().unwrap();
        set_value(&mut doc, "layout.gaps", "24").unwrap();

        assert_eq!(get_value(&doc, "layout.gaps"), Some("24".to_string()));
        let rendered = doc.to_string();
        assert!(rendered.contains("24"));
    }

    #[test]
    fn test_set_value_new_nested() {
        let input = r#"
layout {
    gaps 16
}
"#;
        let mut doc: KdlDocument = input.parse().unwrap();
        set_value(&mut doc, "appearance.theme", "dark").unwrap();

        assert_eq!(
            get_value(&doc, "appearance.theme"),
            Some("dark".to_string())
        );
        let rendered = doc.to_string();
        assert!(rendered.contains("appearance"));
        assert!(rendered.contains("dark"));
    }

    #[test]
    fn test_list_values() {
        let input = r#"
socket-wait-timeout 10

layout {
    gaps 16
    border "solid"
}
"#;
        let doc: KdlDocument = input.parse().unwrap();
        let list = list_values(&doc);

        assert!(list
            .iter()
            .any(|(k, v)| k == "socket-wait-timeout" && v == "10"));
        assert!(list.iter().any(|(k, v)| k == "layout.gaps" && v == "16"));
        assert!(list
            .iter()
            .any(|(k, v)| k == "layout.border" && v == "solid"));
    }

    #[test]
    fn test_merge_documents_preserves_defaults_and_user_comments() {
        let base: KdlDocument = r#"
// Factory defaults
bar {
    position "top"
    size 32.0
    modules {
        clock format="%H:%M"
    }
}
service "pipewire" {
    command "pipewire"
    restart "always"
    wait-for-wayland false
}
"#
        .parse()
        .unwrap();

        let overlay: KdlDocument = r#"
// User comment on bar
bar {
    size 40.0 // bigger bar
}
service "pipewire" {
    restart "never"
}
"#
        .parse()
        .unwrap();

        let merged = merge_documents(&base, &overlay);
        assert_eq!(get_value(&merged, "bar.position"), Some("top".to_string()));
        assert_eq!(get_value(&merged, "bar.size"), Some("40".to_string()));
        assert_eq!(
            get_value(&merged, "bar.modules.clock"),
            Some("%H:%M".to_string())
        );

        let rendered = merged.to_string();
        assert!(rendered.contains("// User comment on bar"), "{rendered}");
        assert!(rendered.contains("// bigger bar"), "{rendered}");
        assert!(rendered.contains("command \"pipewire\""), "{rendered}");
        assert!(rendered.contains("restart \"never\""), "{rendered}");
    }

    #[test]
    fn test_remove_value_prunes_empty_parent_and_keeps_comments() {
        let mut doc: KdlDocument = r#"
// Keep header comment
bar {
    position "bottom" // user note
    size 40.0
}
launcher {
    width 700.0
}
"#
        .parse()
        .unwrap();

        assert!(remove_value(&mut doc, "bar.size"));
        assert!(!remove_value(&mut doc, "bar.nonexistent"));
        assert!(remove_value(&mut doc, "launcher.width"));

        let out = doc.to_string();
        assert!(out.contains("// Keep header comment"), "{out}");
        assert!(out.contains("position \"bottom\" // user note"), "{out}");
        assert!(!out.contains("size"), "{out}");
        assert!(!out.contains("launcher"), "{out}");
    }
}
