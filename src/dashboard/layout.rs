pub(super) const INITIAL_SIZE: (i32, i32) = (1100, 675);
pub(super) const MIN_SIZE: (i32, i32) = (760, 570);

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Toolbar,
    Mark,
    Brand,
    Minimize,
    Maximize,
    Close,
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
    LocalTitle,
    ShareStateText,
    LocalHint,
    Copy,
    Control,
    Revoke,
    LibraryTitle,
    DevicesPanel,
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
        let edge = if w >= 1200 { 37 } else { 20 };
        let right = w - edge;
        let span = right - edge;
        let library_title = 306;
        let updates_top = 300;
        let list_top = 353;
        let tools = self.height - 44;
        let list_end = tools - 8;
        match slot {
            Toolbar => (0, 0, w, 39),
            Mark => (9, 9, 22, 20),
            Brand => (40, 8, 84, 24),
            Minimize => (w - 143, 0, 46, 38),
            Maximize => (w - 96, 0, 46, 38),
            Close => (w - 49, 0, 49, 38),
            Updates => (w - 51, 39, 47, 38),
            HomeTab => (128, 4, 171, 30),
            SessionTab => (303, 4, 128, 30),
            Viewport => (0, 126, w, (self.height - 126).max(1)),
            ConnectionBar => (0, 39, w, 39),
            InviteLabel => (39, 46, 16, 23),
            InviteShell => (39, 39, w - 91, 39),
            Invite => (56, 44, w - 200, 28),
            Paste => (w - 140, 41, 40, 35),
            Connect => (w - 98, 41, 44, 35),
            LocalTitle => (w / 2 - 375, 160, 193, 35),
            ShareStateText => (w / 2 - 172, 138, 354, 71),
            LocalHint => (w / 2 - 172, 207, 354, 22),
            Copy => (w / 2 + 204, 160, 124, 35),
            Control => (edge, 202, 70, 34),
            Revoke => (w / 2 + 204, 198, 124, 31),
            NameLabel => (right - 379, 253, 114, 24),
            NameShell => (right - 262, 248, 159, 35),
            Name => (right - 254, 252, 143, 27),
            LibraryTitle => (edge, library_title, 210, 27),
            Recent => (edge, 246, 162, 39),
            Favorites => (edge + 178, 246, 100, 39),
            Grid => (right - 92, 246, 42, 39),
            Rows => (right - 44, 246, 44, 39),
            UpdateSurface => (edge, updates_top, span, 169),
            DevicesPanel => (edge, list_top, span, (list_end - list_top).max(1)),
            Devices => (edge, list_top, span, list_end - list_top),
            EmptyTitle => (edge, list_top + 3, span - 34, 22),
            Empty => (edge, list_top + 27, span - 34, 22),
            Reconnect => (edge + 12, tools, 126, 34),
            Favorite => (edge + 145, tools, 142, 34),
            Remove => (right - 116, tools, 104, 34),
            UpdateTitle => (edge + 21, updates_top + 9, span - 42, 29),
            UpdateVersions => (edge + 21, updates_top + 49, span - 42, 24),
            UpdateState => (edge + 21, updates_top + 79, span - 42, 25),
            UpdateHint => (edge + 21, updates_top + 113, span - 296, 46),
            UpdateProgress => (edge + 21, updates_top + 113, span - 303, 12),
            UpdateLater => (right - 268, updates_top + 124, 92, 34),
            UpdateAction => (right - 167, updates_top + 124, 155, 34),
            UpdateDiagnostic => (right - 167, updates_top + 7, 155, 34),
            Footer => (0, 78, w, 48),
            StatusDot => (11, 49, 17, 17),
            Status => (155, 92, w - 310, 23),
            Stop => (w - 295, 4, 144, 30),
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
                Minimize,
                Maximize,
                Close,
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
                LocalTitle,
                ShareStateText,
                LocalHint,
                Copy,
                Control,
                Revoke,
                LibraryTitle,
                DevicesPanel,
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
                (ShareStateText, Copy),
                (Recent, Favorites),
                (Favorites, Grid),
                (Grid, Rows),
                (Reconnect, Favorite),
                (Favorite, Remove),
                (UpdateHint, UpdateLater),
                (UpdateLater, UpdateAction),
            ] {
                let (x, _, w, _) = layout.rect(left);
                assert!(x + w <= layout.rect(right).0);
            }
        }
    }

    #[test]
    fn browser_chrome_and_device_library_use_the_available_space() {
        let large = Layout::new(1920, 1040);
        let extra_wide = Layout::new(2560, 1440);
        assert_eq!(large.rect(Slot::ConnectionBar), (0, 39, 1920, 39));
        assert_eq!(extra_wide.rect(Slot::ConnectionBar), (0, 39, 2560, 39));
        assert_eq!(large.rect(Slot::Devices).1, 353);
        assert_eq!(extra_wide.rect(Slot::Devices).1, 353);
        assert_eq!(large.rect(Slot::Devices).3, 635);
        assert_eq!(extra_wide.rect(Slot::Devices).3, 1035);
    }
}
