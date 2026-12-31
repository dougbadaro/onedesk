pub(super) const INITIAL_SIZE: (i32, i32) = (1100, 675);
pub(super) const MIN_SIZE: (i32, i32) = (760, 570);
pub(super) const TITLE_HEIGHT: i32 = 30;
pub(super) const DEVICE_TILE_SIZE: (i32, i32) = (235, 180);
pub(super) const DEVICE_TILE_GAP: i32 = 8;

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
    SessionScale,
    SessionControl,
    Viewport,
    Connecting,
    ConnectionBar,
    InviteLabel,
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
    Revoke,
    LibraryRule,
    UpdateSurface,
    Devices,
    EmptyTitle,
    Empty,
    Recent,
    Grid,
    Compact,
    Rows,
    Reconnect,
    Remove,
    UpdateTitle,
    UpdateVersions,
    UpdateState,
    UpdateHint,
    UpdateProgress,
    UpdateLater,
    UpdateAction,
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
        let edge = 29;
        let right = w - edge;
        let span = right - edge;
        let updates_top = 162;
        let update_width = span.min(800);
        let update_right = edge + update_width;
        let list_top = 226;
        let tools = self.height - 58;
        let list_end = tools - 8;
        let center = w / 2;
        match slot {
            Toolbar => (0, 0, w, TITLE_HEIGHT),
            Mark => (5, 5, 20, 20),
            Brand => (33, 0, 66, 29),
            Minimize => (w - 131, 0, 42, TITLE_HEIGHT),
            Maximize => (w - 86, 0, 42, TITLE_HEIGHT),
            Close => (w - 43, 0, 43, TITLE_HEIGHT),
            Updates => (w - 45, TITLE_HEIGHT, 45, 32),
            HomeTab => (103, 2, 158, 25),
            SessionTab => (264, 2, 158, 25),
            NewTab => (262, 2, 27, 25),
            SessionAddress => (45, TITLE_HEIGHT, w - 212, 32),
            SessionScale => (w - 167, TITLE_HEIGHT, 39, 32),
            SessionControl => (w - 127, TITLE_HEIGHT, 39, 32),
            Viewport => (0, 62, w, (self.height - 64).max(1)),
            Connecting => (0, (self.height + 62) / 2 - 14, w, 28),
            ConnectionBar => (0, TITLE_HEIGHT, w, 32),
            InviteLabel => (29, 34, 16, 24),
            Invite => (44, 37, w - 253, 23),
            Paste => (w - 205, TITLE_HEIGHT, 30, 32),
            Connect => (w - 171, 34, 118, 24),
            LocalTitle => (center - 302, 86, 148, 34),
            ShareStateText => (center - 147, 70, 310, 54),
            LocalInfo => (center + 163, 90, 23, 28),
            Revoke => (center + 188, 90, 23, 28),
            Copy => (center + 218, 90, 100, 28),
            NameLabel => (right - 379, 161, 112, 29),
            NameShell => (right - 265, 162, 143, 27),
            Name => (right - 257, 166, 129, 20),
            Recent => (edge, 162, 270, 30),
            Grid => (w - 140, 161, 37, 30),
            Compact => (w - 102, 161, 37, 30),
            Rows => (w - 65, 161, 39, 30),
            UpdateSurface => (edge, updates_top, update_width, 178),
            LibraryRule => (edge, 211, span, 1),
            Devices => (edge, list_top, span, list_end - list_top),
            EmptyTitle => (edge, 223, span - 34, 27),
            Empty => (edge, 251, span - 34, 25),
            Reconnect => (edge, tools, 114, 32),
            Remove => (right - 100, tools, 100, 32),
            UpdateTitle => (edge + 21, updates_top + 13, update_width - 205, 30),
            UpdateVersions => (edge + 21, updates_top + 52, update_width - 42, 26),
            UpdateState => (edge + 21, updates_top + 80, update_width - 42, 26),
            UpdateHint => (edge + 21, updates_top + 112, update_width - 300, 39),
            UpdateProgress => (edge + 21, updates_top + 122, update_width - 325, 10),
            UpdateLater => (update_right - 262, updates_top + 124, 91, 33),
            UpdateAction => (update_right - 162, updates_top + 124, 140, 33),
            StatusDot => (8, 38, 15, 15),
            Status => (28, 125, w - 56, 28),
            Stop => (w - 295, 2, 144, 25),
            StopViewing => (w - 87, TITLE_HEIGHT, 40, 32),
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
                SessionScale,
                SessionControl,
                Viewport,
                Connecting,
                ConnectionBar,
                InviteLabel,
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
                Revoke,
                LibraryRule,
                UpdateSurface,
                Devices,
                EmptyTitle,
                Empty,
                Recent,
                Grid,
                Compact,
                Rows,
                Reconnect,
                Remove,
                UpdateTitle,
                UpdateVersions,
                UpdateState,
                UpdateHint,
                UpdateProgress,
                UpdateLater,
                UpdateAction,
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
                (Recent, Grid),
                (SessionAddress, SessionScale),
                (SessionScale, SessionControl),
                (SessionControl, StopViewing),
                (Paste, Connect),
                (Connect, Updates),
                (Grid, Compact),
                (Compact, Rows),
                (Reconnect, Remove),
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
        use Slot::*;
        let reference = Layout::new(1536, 823);
        assert_eq!(reference.rect(Toolbar), (0, 0, 1536, 30));
        assert_eq!(reference.rect(ConnectionBar), (0, 30, 1536, 32));
        assert_eq!(reference.rect(Viewport), (0, 62, 1536, 759));
        assert_eq!(reference.rect(LocalTitle), (466, 86, 148, 34));
        assert_eq!(reference.rect(Copy), (986, 90, 100, 28));
        assert_eq!(reference.rect(LibraryRule), (29, 211, 1478, 1));
        assert_eq!(reference.rect(Devices), (29, 226, 1478, 531));
        assert_eq!(reference.rect(UpdateSurface), (29, 162, 800, 178));
        assert_eq!(Layout::new(2560, 1440).rect(Devices), (29, 226, 2502, 1148));
    }
}
