pub(super) const INITIAL_SIZE: (i32, i32) = (1100, 675);
pub(super) const MIN_SIZE: (i32, i32) = (760, 570);

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Toolbar,
    Mark,
    Brand,
    Updates,
    HomeTab,
    SessionTab,
    Viewport,
    ConnectionBar,
    InviteLabel,
    InviteShell,
    Invite,
    Paste,
    Connect,
    NameLabel,
    NameShell,
    Name,
    LocalPanel,
    LocalTitle,
    ShareStateText,
    LocalHint,
    Copy,
    Control,
    Revoke,
    LibraryTitle,
    DevicesPanel,
    EmptyPanel,
    UpdateSurface,
    Devices,
    EmptyTitle,
    Empty,
    Recent,
    Favorites,
    Grid,
    Rows,
    Reconnect,
    Favorite,
    Remove,
    UpdateTitle,
    UpdateVersions,
    UpdateState,
    UpdateHint,
    UpdateProgress,
    UpdateLater,
    UpdateAction,
    UpdateDiagnostic,
    Footer,
    StatusDot,
    Status,
    Stop,
}

pub(super) struct Layout {
    width: i32,
    height: i32,
}

impl Layout {
    pub(super) fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }

    pub(super) fn rect(&self, slot: Slot) -> (i32, i32, i32, i32) {
        use Slot::*;
        let w = self.width;
        let edge = 22;
        let right = w - edge;
        let span = right - edge;
        let footer = self.height - 40;
        let list_top = 283;
        let list_end = (footer - 53).min(list_top + 340);
        let tools = list_end + 7;
        match slot {
            Toolbar => (0, 0, w, 48),
            Mark => (edge, 9, 29, 29),
            Brand => (edge + 39, 11, 102, 27),
            Updates => (right - 148, 7, 148, 33),
            HomeTab => (edge + 148, 7, 104, 38),
            SessionTab => (edge + 259, 7, 142, 38),
            Viewport => (0, 106, w, (footer - 106).max(1)),
            ConnectionBar => (edge, 54, span, 44),
            InviteLabel => (edge + 12, 65, 108, 21),
            InviteShell => (edge + 122, 58, span - 234, 36),
            Invite => (edge + 134, 63, span - 400, 26),
            Paste => (right - 262, 60, 144, 32),
            Connect => (right - 104, 58, 94, 36),
            LocalPanel => (edge, 113, span, 111),
            LocalTitle => (edge + 16, 122, span - 355, 33),
            ShareStateText => (edge + 16, 159, span - 355, 23),
            LocalHint => (edge + 16, 188, span - 355, 24),
            Copy => (right - 319, 125, 141, 34),
            Control => (right - 169, 125, 148, 34),
            Revoke => (right - 319, 172, 141, 34),
            NameLabel => (right - 169, 161, 148, 20),
            NameShell => (right - 169, 181, 148, 30),
            Name => (right - 161, 184, 132, 24),
            LibraryTitle => (edge, 241, 164, 27),
            Recent => (edge + 166, 238, 93, 33),
            Favorites => (edge + 265, 238, 96, 33),
            Grid => (right - 138, 238, 65, 33),
            Rows => (right - 68, 238, 68, 33),
            EmptyPanel => (edge, 275, span, 101),
            UpdateSurface => (edge, 232, span, 170),
            DevicesPanel => (edge, 275, span, (list_end - 275 + 48).max(118)),
            Devices => (edge + 12, list_top, span - 24, list_end - list_top),
            EmptyTitle => (edge + 17, 292, span - 34, 26),
            Empty => (edge + 17, 325, span - 34, 24),
            Reconnect => (edge + 12, tools, 126, 34),
            Favorite => (edge + 145, tools, 142, 34),
            Remove => (right - 116, tools, 104, 34),
            UpdateTitle => (edge + 21, 241, span - 42, 29),
            UpdateVersions => (edge + 21, 281, span - 42, 24),
            UpdateState => (edge + 21, 311, span - 42, 25),
            UpdateHint => (edge + 21, 345, span - 296, 46),
            UpdateProgress => (edge + 21, 345, span - 303, 12),
            UpdateLater => (right - 268, 356, 92, 34),
            UpdateAction => (right - 167, 356, 155, 34),
            UpdateDiagnostic => (right - 167, 239, 155, 34),
            Footer => (0, footer, w, 40),
            StatusDot => (edge + 1, footer + 16, 8, 8),
            Status => (edge + 17, footer + 8, span - 180, 29),
            Stop => (right - 153, footer + 4, 153, 32),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_fit_at_minimum_size_and_in_a_wide_window() {
        use Slot::*;
        for (width, height) in [MIN_SIZE, INITIAL_SIZE, (1365, 720), (1920, 1040)] {
            let layout = Layout::new(width, height);
            for slot in [
                Toolbar,
                Mark,
                Brand,
                Updates,
                HomeTab,
                SessionTab,
                Viewport,
                ConnectionBar,
                InviteLabel,
                InviteShell,
                Invite,
                Paste,
                Connect,
                NameLabel,
                NameShell,
                Name,
                LocalPanel,
                LocalTitle,
                ShareStateText,
                LocalHint,
                Copy,
                Control,
                Revoke,
                LibraryTitle,
                DevicesPanel,
                EmptyPanel,
                UpdateSurface,
                Devices,
                EmptyTitle,
                Empty,
                Recent,
                Favorites,
                Grid,
                Rows,
                Reconnect,
                Favorite,
                Remove,
                UpdateTitle,
                UpdateVersions,
                UpdateState,
                UpdateHint,
                UpdateProgress,
                UpdateLater,
                UpdateAction,
                UpdateDiagnostic,
                Footer,
                StatusDot,
                Status,
                Stop,
            ] {
                let (x, y, w, h) = layout.rect(slot);
                assert!(x >= 0 && y >= 0 && w > 0 && h > 0);
                assert!(x + w <= width && y + h <= height);
            }
            for (left, right) in [
                (Brand, Updates),
                (Invite, Paste),
                (Copy, Control),
                (LibraryTitle, Recent),
                (Recent, Favorites),
                (Favorites, Grid),
                (Grid, Rows),
                (Reconnect, Favorite),
                (Favorite, Remove),
                (UpdateHint, UpdateLater),
                (UpdateLater, UpdateAction),
                (Status, Stop),
            ] {
                let (x, _, w, _) = layout.rect(left);
                assert!(x + w <= layout.rect(right).0);
            }
        }
    }

    #[test]
    fn browser_chrome_uses_the_available_width_and_keeps_the_list_bounded() {
        let large = Layout::new(1920, 1040);
        let extra_wide = Layout::new(2560, 1440);
        assert_eq!(large.rect(Slot::ConnectionBar), (22, 54, 1876, 44));
        assert_eq!(extra_wide.rect(Slot::ConnectionBar), (22, 54, 2516, 44));
        assert_eq!(large.rect(Slot::Devices).3, 340);
        assert_eq!(
            large.rect(Slot::Devices).3,
            extra_wide.rect(Slot::Devices).3
        );
    }
}
