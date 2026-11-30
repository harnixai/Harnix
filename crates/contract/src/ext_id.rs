//! What an extension package's id is: the one rule the install records and the packages
//! (`harnix-pkg`) both hold an id to, kept here because both depend on this crate
//! and on nothing else in common.

/// Whether `id` can be a package's id: dot-separated segments of lowercase letters, digits
/// and `-`, each starting with a letter, 64 bytes at most. A directory name under the install
/// records' directory is one exactly when this holds, so an id is never a path out of it.
pub fn valid_id(id: &str) -> bool {
    id.len() <= 64
        && id.split('.').all(|segment| {
            let mut chars = segment.chars();
            matches!(chars.next(), Some('a'..='z'))
                && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-'))
        })
}

/// The name a session sees one of a package's tools by: `ext__<id>__<tool>`, the id's `.` as `_`:
/// the engine's tool names are letters, digits, `_` and `-`, starting with a letter, at most 64.
/// An id has no `_` of its own, so no two packages' names meet. The one copy of the rule: the
/// host's check of a descriptor and the packages' crates both name tools by it.
pub fn session_tool_name(id: &str, tool: &str) -> String {
    format!("ext__{}__{tool}", id.replace('.', "_"))
}

#[cfg(test)]
mod tests {
    use super::{session_tool_name, valid_id};

    #[test]
    fn a_tool_is_named_by_its_packages_id_and_its_own_name() {
        assert_eq!(session_tool_name("acme.notes", "search"), "ext__acme_notes__search");
        assert_eq!(session_tool_name("flow", "do-it"), "ext__flow__do-it");
    }

    #[test]
    fn an_id_is_dotted_lowercase_segments() {
        for id in ["acme.notes", "a", "a-1.b2", "example.showcase"] {
            assert!(valid_id(id), "{id:?}");
        }
        for id in ["Acme.notes", "acme..notes", "1acme", "acme.notes_x", "", "../etc", "acme/notes"] {
            assert!(!valid_id(id), "{id:?}");
        }
        assert!(!valid_id(&format!("a.{}", "b".repeat(63))));
    }
}
