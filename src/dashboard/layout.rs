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
        let edge = ((w - 1120) / 2).max(24);
        let right = w - edge;
        let span = right - edge;
        let footer = self.height - 48;
        let list_top = 403;
        let list_end = (footer - 52).min(list_top + 244);
        let tools = list_end + 7;
        match slot {
            Toolbar => (0, 0, w, 58),
            Mark => (edge, 11, 36, 36),
            Brand => (edge + 47, 14, 112, 30),
            Updates => (right - 190, 12, 190, 34),
            HomeTab => (edge + 165, 12, 89, 34),
            SessionTab => (edge + 261, 12, 103, 34),
            Viewport => (0, 124, w, (footer - 124).max(1)),
            ConnectionBar => (edge, 67, span, 48),
            InviteLabel => (edge + 13, 81, 112, 20),
            InviteShell => (edge + 130, 73, span - 250, 36),
            Invite => (edge + 141, 78, span - 426, 26),
            Paste => (right - 276, 75, 152, 32),
            Connect => (right - 110, 73, 100, 36),
            LocalPanel => (edge, 143, span, 181),
            LocalTitle => (edge + 20, 160, span - 360, 39),
            ShareStateText => (edge + 20, 210, span - 360, 26),
            LocalHint => (edge + 20, 246, span - 365, 42),
            Copy => (right - 316, 166, 139, 36),
            Control => (right - 166, 166, 146, 36),
            Revoke => (right - 316, 210, 296, 27),
            NameLabel => (right - 316, 244, 296, 20),
            NameShell => (right - 316, 269, 296, 36),
            Name => (right - 304, 274, 272, 25),
            LibraryTitle => (edge, 355, 164, 27),
            Recent => (edge + 166, 352, 93, 33),
            Favorites => (edge + 265, 352, 96, 33),
            Grid => (right - 138, 352, 65, 33),
            Rows => (right - 68, 352, 68, 33),
            EmptyPanel => (edge, 393, span, 94),
            UpdateSurface => (edge, 345, span, 170),
            DevicesPanel => (edge, 393, span, (list_end - 393 + 48).max(118)),
            Devices => (edge + 12, list_top, span - 24, list_end - list_top),
            EmptyTitle => (edge + 21, 411, span - 42, 26),
            Empty => (edge + 21, 442, span - 42, 24),
            Reconnect => (edge + 12, tools, 126, 34),
            Favorite => (edge + 145, tools, 142, 34),
            Remove => (right - 116, tools, 104, 34),
            UpdateTitle => (edge + 21, 354, span - 42, 29),
            UpdateVersions => (edge + 21, 394, span - 42, 24),
            UpdateState => (edge + 21, 424, span - 42, 25),
            UpdateHint => (edge + 21, 458, span - 296, 46),
            UpdateProgress => (edge + 21, 458, span - 303, 12),
            UpdateLater => (right - 268, 472, 92, 34),
            UpdateAction => (right - 167, 472, 155, 34),
            UpdateDiagnostic => (right - 167, 352, 155, 34),
            Footer => (0, footer, w, 48),
            StatusDot => (edge + 1, footer + 20, 8, 8),
            Status => (edge + 17, footer + 12, span - 180, 31),
            Stop => (right - 153, footer + 7, 153, 34),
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
    fn maximized_dashboard_uses_a_centered_content_width_and_a_bounded_list() {
        let large = Layout::new(1920, 1040);
        let extra_wide = Layout::new(2560, 1440);
        assert_eq!(large.rect(Slot::ConnectionBar), (400, 67, 1120, 48));
        assert_eq!(extra_wide.rect(Slot::ConnectionBar), (720, 67, 1120, 48));
        assert_eq!(large.rect(Slot::Devices).3, 244);
        assert_eq!(
            large.rect(Slot::Devices).3,
            extra_wide.rect(Slot::Devices).3
        );
    }
}
