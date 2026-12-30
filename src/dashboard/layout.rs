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
    NewTab,
    SessionAddress,
    SessionFavorite,
    SessionScale,
    SessionTest,
    SessionControl,
    SessionFolder,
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
    LocalInfo,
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
    Compact,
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
    StopViewing,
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
        let center = w / 2;
        let wide = w >= 900;
        let invite_action = (center + 274).min(right - 125);
        let address_width = if wide { 376 } else { 328 };
        let address_left = center - address_width / 2;
        match slot {
            Toolbar => (0, 0, w, 39),
            Mark => (9, 9, 22, 20),
            Brand => (40, 8, 84, 24),
            Minimize => (w - 143, 0, 46, 38),
            Maximize => (w - 96, 0, 46, 38),
            Close => (w - 49, 0, 49, 38),
            Updates => (w - 50, 39, 49, 38),
            HomeTab => (128, 4, 199, 30),
            SessionTab => (331, 4, 162, 30),
            NewTab => (332, 4, 32, 30),
            SessionAddress => (55, 44, w - 369, 30),
            SessionFavorite => (w - 304, 39, 40, 38),
            SessionScale => (w - 262, 39, 40, 38),
            SessionTest => (w - 221, 39, 40, 38),
            SessionControl => (w - 180, 39, 39, 38),
            SessionFolder => (w - 140, 39, 40, 38),
            Viewport => (0, 126, w, (self.height - 126).max(1)),
            ConnectionBar => (0, 39, w, 39),
            InviteLabel => (39, 46, 16, 23),
            InviteShell => (39, 39, w - 91, 39),
            Invite => (56, 44, w - 200, 28),
            Paste => (w - 140, 41, 40, 35),
            Connect => (w - 98, 41, 44, 35),
            LocalTitle => (
                edge.max(center - 375),
                162,
                if wide { 184 } else { 172 },
                35,
            ),
            ShareStateText => (address_left, 135, address_width, 87),
            LocalInfo => (invite_action - 70, 162, 28, 35),
            Copy => (invite_action, 162, 125, 35),
            Control => (edge, 202, 70, 34),
            Revoke => (invite_action - 40, 162, 31, 35),
            NameLabel => (right - 379, 253, 114, 24),
            NameShell => (right - 262, 248, 159, 35),
            Name => (right - 254, 252, 143, 27),
            LibraryTitle => (edge, library_title, 210, 27),
            Favorites => (edge, 249, 104, 39),
            Recent => (edge + 123, 249, 172, 39),
            Grid => (right - 136, 246, 42, 39),
            Compact => (right - 92, 246, 42, 39),
            Rows => (right - 44, 246, 44, 39),
            UpdateSurface => (edge, updates_top, span, 169),
            DevicesPanel => (edge, list_top, span, (list_end - list_top).max(1)),
            Devices => (edge, list_top, span, list_end - list_top),
            EmptyTitle => (edge, list_top + 7, span - 34, 23),
            Empty => (edge, list_top + 31, span - 34, 22),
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
            Status => (24, 91, w - 48, 26),
            Stop => (w - 295, 4, 144, 30),
            StopViewing => (w - 98, 39, 44, 38),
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
                SessionAddress,
                SessionFavorite,
                SessionScale,
                SessionTest,
                SessionControl,
                SessionFolder,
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
                LocalInfo,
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
                Compact,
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
                StopViewing,
            ] {
                let (x, y, w, h) = layout.rect(slot);
                assert!(x >= 0 && y >= 0 && w > 0 && h > 0);
                assert!(x + w <= width && y + h <= height);
            }
            for (left, right) in [
                (Brand, Updates),
                (Invite, Paste),
                (LocalTitle, ShareStateText),
                (ShareStateText, LocalInfo),
                (LocalInfo, Revoke),
                (Revoke, Copy),
                (Favorites, Recent),
                (Recent, Grid),
                (SessionAddress, SessionFavorite),
                (SessionFavorite, SessionScale),
                (SessionScale, SessionTest),
                (SessionTest, SessionControl),
                (SessionControl, SessionFolder),
                (SessionFolder, StopViewing),
                (Grid, Compact),
                (Compact, Rows),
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
