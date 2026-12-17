//! Read the bullet sections in a stored session summary.

pub(super) fn extract_section_items(content: &str, section_name: &str) -> Vec<String> {
    extract_section_items_capped(content, section_name, usize::MAX)
}

pub(super) fn extract_section_items_capped(
    content: &str,
    section_name: &str,
    limit: usize,
) -> Vec<String> {
    let mut in_section = false;
    let mut items = Vec::new();
    for line in content.lines() {
        if items.len() >= limit {
            break;
        }
        let trimmed = line.trim();
        if trimmed.ends_with(':') && !trimmed.starts_with('-') {
            in_section = trimmed.trim_end_matches(':') == section_name;
            continue;
        }
        if in_section && trimmed.starts_with("- ") {
            items.push(trimmed.trim_start_matches("- ").to_string());
        } else if in_section && !trimmed.is_empty() && !trimmed.starts_with("- ") {
            in_section = false;
        }
    }
    items
}
