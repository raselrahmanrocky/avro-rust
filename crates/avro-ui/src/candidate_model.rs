//! The candidate window's state machine, and the colours it is drawn in.
//!
//! Everything here is arithmetic over an index: which page is showing, which
//! row on it is highlighted, and where a click landed. No platform is named and
//! nothing is drawn, which is what lets the three shells share one behaviour
//! (`docs/DECISIONS.md` R-D38).

/// Which of the two themes the window is drawn in.
///
/// A shell decides this once per paint, from the operating system's setting or
/// from the user's override; the renderer only ever receives the answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    /// The ice-blue surface the light theme uses.
    Light,
    /// The dark slate surface the dark theme uses.
    Dark,
}

impl ThemeMode {
    /// The theme a Windows "app mode" boolean asks for: `light` is the value of
    /// `AppsUseLightTheme`, so a missing value reads as dark, which is the
    /// Windows default.
    ///
    /// ```ignore
    /// assert_eq!(ThemeMode::from_light_apps(true), ThemeMode::Light);
    /// ```
    #[must_use]
    pub const fn from_light_apps(light: bool) -> Self {
        if light { Self::Light } else { Self::Dark }
    }

    /// The theme to paint, given what the system reports and what the user
    /// asked for. An override wins; without one the system answers, and a
    /// system that says nothing gets the light card, which the design is
    /// built around.
    #[must_use]
    pub fn resolve(system: Option<bool>, override_theme: Option<Self>) -> Self {
        match override_theme {
            Some(theme) => theme,
            None => match system {
                Some(light) => Self::from_light_apps(light),
                None => Self::Light,
            },
        }
    }

    /// The palette this theme draws in.
    #[must_use]
    pub const fn palette(self) -> Palette {
        match self {
            Self::Light => Palette::LIGHT,
            Self::Dark => Palette::DARK,
        }
    }
}

/// How the card's width is decided when the list has more than one page.
///
/// The height is always the visible page's, so this only ever moves the right
/// edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WidthSizingPolicy {
    /// The card is as wide as the page it is showing, so a short page is a
    /// narrow card and a page of compound words is a wide one. This is what a
    /// floating list under the caret should do: it costs the least of the
    /// document's pixels.
    #[default]
    FitVisiblePage,
    /// The card is as wide as its widest page, so flipping pages never moves
    /// the right edge. A shell that would rather the window not jump asks for
    /// this.
    FitAllPages,
}

/// One colour, as straight (non-premultiplied) 8-bit channels.
///
/// The renderer premultiplies when it paints; carrying the colours straight
/// keeps them readable and lets a test check them against the design.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgba {
    /// Red channel.
    pub r: u8,
    /// Green channel.
    pub g: u8,
    /// Blue channel.
    pub b: u8,
    /// Alpha channel, where `0` is transparent and `255` is opaque.
    pub a: u8,
}

impl Rgba {
    /// A colour from its four channels.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    /// A colour from its three channels at full opacity.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, 0xFF)
    }

    /// The same colour at another opacity.
    #[must_use]
    pub const fn with_alpha(self, a: u8) -> Self {
        Self::new(self.r, self.g, self.b, a)
    }
}

/// The colours one theme draws the candidate card in.
///
/// The two values are twins from one design: the light card is the same shape
/// over an ice-blue surface with the dark text, and the dark card is the same
/// shape over slate with the light text. Only the active row and the text
/// change sides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The card's surface, alpha included so the desktop shows through.
    pub surface: Rgba,
    /// The hairline drawn just inside the card's edge.
    pub border: Rgba,
    /// The active row's pill.
    pub row_active: Rgba,
    /// The hint a row shows while the pointer is over it.
    pub row_hover: Rgba,
    /// A plain row's word.
    pub text: Rgba,
    /// The active row's word.
    pub text_active: Rgba,
    /// The local index number beside a row.
    pub index: Rgba,
    /// The accent: the pill on the active row and the current page's dot.
    pub accent: Rgba,
    /// A page dot that is not the current page.
    pub dot: Rgba,
}

impl Palette {
    /// The accent is deliberately not a theme twin: the same orange is the
    /// value on both surfaces, which is what makes the two read as one design.
    pub const ACCENT: Rgba = Rgba::rgb(0xf4, 0x6e, 0x31);

    /// The soft cool off-white card over a light desktop.
    pub const LIGHT: Self = Self {
        surface: Rgba::new(0xef, 0xf3, 0xf7, 0xf5),
        border: Rgba::new(0x00, 0x00, 0x00, 0x14),
        row_active: Rgba::rgb(0xff, 0xff, 0xff),
        row_hover: Rgba::new(0xff, 0xff, 0xff, 0x94),
        text: Rgba::rgb(0x1e, 0x29, 0x3b),
        text_active: Rgba::rgb(0x0f, 0x17, 0x2a),
        index: Rgba::rgb(0x64, 0x74, 0x8b),
        accent: Self::ACCENT,
        dot: Rgba::rgb(0xbc, 0xc3, 0xcc),
    };

    /// The soft dark slate card over a dark desktop.
    pub const DARK: Self = Self {
        surface: Rgba::new(0x22, 0x26, 0x2e, 0xf2),
        border: Rgba::new(0xff, 0xff, 0xff, 0x17),
        row_active: Rgba::rgb(0x33, 0x3a, 0x47),
        row_hover: Rgba::new(0xff, 0xff, 0xff, 0x0f),
        text: Rgba::rgb(0xe2, 0xe8, 0xf0),
        text_active: Rgba::rgb(0xff, 0xff, 0xff),
        index: Rgba::rgb(0x94, 0xa3, 0xb8),
        accent: Self::ACCENT,
        dot: Rgba::rgb(0x52, 0x5b, 0x6b),
    };
}

/// The rows a page holds unless the caller asks for another count.
pub const DEFAULT_PAGE_SIZE: usize = 6;

/// The candidates the window is showing: the list, the page, and the row on it
/// that is highlighted.
///
/// The highlight is kept as a position on a page rather than in the list, so
/// the two insets the user sees (`1`–`6`) are always the highlight's page slot,
/// and flipping a page renumbers the rows the way the reference card does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CandidateViewModel {
    items: Vec<String>,
    page_size: usize,
    page: usize,
    active_in_page: usize,
    hovered_in_page: Option<usize>,
}

impl Default for CandidateViewModel {
    fn default() -> Self {
        Self::new()
    }
}

impl CandidateViewModel {
    /// An empty view model with [`DEFAULT_PAGE_SIZE`] rows a page.
    #[must_use]
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            page_size: DEFAULT_PAGE_SIZE,
            page: 0,
            active_in_page: 0,
            hovered_in_page: None,
        }
    }

    /// The same view model with another page size. A size of zero is read as
    /// the default, because a page with no rows could never be drawn.
    #[must_use]
    pub fn with_page_size(mut self, page_size: usize) -> Self {
        self.page_size = if page_size == 0 {
            DEFAULT_PAGE_SIZE
        } else {
            page_size
        };
        self.page = 0;
        self.active_in_page = 0;
        self.hovered_in_page = None;
        self
    }

    /// Replaces the list, and highlights the item `active_global_idx` of it.
    ///
    /// A shell calls this on every key, so the highlight is kept when the port
    /// is the same word as before: a rebuilt list must not drag the highlight
    /// back to the top while the user is choosing a row. An index past the end
    /// of the list highlights the first row, which is what a fresh list wants.
    pub fn set_items(&mut self, items: Vec<String>, active_global_idx: usize) {
        // Remember the word, not its position: the list may have grown or
        // shrunk around it, and the word is what the user is looking at.
        let previous = self.selected_item().map(str::to_owned);
        self.items = items;
        let target = match previous.and_then(|word| self.index_of(&word)) {
            Some(found) => found,
            None => active_global_idx.min(self.items.len().saturating_sub(1)),
        };
        self.page = target / self.page_size();
        self.active_in_page = target % self.page_size();
        self.hovered_in_page = None;
    }

    /// The position of `word` in the list, if it is still there.
    fn index_of(&self, word: &str) -> Option<usize> {
        self.items.iter().position(|item| item == word)
    }

    /// The candidates, in the engine's order.
    #[must_use]
    pub fn items(&self) -> &[String] {
        &self.items
    }

    /// How many rows a page holds.
    #[must_use]
    pub fn page_size(&self) -> usize {
        if self.page_size == 0 {
            DEFAULT_PAGE_SIZE
        } else {
            self.page_size
        }
    }

    /// The zero-based page the window is showing.
    #[must_use]
    pub fn page(&self) -> usize {
        self.page
    }

    /// The rows on the page being shown.
    #[must_use]
    pub fn visible_slice(&self) -> &[String] {
        let start = (self.page * self.page_size()).min(self.items.len());
        let end = (start + self.page_size()).min(self.items.len());
        self.items.get(start..end).unwrap_or(&[])
    }

    /// How many pages the list needs; an empty list still answers one, so the
    /// window asks for a page and gets an empty one instead of a special case.
    #[must_use]
    pub fn total_pages(&self) -> usize {
        self.items.len().div_ceil(self.page_size()).max(1)
    }

    /// Whether the card draws a page rail at all: two pages is the first count
    /// that has anywhere to go.
    #[must_use]
    pub fn has_pages(&self) -> bool {
        self.total_pages() > 1
    }

    /// The highlighted row's position on its page.
    #[must_use]
    pub fn active_in_page(&self) -> usize {
        self.active_in_page
    }

    /// The hovered row's position on its page, if the pointer is over one.
    #[must_use]
    pub fn hovered_in_page(&self) -> Option<usize> {
        self.hovered_in_page
    }

    /// The highlighted candidate's position in the whole list.
    #[must_use]
    pub fn selected_global_index(&self) -> Option<usize> {
        let index = self.page * self.page_size() + self.active_in_page;
        (index < self.items.len()).then_some(index)
    }

    /// The highlighted candidate, which is the word Enter commits.
    #[must_use]
    pub fn selected_item(&self) -> Option<&str> {
        self.selected_global_index()
            .and_then(|index| self.items.get(index))
            .map(String::as_str)
    }

    /// Highlights one row of the whole list, scrolling to its page. A shell
    /// uses this to show a selection its engine already made.
    pub fn select_global(&mut self, index: usize) {
        if self.items.is_empty() {
            return;
        }
        let index = index.min(self.items.len() - 1);
        self.page = index / self.page_size();
        self.active_in_page = index % self.page_size();
    }

    /// The position in the whole list of the row at `slot`, counted from zero
    /// on the page being shown. `None` when that page has no such row.
    #[must_use]
    pub fn global_for_slot(&self, slot: usize) -> Option<usize> {
        if slot >= self.visible_slice().len() {
            return None;
        }
        Some(self.page * self.page_size() + slot)
    }

    /// Moves the highlight one row down, wrapping onto the next page and from
    /// the last row back to the first.
    pub fn move_down(&mut self) {
        if self.items.is_empty() {
            return;
        }
        let last_row = self.visible_slice().len().saturating_sub(1);
        if self.active_in_page < last_row {
            self.active_in_page += 1;
        } else if self.page + 1 < self.total_pages() {
            self.page += 1;
            self.active_in_page = 0;
        } else {
            self.page = 0;
            self.active_in_page = 0;
        }
    }

    /// Moves the highlight one row up, wrapping onto the previous page's last
    /// row and from the first row back to the end of the list.
    pub fn move_up(&mut self) {
        if self.items.is_empty() {
            return;
        }
        if self.active_in_page > 0 {
            self.active_in_page -= 1;
        } else if self.page > 0 {
            self.page -= 1;
            self.active_in_page = self.visible_slice().len().saturating_sub(1);
        } else {
            self.page = self.total_pages() - 1;
            self.active_in_page = self.visible_slice().len().saturating_sub(1);
        }
    }

    /// Shows the next page, keeping the highlight's slot on it. The last page
    /// is the last: the pager does not wrap, so holding the key does not loop.
    pub fn next_page(&mut self) {
        if self.page + 1 < self.total_pages() {
            self.page += 1;
            self.reconcile();
        }
    }

    /// Shows the previous page, keeping the highlight's slot on it.
    pub fn prev_page(&mut self) {
        if self.page > 0 {
            self.page -= 1;
            self.reconcile();
        }
    }

    /// Shows `page`, clamped to the pages that exist.
    pub fn go_to_page(&mut self, page: usize) {
        let page = page.min(self.total_pages() - 1);
        if page != self.page {
            self.page = page;
            self.reconcile();
        }
    }

    /// Keeps the highlight inside a page that may have fewer rows than the one
    /// before it.
    fn reconcile(&mut self) {
        self.active_in_page = self
            .active_in_page
            .min(self.visible_slice().len().saturating_sub(1));
        self.hovered_in_page = None;
    }

    /// Turns the wheel over the card: a notch down is the next page, a notch up
    /// the previous one, and a part of a notch does nothing.
    pub fn on_wheel(&mut self, delta_y: i32) {
        // Windows sends a multiple of `WHEEL_DELTA` (120) per notch, and other
        // platforms a small delta per event, so the sign is the whole message.
        if delta_y < 0 {
            self.next_page();
        } else if delta_y > 0 {
            self.prev_page();
        }
    }

    /// Highlights the row at `slot`, counted from `1` as the card numbers it.
    ///
    /// Answers the position in the whole list when the slot names a row on the
    /// page being shown, so the caller knows there is something to commit.
    pub fn select_page_slot(&mut self, slot: usize) -> Option<usize> {
        let row = slot.checked_sub(1)?;
        if row >= self.visible_slice().len() {
            return None;
        }
        self.active_in_page = row;
        self.selected_global_index()
    }

    /// Records which row the pointer is over, or that it left the card.
    ///
    /// Answers whether the target changed, so a shell repaints only when the
    /// highlight actually moved.
    pub fn set_hovered(&mut self, row: Option<usize>) -> bool {
        let row = row.filter(|row| *row < self.visible_slice().len());
        if row == self.hovered_in_page {
            return false;
        }
        self.hovered_in_page = row;
        true
    }

    /// Clears the list and the selection, which is what hiding the window does.
    pub fn clear(&mut self) {
        self.items.clear();
        self.page = 0;
        self.active_in_page = 0;
        self.hovered_in_page = None;
    }

    /// Whether there is a list to show.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|word| (*word).to_owned()).collect()
    }

    fn eighteen() -> Vec<String> {
        (1..=18).map(|index| format!("শব্দ{index}")).collect()
    }

    #[test]
    fn a_page_holds_six_rows_by_default() {
        let mut view = CandidateViewModel::new();
        assert_eq!(view.page_size(), 6);
        view.set_items(eighteen(), 0);
        assert_eq!(view.total_pages(), 3);
        assert_eq!(view.visible_slice().len(), 6);
        assert!(view.has_pages());
    }

    #[test]
    fn a_short_list_is_one_page_and_no_rail() {
        let mut view = CandidateViewModel::new();
        view.set_items(words(&["আ", "ল"]), 0);
        assert_eq!(view.total_pages(), 1);
        assert!(!view.has_pages());
        assert_eq!(view.visible_slice().len(), 2);
    }

    #[test]
    fn the_highlight_walks_pages_and_wraps_at_both_ends() {
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 0);
        for _ in 0..5 {
            view.move_down();
        }
        assert_eq!(view.selected_global_index(), Some(5));
        view.move_down();
        assert_eq!((view.page(), view.active_in_page()), (1, 0));
        assert_eq!(view.selected_global_index(), Some(6));
        view.move_up();
        assert_eq!((view.page(), view.active_in_page()), (0, 5));
        view.move_up();
        assert_eq!(view.selected_global_index(), Some(4));

        // Up from the first row lands on the last row of the last page.
        let first = CandidateViewModel::new();
        let mut view = first;
        view.set_items(words(&["ক", "খ", "গ"]), 0);
        view.move_up();
        assert_eq!(view.selected_global_index(), Some(2));
        // Down from the last row wraps back to the first.
        view.move_down();
        assert_eq!(view.selected_global_index(), Some(0));
    }

    #[test]
    fn a_partial_last_page_keeps_the_highlight_inside_it() {
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 0);
        view.go_to_page(2);
        for _ in 0..5 {
            view.move_down();
        }
        // The third page holds rows 13 to 18: its last slot is five.
        assert_eq!(view.active_in_page(), 5);
        assert_eq!(view.selected_global_index(), Some(17));
        view.next_page();
        // The last page is the last: the pager does not wrap.
        assert_eq!(view.page(), 2);
        view.move_down();
        assert_eq!(view.selected_global_index(), Some(0));
    }

    #[test]
    fn a_page_with_fewer_rows_pulls_the_highlight_back_onto_it() {
        let mut view = CandidateViewModel::new();
        // Eight rows: the second page holds two, so slot five cannot survive.
        view.set_items(words(&["ক", "খ", "গ", "ঘ", "ঙ", "চ", "ছ", "জ"]), 0);
        view.select_page_slot(6);
        assert_eq!(view.active_in_page(), 5);
        view.next_page();
        assert_eq!(view.page(), 1);
        assert_eq!(view.active_in_page(), 1);
        assert_eq!(view.selected_global_index(), Some(7));
    }

    #[test]
    fn a_stepped_page_clamps_a_slot_the_new_page_does_not_have() {
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 17);
        assert_eq!((view.page(), view.active_in_page()), (2, 5));
        view.prev_page();
        assert_eq!(view.page(), 1);
        assert_eq!(view.active_in_page(), 5);
        view.prev_page();
        view.prev_page();
        assert_eq!(view.page(), 0);
    }

    #[test]
    fn the_wheel_pages_by_its_sign() {
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 0);
        view.on_wheel(-120);
        assert_eq!(view.page(), 1);
        view.on_wheel(-120);
        assert_eq!(view.page(), 2);
        view.on_wheel(-120);
        assert_eq!(view.page(), 2);
        view.on_wheel(120);
        assert_eq!(view.page(), 1);
        view.on_wheel(0);
        assert_eq!(view.page(), 1);
    }

    #[test]
    fn a_number_row_slot_names_a_row_on_the_page() {
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 0);
        assert_eq!(view.select_page_slot(1), Some(0));
        assert_eq!(view.select_page_slot(6), Some(5));
        assert_eq!(view.select_page_slot(7), None);
        assert_eq!(view.select_page_slot(0), None);
        view.go_to_page(1);
        assert_eq!(view.select_page_slot(1), Some(6));
        assert_eq!(view.global_for_slot(0), Some(6));
        assert_eq!(view.global_for_slot(6), None);
    }

    #[test]
    fn the_list_keeps_the_highlight_on_the_same_word() {
        let mut view = CandidateViewModel::new();
        let mut list = eighteen();
        view.set_items(list.clone(), 0);
        view.select_page_slot(3);
        let chosen = view.selected_item().map(str::to_owned);
        // A rebuilt list with a word added in front keeps the same word
        // highlighted instead of jumping back to the first row.
        list.insert(0, "আলো".to_owned());
        view.set_items(list, 0);
        assert_eq!(view.selected_item().map(str::to_owned), chosen);
    }

    #[test]
    fn a_selection_from_the_engine_scrolls_to_its_page() {
        let mut view = CandidateViewModel::new();
        view.set_items(eighteen(), 9);
        assert_eq!((view.page(), view.active_in_page()), (1, 3));
        assert_eq!(view.selected_global_index(), Some(9));
    }

    #[test]
    fn hover_reports_only_a_change() {
        let mut view = CandidateViewModel::new();
        view.set_items(words(&["আ", "ল"]), 0);
        assert!(view.set_hovered(Some(1)));
        assert_eq!(view.hovered_in_page(), Some(1));
        assert!(!view.set_hovered(Some(1)));
        // A row the page does not have is no hover at all.
        assert!(view.set_hovered(Some(4)));
        assert_eq!(view.hovered_in_page(), None);
    }

    #[test]
    fn an_empty_list_still_answers_one_page() {
        let view = CandidateViewModel::new();
        assert_eq!(view.total_pages(), 1);
        assert!(view.is_empty());
        assert_eq!(view.selected_global_index(), None);
    }

    #[test]
    fn an_override_wins_over_the_system_theme() {
        assert_eq!(ThemeMode::resolve(Some(true), None), ThemeMode::Light);
        assert_eq!(ThemeMode::resolve(Some(false), None), ThemeMode::Dark);
        assert_eq!(ThemeMode::resolve(None, None), ThemeMode::Light);
        assert_eq!(
            ThemeMode::resolve(Some(true), Some(ThemeMode::Dark)),
            ThemeMode::Dark
        );
    }

    #[test]
    fn the_two_palettes_are_exact_twins_of_one_design() {
        assert_eq!(Palette::LIGHT.accent, Palette::DARK.accent);
        assert_eq!(Palette::LIGHT.surface.a, 245);
        assert_eq!(Palette::DARK.surface.a, 242);
        assert_eq!(Palette::LIGHT.surface.r, 0xef);
        assert_eq!(Palette::DARK.surface.b, 0x2e);
        assert_eq!(Palette::LIGHT.dot.r, 0xbc);
        assert_eq!(Palette::DARK.dot.r, 0x52);
    }
}
