//! Matching GPUI displays to niri outputs by connector name.
//!
//! GPUI does not expose a Wayland output's name, but its display UUID is a
//! version 5 UUID of that name in the DNS namespace. Computing the same UUID for each
//! niri output name gives an exact match. If GPUI ever changes that scheme,
//! nothing matches and callers fall back to showing every workspace.

use uuid::Uuid;

pub fn output_uuid(name: &str) -> Uuid {
    Uuid::new_v5(&Uuid::NAMESPACE_DNS, name.as_bytes())
}

pub fn output_for(display: Uuid, names: &[String]) -> Option<String> {
    names
        .iter()
        .find(|name| output_uuid(name) == display)
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|&name| name.to_owned()).collect()
    }

    #[test]
    fn uuid_is_v5_of_the_name_in_the_dns_namespace() {
        assert_eq!(
            output_uuid("eDP-1"),
            Uuid::new_v5(&Uuid::NAMESPACE_DNS, b"eDP-1")
        );
    }

    #[test]
    fn finds_the_matching_name() {
        let found = output_for(output_uuid("DP-1"), &names(&["eDP-1", "DP-1"]));
        assert_eq!(found.as_deref(), Some("DP-1"));
    }

    #[test]
    fn no_match_is_none() {
        assert_eq!(
            output_for(output_uuid("HDMI-A-1"), &names(&["eDP-1"])),
            None
        );
    }
}
