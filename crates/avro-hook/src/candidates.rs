//! Pure candidate-list arithmetic for the hook backend's phonetic popup.
//!
//! The low-level hook runs in the UI process, so it can draw the same
//! candidate card the TSF shell draws. The popup's geometry and painting live
//! in `avro-ui`; this module holds the parts the hook decides itself: how a
//! moved highlight wraps, how a page flips, which row a number key names, and
//! how the rendered word the screen shows is updated after an engine edit.

use avro_core::{Edit, Modifiers};
use unicode_segmentation::UnicodeSegmentation;

/// Rows shown on one page of the candidate card.
pub const PAGE_SIZE: usize = 6;

/// Virtual key: Tab.
pub const VK_TAB: u32 = 0x09;
/// Virtual key: Enter.
pub const VK_RETURN: u32 = 0x0D;
/// Virtual key: Escape.
pub const VK_ESCAPE: u32 = 0x1B;
/// Virtual key: Space.
pub const VK_SPACE: u32 = 0x20;
/// Virtual key: Page Up.
pub const VK_PRIOR: u32 = 0x21;
/// Virtual key: Page Down.
pub const VK_NEXT: u32 = 0x22;
/// Virtual key: Up arrow.
pub const VK_UP: u32 = 0x26;
/// Virtual key: Down arrow.
pub const VK_DOWN: u32 = 0x28;

/// What the user asked the candidate card to look like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardTheme {
    /// Follow the operating system's light or dark application setting.
    #[default]
    Auto,
    /// Always draw the light card.
    Light,
    /// Always draw the dark card.
    Dark,
}

/// The position of the new highlight after moving `delta` rows, wrapping at
/// both ends.
#[must_use]
pub fn stepped(current: usize, delta: isize, len: usize) -> usize {
    if len == 0 {
        return 0;
    }
    let len = len as isize;
    (current as isize + delta).rem_euclid(len) as usize
}

/// The position of the new highlight after flipping `delta` pages.
///
/// The page clamps at the first and last page instead of wrapping, and the
/// row keeps its slot on the page where that slot still exists.
#[must_use]
pub fn paged(current: usize, delta: isize, len: usize, page_size: usize) -> usize {
    if len == 0 || page_size == 0 {
        return 0;
    }
    let pages = len.div_ceil(page_size);
    let page = (current / page_size) as isize;
    let next_page = (page + delta).clamp(0, pages.saturating_sub(1) as isize) as usize;
    let slot = current % page_size;
    let rows = (len - next_page * page_size).min(page_size);
    next_page * page_size + slot.min(rows.saturating_sub(1))
}

/// The whole-list row index named by a zero-based `slot` on the page that
/// holds `selected`, or `None` when that page has no such row.
#[must_use]
pub fn slot_row(selected: usize, slot: usize, len: usize, page_size: usize) -> Option<usize> {
    if page_size == 0 {
        return None;
    }
    let page = selected / page_size;
    let row = page * page_size + slot;
    (row < len && slot < page_size).then_some(row)
}

/// The zero-based candidate slot a plain top-row digit key names.
///
/// Shifted digits, the numpad and any Ctrl/Alt/Win combination name no slot.
#[must_use]
pub fn number_slot(vk: u32, modifiers: Modifiers) -> Option<usize> {
    if modifiers.shift || modifiers.ctrl || modifiers.alt || modifiers.win {
        return None;
    }
    match vk {
        0x31..=0x39 => Some((vk - 0x31) as usize),
        _ => None,
    }
}

/// A string's length in UTF-16 code units, the unit engine edits use.
#[must_use]
pub fn utf16_units(text: &str) -> u32 {
    u32::try_from(text.encode_utf16().count()).unwrap_or(u32::MAX)
}

/// A string's length in grapheme clusters, the deletion unit host text engines
/// (such as Adobe Illustrator's) use for one Backspace.
#[must_use]
pub fn grapheme_clusters(text: &str) -> u32 {
    u32::try_from(text.graphemes(true).count()).unwrap_or(u32::MAX)
}

/// Applies an engine edit to the rendered word the screen currently shows.
///
/// Erase counts are UTF-16 units from the end of the word, followed by the
/// inserted tail, which is exactly how the phonetic engine diffs its rendered
/// screen.
pub fn apply_display_edit(displayed: &mut String, edit: &Edit) {
    if edit.erase > 0 {
        truncate_utf16_end(displayed, edit.erase as usize);
    }
    displayed.push_str(&edit.insert);
}

fn truncate_utf16_end(text: &mut String, units: usize) {
    let total = text.encode_utf16().count();
    let keep = total.saturating_sub(units);
    let mut seen = 0usize;
    let mut cut = 0usize;
    for (index, ch) in text.char_indices() {
        let width = ch.len_utf16();
        if seen + width > keep {
            break;
        }
        seen += width;
        cut = index + ch.len_utf8();
    }
    text.truncate(cut);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_wraps_at_both_ends() {
        assert_eq!(stepped(0, -1, 5), 4);
        assert_eq!(stepped(4, 1, 5), 0);
        assert_eq!(stepped(2, 1, 5), 3);
        assert_eq!(stepped(0, 1, 0), 0);
    }

    #[test]
    fn paging_clamps_and_keeps_the_slot() {
        // 14 rows, 6 a page: pages hold 6, 6 and 2 rows.
        assert_eq!(paged(1, 1, 14, PAGE_SIZE), 7);
        assert_eq!(paged(1, -1, 14, PAGE_SIZE), 1);
        // Page two is the last: another PageDown stays on it.
        assert_eq!(paged(13, 1, 14, PAGE_SIZE), 13);
        // Moving onto the short last page clamps the slot to its last row.
        assert_eq!(paged(4, 1, 14, PAGE_SIZE), 10);
        assert_eq!(paged(7, -1, 14, PAGE_SIZE), 1);
    }

    #[test]
    fn a_page_slot_names_a_row_on_the_shown_page() {
        assert_eq!(slot_row(0, 0, 10, PAGE_SIZE), Some(0));
        assert_eq!(slot_row(0, 5, 10, PAGE_SIZE), Some(5));
        assert_eq!(slot_row(1, 0, 10, PAGE_SIZE), Some(0));
        assert_eq!(slot_row(7, 2, 10, PAGE_SIZE), Some(8));
        assert_eq!(slot_row(7, 3, 10, PAGE_SIZE), Some(9));
        assert_eq!(slot_row(7, 4, 10, PAGE_SIZE), None);
        assert_eq!(slot_row(0, 6, 10, PAGE_SIZE), None);
        assert_eq!(slot_row(0, 0, 0, PAGE_SIZE), None);
    }

    #[test]
    fn plain_number_row_digits_pick_slots() {
        let plain = Modifiers::default();
        assert_eq!(number_slot(0x31, plain), Some(0));
        assert_eq!(number_slot(0x39, plain), Some(8));
        assert_eq!(number_slot(0x30, plain), None);
        assert_eq!(number_slot(0x61, plain), None);
        let shifted = Modifiers {
            shift: true,
            ..Modifiers::default()
        };
        assert_eq!(number_slot(0x31, shifted), None);
    }

    #[test]
    fn an_edit_truncates_utf16_units_from_the_end() {
        let mut shown = String::from("আমার");
        apply_display_edit(&mut shown, &Edit::replace(2, ""));
        assert_eq!(shown, "আম");
        apply_display_edit(&mut shown, &Edit::replace(1, "মায়"));
        assert_eq!(shown, "আমায়");
    }

    #[test]
    fn an_astral_character_counts_as_two_units() {
        let mut shown = String::from("😀ক");
        assert_eq!(utf16_units(&shown), 3);
        apply_display_edit(&mut shown, &Edit::replace(1, ""));
        assert_eq!(shown, "😀");
        apply_display_edit(&mut shown, &Edit::replace(2, ""));
        assert_eq!(shown, "");
    }
}
