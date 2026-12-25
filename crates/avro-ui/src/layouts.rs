//! The dynamic layout catalog the Top Bar menu shows.
//!
//! The built-in phonetic engine is always the first row. Every other row comes
//! from the layouts folder (`%APPDATA%\Avro\layouts`), so importing or deleting a
//! layout file changes the menu on the next reload. When the folder has not
//! been seeded yet the compiled-in list is used instead.

use avro_core::dispatch::PHONETIC_LAYOUT_ID;

/// One row of the Keyboard Layout menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutEntry {
    /// What the menu shows, the layout's own display name.
    pub label: String,
    /// The file stem the saved layout id and folder lookup use.
    pub slug: String,
    /// The layout's schema id.
    pub id: String,
    /// Whether the layout types through a phonetic engine.
    pub phonetic: bool,
}

/// The built-in phonetic row, present in every catalog.
pub const BUILTIN_PHONETIC_LABEL: &str = "Avro Phonetic (English to Bangla)";

/// The built-in phonetic layout.
#[must_use]
pub fn builtin_phonetic() -> LayoutEntry {
    LayoutEntry {
        label: BUILTIN_PHONETIC_LABEL.to_owned(),
        slug: PHONETIC_LAYOUT_ID.to_owned(),
        id: PHONETIC_LAYOUT_ID.to_owned(),
        phonetic: true,
    }
}

/// The compiled-in fallback catalog: the built-in phonetic mode followed by the
/// ten shipped layout documents in menu order.
#[must_use]
pub fn builtin() -> Vec<LayoutEntry> {
    const FALLBACK: [(&str, &str, &str, bool); 10] = [
        (
            "Avro Phonetic (Official)",
            "avro-phonetic-official",
            "avro-phonetic-official",
            true,
        ),
        (
            "Avro Phonetic (Kontho)",
            "avro-phonetic-kontho",
            "avro-phonetic-kontho",
            true,
        ),
        ("Avro Easy", "avro-easy-modern", "avro-easy-modern", false),
        ("Bijoy Layout", "bijoy-layout", "bijoy-layout", false),
        ("Borno", "borno-fixed-modern", "borno-fixed-modern", false),
        (
            "Kyo Arabic Easy (Arabic Phonetic)",
            "kyo-arabic",
            "Kyo Arabic Easy (Arabic Phonetic)",
            true,
        ),
        (
            "Munir Optima",
            "munir-optima-modern",
            "munir-optima-modern",
            false,
        ),
        ("National (Jatiya)", "jatiya-modern", "jatiya-modern", false),
        ("Probhat", "probhat-modern", "probhat-modern", false),
        ("UniBijoy", "unibijoy-modern", "unibijoy-modern", false),
    ];
    let mut entries = vec![builtin_phonetic()];
    entries.extend(
        FALLBACK
            .into_iter()
            .map(|(label, slug, id, phonetic)| LayoutEntry {
                label: label.to_owned(),
                slug: slug.to_owned(),
                id: id.to_owned(),
                phonetic,
            }),
    );
    entries
}

/// The layouts the menu currently offers.
///
/// With `settings-file` the layouts folder is read when it has at least one
/// valid layout; otherwise the built-in fallback list is returned.
#[must_use]
pub fn catalog() -> Vec<LayoutEntry> {
    #[cfg(feature = "settings-file")]
    if let Some(dir) = avro_config::default_layouts_dir() {
        let records = avro_config::list_layouts(&dir);
        if !records.is_empty() {
            let mut entries = vec![builtin_phonetic()];
            for record in records {
                if entries
                    .iter()
                    .any(|entry| entry.label.eq_ignore_ascii_case(&record.name))
                {
                    continue;
                }
                entries.push(LayoutEntry {
                    label: record.name,
                    slug: record.slug,
                    id: record.id,
                    phonetic: record.phonetic,
                });
            }
            return entries;
        }
    }
    builtin()
}

/// The menu labels, in catalog order.
#[must_use]
pub fn labels() -> Vec<String> {
    catalog().into_iter().map(|entry| entry.label).collect()
}

/// Finds the catalog row with exactly this menu label.
#[must_use]
pub fn find_by_label(label: &str) -> Option<LayoutEntry> {
    catalog().into_iter().find(|entry| entry.label == label)
}

/// Finds the catalog row matching a saved layout id or display name.
#[must_use]
pub fn find_by_id_name(id: &str, name: &str) -> Option<LayoutEntry> {
    let id = id.trim();
    let name = name.trim();
    let entries = catalog();
    entries
        .iter()
        .find(|entry| entry.slug.eq_ignore_ascii_case(id) || entry.id == id)
        .or_else(|| {
            entries
                .iter()
                .find(|entry| entry.slug.eq_ignore_ascii_case(id))
        })
        .or_else(|| {
            (!name.is_empty())
                .then(|| {
                    entries
                        .iter()
                        .find(|entry| entry.label.eq_ignore_ascii_case(name))
                })
                .flatten()
        })
        .or_else(|| {
            entries
                .iter()
                .find(|entry| entry.label.eq_ignore_ascii_case(id))
        })
        .cloned()
}

/// The layout document behind a catalog row.
///
/// The built-in phonetic row has no document. With `settings-file` the file in
/// the layouts folder wins and the shipped document is the fallback.
#[must_use]
pub fn document_for_entry(entry: &LayoutEntry) -> Option<String> {
    if entry.slug == PHONETIC_LAYOUT_ID {
        return None;
    }
    #[cfg(feature = "settings-file")]
    {
        if let Some(dir) = avro_config::default_layouts_dir()
            && let Some(document) = avro_config::document_by_slug(&dir, &entry.slug)
        {
            return Some(document);
        }
        if let Some(document) = avro_config::shipped_layout_document(&entry.slug)
            .or_else(|| avro_config::shipped_layout_document(&entry.id))
        {
            return Some(document.to_owned());
        }
    }
    let _ = entry;
    None
}

/// Creates and seeds the layouts folder on first run.
///
/// An existing folder that already holds at least one valid layout is left
/// untouched, so deleting a shipped layout is not undone on the next start.
pub fn ensure_defaults() {
    #[cfg(feature = "settings-file")]
    if let Some(dir) = avro_config::default_layouts_dir() {
        if !avro_config::list_layouts(&dir).is_empty() {
            return;
        }
        if let Err(error) = avro_config::ensure_default_layouts(&dir) {
            eprintln!(
                "Default layouts could not be written to {}: {error}",
                dir.display()
            );
        }
    }
}

/// Opens the layouts folder, seeding it first.
pub fn open_folder() {
    #[cfg(feature = "settings-file")]
    if let Some(dir) = avro_config::default_layouts_dir() {
        ensure_defaults();
        if crate::external::open_path(&dir) {
            return;
        }
        crate::external::notice(
            "Locate Keyboard Layout",
            &format!("The layouts folder could not be opened:\n{}", dir.display()),
        );
        return;
    }
    crate::external::notice(
        "Locate Keyboard Layout",
        "The layouts folder is not available on this system.",
    );
}

/// A short description for a catalog row, used by "Read Description".
#[must_use]
pub fn describe(entry: &LayoutEntry) -> String {
    if entry.slug == PHONETIC_LAYOUT_ID {
        return format!(
            "{}\n\nBuilt-in phonetic engine. Type romanised English in any application.",
            entry.label
        );
    }
    let engine = if entry.phonetic {
        "Phonetic layout"
    } else {
        "Fixed layout"
    };
    format!(
        "{}\n\n{engine} · id {}\nStored in the layouts folder as .avrolayout or .json.",
        entry.label, entry.id
    )
}

/// Whether a catalog row belongs to the phonetic family.
#[must_use]
pub fn is_phonetic(entry: &LayoutEntry) -> bool {
    entry.phonetic || entry.slug == PHONETIC_LAYOUT_ID
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_builtin_catalog_keeps_its_menu_order() {
        let entries = builtin();
        assert_eq!(entries.len(), 11);
        assert_eq!(entries[0].label, BUILTIN_PHONETIC_LABEL);
        assert_eq!(entries[0].slug, PHONETIC_LAYOUT_ID);
        assert_eq!(entries[4].label, "Bijoy Layout");
        assert_eq!(entries[4].slug, "bijoy-layout");
        assert!(entries[0].phonetic);
        assert!(entries[1].phonetic);
        assert!(!entries[3].phonetic);
    }

    #[test]
    fn builtin_lookup_resolves_ids_and_names() {
        assert_eq!(
            find_by_id_name("bijoy-layout", "Bijoy Layout"),
            builtin()
                .into_iter()
                .find(|entry| entry.slug == "bijoy-layout")
        );
        assert_eq!(
            find_by_id_name("avro-easy-modern", "").map(|entry| entry.label),
            Some(String::from("Avro Easy"))
        );
        assert!(find_by_id_name("no-such-layout", "").is_none());
    }

    #[test]
    fn the_builtin_phonetic_row_has_no_document() {
        assert!(document_for_entry(&builtin_phonetic()).is_none());
    }
}
