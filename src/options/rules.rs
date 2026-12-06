//! Auto-Pin rule list: the view list model, its reordering and the editor entry points.

use super::OptionsState;
use crate::config::AutoPinRule;
use crate::dialog;
use crate::lang;
use crate::rule_edit;
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::UI::Controls::{
    LIST_VIEW_ITEM_STATE_FLAGS, LVCF_TEXT, LVCF_WIDTH, LVCOLUMNW, LVCOLUMNW_MASK, LVIF_TEXT,
    LVIS_FOCUSED, LVIS_SELECTED, LVITEMW, LVM_DELETEALLITEMS, LVM_ENSUREVISIBLE, LVM_GETNEXTITEM,
    LVM_INSERTCOLUMNW, LVM_INSERTITEMW, LVM_SETBKCOLOR, LVM_SETCOLUMNWIDTH,
    LVM_SETEXTENDEDLISTVIEWSTYLE, LVM_SETITEMSTATE, LVM_SETTEXTBKCOLOR, LVM_SETTEXTCOLOR,
    LVN_ITEMCHANGED, LVN_KEYDOWN, LVNI_FOCUSED, LVNI_SELECTED, LVS_EX_DOUBLEBUFFER,
    LVS_EX_FULLROWSELECT, NM_CLICK, NM_DBLCLK, NMHDR, NMITEMACTIVATE, NMLVKEYDOWN,
};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, SendMessageW, WM_SETREDRAW};
use windows::core::PWSTR;

impl OptionsState {
    // --- Auto-Pin rules ---

    /// One-time list view setup: full-row selection and the single column
    /// that carries the rule summary.
    pub(super) fn setup_rules_list(&mut self) {
        let list = self.controls.rules_list;
        if list.is_invalid() {
            return;
        }
        unsafe {
            let flags = LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER;
            SendMessageW(
                list,
                LVM_SETEXTENDEDLISTVIEWSTYLE,
                WPARAM(flags as usize),
                LPARAM(flags as isize),
            );
            let mut header = dialog::wide("");
            let mut column = LVCOLUMNW {
                mask: LVCOLUMNW_MASK(LVCF_TEXT.0 | LVCF_WIDTH.0),
                cx: dialog::scale(230, self.host.dpi),
                pszText: PWSTR(header.as_mut_ptr()),
                ..Default::default()
            };
            SendMessageW(
                list,
                LVM_INSERTCOLUMNW,
                WPARAM(0),
                LPARAM(&mut column as *mut _ as isize),
            );
        }
        self.apply_list_colors();
    }

    /// The list paints itself, so its colours come from messages instead of
    /// the dialog's `WM_CTLCOLOR*` brushes.
    pub(super) fn apply_list_colors(&self) {
        let list = self.controls.rules_list;
        if list.is_invalid() {
            return;
        }
        let palette = self.host.brushes.palette;
        unsafe {
            SendMessageW(
                list,
                LVM_SETBKCOLOR,
                WPARAM(0),
                LPARAM(palette.control_bg as isize),
            );
            SendMessageW(
                list,
                LVM_SETTEXTCOLOR,
                WPARAM(0),
                LPARAM(palette.text as isize),
            );
            SendMessageW(
                list,
                LVM_SETTEXTBKCOLOR,
                WPARAM(0),
                LPARAM(palette.control_bg as isize),
            );
            let _ = InvalidateRect(list, None, true);
        }
    }

    /// Size the single column to the control's client width, so the list has
    /// no blank strip to the right of the text.  The client width already
    /// excludes the vertical scroll bar, and the 2 px inset keeps a column
    /// that exactly fits from producing a horizontal one.
    pub(super) fn fit_rule_list(&self) {
        let list = self.controls.rules_list;
        if list.is_invalid() {
            return;
        }
        let mut rect = RECT::default();
        if unsafe { GetClientRect(list, &mut rect) }.is_err() {
            return;
        }
        let inset = dialog::scale(2, self.host.dpi);
        let width = (rect.right - rect.left - inset).max(dialog::scale(40, self.host.dpi));
        unsafe {
            SendMessageW(list, LVM_SETCOLUMNWIDTH, WPARAM(0), LPARAM(width as isize));
        }
    }

    /// Rebuild the list from `cfg.autopin_rules`.  The list is a view: the
    /// configuration stays the source of truth, so reordering or deleting is
    /// done on the vector and the list is repopulated.
    pub(super) fn refresh_rules(&mut self) {
        let list = self.controls.rules_list;
        if list.is_invalid() {
            return;
        }
        unsafe {
            SendMessageW(list, WM_SETREDRAW, WPARAM(0), LPARAM(0));
            SendMessageW(list, LVM_DELETEALLITEMS, WPARAM(0), LPARAM(0));
        }
        for (index, rule) in self.cfg.autopin_rules.iter().enumerate() {
            let marker = if rule.enabled { "\u{2713}" } else { "\u{25A1}" };
            let mut text = dialog::wide(&format!("{marker}  {}", rule_summary(rule)));
            let mut item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: index as i32,
                pszText: PWSTR(text.as_mut_ptr()),
                ..Default::default()
            };
            unsafe {
                SendMessageW(
                    list,
                    LVM_INSERTITEMW,
                    WPARAM(0),
                    LPARAM(&mut item as *mut _ as isize),
                );
            }
        }
        unsafe {
            SendMessageW(list, WM_SETREDRAW, WPARAM(1), LPARAM(0));
            let _ = InvalidateRect(list, None, true);
        }
        // Item insertion can add or remove the vertical scroll bar, which
        // changes the client width; refit afterwards.
        self.fit_rule_list();
        self.update_rule_buttons();
    }

    pub(super) fn selected_rule_indices(&self) -> Vec<usize> {
        let list = self.controls.rules_list;
        let mut selected = Vec::new();
        if list.is_invalid() {
            return selected;
        }
        let mut index: i32 = -1;
        loop {
            let next = unsafe {
                SendMessageW(
                    list,
                    LVM_GETNEXTITEM,
                    WPARAM(index as isize as usize),
                    LPARAM(LVNI_SELECTED as isize),
                )
            }
            .0 as i32;
            if next < 0 {
                break;
            }
            selected.push(next as usize);
            index = next;
        }
        selected
    }

    pub(super) fn select_rules(&self, indices: &[usize]) {
        let list = self.controls.rules_list;
        if list.is_invalid() {
            return;
        }
        let mut clear = LVITEMW {
            stateMask: LVIS_SELECTED,
            state: LIST_VIEW_ITEM_STATE_FLAGS(0),
            ..Default::default()
        };
        unsafe {
            SendMessageW(
                list,
                LVM_SETITEMSTATE,
                WPARAM((-1isize) as usize),
                LPARAM(&mut clear as *mut _ as isize),
            );
            for (position, index) in indices.iter().enumerate() {
                let mut item = LVITEMW {
                    stateMask: LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0),
                    state: if position == 0 {
                        LIST_VIEW_ITEM_STATE_FLAGS(LVIS_SELECTED.0 | LVIS_FOCUSED.0)
                    } else {
                        LVIS_SELECTED
                    },
                    ..Default::default()
                };
                SendMessageW(
                    list,
                    LVM_SETITEMSTATE,
                    WPARAM(*index),
                    LPARAM(&mut item as *mut _ as isize),
                );
                if position == 0 {
                    SendMessageW(list, LVM_ENSUREVISIBLE, WPARAM(*index), LPARAM(0));
                }
            }
        }
    }

    pub(super) fn update_rule_buttons(&self) {
        let selected = self.selected_rule_indices();
        let count = self.cfg.autopin_rules.len();
        let first = selected.first().copied().unwrap_or(usize::MAX);
        let last = selected.last().copied().unwrap_or(usize::MAX);
        unsafe {
            let _ = EnableWindow(self.controls.rule_edit, selected.len() == 1);
            let _ = EnableWindow(self.controls.rule_remove, !selected.is_empty());
            let _ = EnableWindow(self.controls.rule_up, !selected.is_empty() && first > 0);
            let _ = EnableWindow(
                self.controls.rule_down,
                !selected.is_empty() && last + 1 < count,
            );
        }
    }

    pub(super) fn add_rule(&mut self) {
        let rule = AutoPinRule::default();
        if let Some(edited) = rule_edit::show(self.host.dlg, &rule) {
            self.cfg.autopin_rules.push(edited);
            let index = self.cfg.autopin_rules.len() - 1;
            self.refresh_rules();
            self.select_rules(&[index]);
        }
    }

    pub(super) fn edit_rule(&mut self, index: usize) {
        let Some(rule) = self.cfg.autopin_rules.get(index).cloned() else {
            return;
        };
        if let Some(edited) = rule_edit::show(self.host.dlg, &rule) {
            if let Some(slot) = self.cfg.autopin_rules.get_mut(index) {
                *slot = edited;
            }
            self.refresh_rules();
            self.select_rules(&[index]);
        }
    }

    pub(super) fn remove_rules(&mut self) {
        let selected = self.selected_rule_indices();
        if selected.is_empty() {
            return;
        }
        let anchor = remove_selected(&mut self.cfg.autopin_rules, &selected);
        self.refresh_rules();
        if let Some(anchor) = anchor {
            self.select_rules(&[anchor]);
        }
    }

    pub(super) fn move_rules(&mut self, up: bool) {
        let selected = self.selected_rule_indices();
        let Some(moved) = move_selected(&mut self.cfg.autopin_rules, &selected, up) else {
            return;
        };
        self.refresh_rules();
        self.select_rules(&moved);
    }

    pub(super) fn toggle_rule(&mut self, index: usize) {
        if let Some(rule) = self.cfg.autopin_rules.get_mut(index) {
            rule.enabled = !rule.enabled;
            self.refresh_rules();
            self.select_rules(&[index]);
        }
    }

    pub(super) fn handle_rules_notify(&mut self, lparam: LPARAM) {
        let header = unsafe { &*(lparam.0 as *const NMHDR) };
        match header.code {
            NM_CLICK => {
                let item = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                if item.iItem >= 0 && item.ptAction.x <= dialog::scale(28, self.host.dpi) {
                    self.toggle_rule(item.iItem as usize);
                }
            }
            LVN_KEYDOWN => {
                let key = unsafe { &*(lparam.0 as *const NMLVKEYDOWN) };
                if key.wVKey == 0x20 {
                    let list = self.controls.rules_list;
                    let focused = unsafe {
                        SendMessageW(
                            list,
                            LVM_GETNEXTITEM,
                            WPARAM((-1isize) as usize),
                            LPARAM((LVNI_FOCUSED | LVNI_SELECTED) as isize),
                        )
                    }
                    .0 as i32;
                    if focused >= 0 {
                        self.toggle_rule(focused as usize);
                    }
                }
            }
            LVN_ITEMCHANGED => self.update_rule_buttons(),
            NM_DBLCLK => {
                let item = unsafe { &*(lparam.0 as *const NMITEMACTIVATE) };
                if item.iItem >= 0 {
                    self.edit_rule(item.iItem as usize);
                }
            }
            _ => {}
        }
    }
}

// --- List operations ---

/// Move the selected rows one slot up or down and return their new indices, or
/// `None` when the selection is empty or already sits at that edge.
///
/// `selected` is the ascending list of selected row indices.  Up moves happen
/// in ascending order and down moves in descending order, so a selection of
/// adjacent rows keeps its rows together instead of passing through itself.
fn move_selected(rules: &mut [AutoPinRule], selected: &[usize], up: bool) -> Option<Vec<usize>> {
    if selected.is_empty() {
        return None;
    }
    if up {
        if selected[0] == 0 {
            return None;
        }
        for index in selected.iter().copied() {
            rules.swap(index - 1, index);
        }
        Some(selected.iter().map(|index| index - 1).collect())
    } else {
        if selected.last() == Some(&(rules.len() - 1)) {
            return None;
        }
        for index in selected.iter().rev().copied() {
            rules.swap(index, index + 1);
        }
        Some(selected.iter().map(|index| index + 1).collect())
    }
}

/// Remove the selected rows and return the row to keep selected afterwards, or
/// `None` when the list is now empty.
fn remove_selected(rules: &mut Vec<AutoPinRule>, selected: &[usize]) -> Option<usize> {
    let mut indices: Vec<usize> = selected
        .iter()
        .copied()
        .filter(|index| *index < rules.len())
        .collect();
    indices.sort_unstable();
    let anchor = *indices.first()?;
    for index in indices.iter().rev() {
        rules.remove(*index);
    }
    (!rules.is_empty()).then(|| anchor.min(rules.len() - 1))
}

/// Text shown for one rule in the Auto-Pin list: the description when the
/// user wrote one, otherwise a summary of the patterns it matches.
fn rule_summary(rule: &AutoPinRule) -> String {
    if !rule.description.trim().is_empty() {
        return rule.description.clone();
    }
    let mut parts = Vec::new();
    if !rule.title_pattern.is_empty() {
        parts.push(format!(
            "{} ~ {}",
            lang::get("opt_rule_title"),
            rule.title_pattern
        ));
    }
    if !rule.class_pattern.is_empty() {
        parts.push(format!(
            "{} ~ {}",
            lang::get("opt_rule_class"),
            rule.class_pattern
        ));
    }
    if parts.is_empty() {
        lang::get("opt_rule_no_pattern")
    } else {
        parts.join(" / ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rules whose descriptions name them, so a reorder is easy to read.
    fn named(names: &[&str]) -> Vec<AutoPinRule> {
        names
            .iter()
            .map(|name| AutoPinRule {
                description: name.to_string(),
                ..AutoPinRule::default()
            })
            .collect()
    }

    fn order(rules: &[AutoPinRule]) -> Vec<String> {
        rules.iter().map(|rule| rule.description.clone()).collect()
    }

    #[test]
    fn rule_summary_prefers_the_description() {
        lang::set_language("en");
        let rule = AutoPinRule {
            description: "Notepad".to_string(),
            title_pattern: "*".to_string(),
            ..AutoPinRule::default()
        };
        assert_eq!(rule_summary(&rule), "Notepad");
    }

    #[test]
    fn rule_summary_falls_back_to_the_patterns() {
        lang::set_language("en");
        let rule = AutoPinRule {
            title_pattern: "Doc - *".to_string(),
            class_pattern: "Notepad".to_string(),
            ..AutoPinRule::default()
        };
        let summary = rule_summary(&rule);
        assert!(summary.contains("Doc - *"));
        assert!(summary.contains("Notepad"));
        assert!(summary.contains("Window Title"));
        assert!(summary.contains("Window Class"));
    }

    #[test]
    fn the_first_rule_cannot_move_up_and_the_last_cannot_move_down() {
        let mut rules = named(&["a", "b", "c"]);
        assert_eq!(move_selected(&mut rules, &[], true), None);
        assert_eq!(move_selected(&mut rules, &[0], true), None);
        assert_eq!(move_selected(&mut rules, &[2], false), None);
        assert_eq!(order(&rules), ["a", "b", "c"]);
    }

    #[test]
    fn a_multi_selection_moves_one_slot_and_the_selection_follows() {
        let mut rules = named(&["a", "b", "c", "d", "e"]);
        let moved = move_selected(&mut rules, &[1, 3], true).unwrap();
        assert_eq!(moved, [0, 2]);
        assert_eq!(order(&rules), ["b", "a", "d", "c", "e"]);

        let moved = move_selected(&mut rules, &moved, false).unwrap();
        assert_eq!(moved, [1, 3]);
        assert_eq!(order(&rules), ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn removing_a_selection_returns_a_valid_anchor() {
        let mut rules = named(&["a", "b", "c", "d"]);
        assert_eq!(remove_selected(&mut rules, &[1, 3]), Some(1));
        assert_eq!(order(&rules), ["a", "c"]);
        // Removing the tail leaves the anchor on the row that moved up.
        assert_eq!(remove_selected(&mut rules, &[1]), Some(0));
        assert_eq!(order(&rules), ["a"]);
        // The last removal leaves nothing to select.
        assert_eq!(remove_selected(&mut rules, &[0]), None);
        assert!(rules.is_empty());
        assert_eq!(remove_selected(&mut rules, &[]), None);
    }
}
