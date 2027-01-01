pub(super) const INITIAL_SIZE: (i32, i32) = (1060, 620);
pub(super) const MIN_SIZE: (i32, i32) = (760, 460);
pub(super) const TITLE_HEIGHT: i32 = 30;
pub(super) const WEB_SESSION_HEIGHT: i32 = 92;
pub(super) const DEVICE_TILE_SIZE: (i32, i32) = (208, 46);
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
    WebViewport,
    WebConnecting,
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
    Copy,
    LibraryRule,
    UpdateSurface,
    Devices,
    EmptyTitle,
    Empty,
    Recent,
    Favorites,
    Reconnect,
    Rename,
    RenameField,
    SaveRename,
    CancelRename,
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
        let edge = 18;
        let right = w - edge;
        let span = right - edge;
        let updates_top = 147;
        let update_width = span.min(800);
        let update_right = edge + update_width;
        let list_top = 187;
        let tools = self.height - 66;
        let list_end = tools - 8;
        let center = w / 2;
        match slot {
            Toolbar => (0, 0, w, TITLE_HEIGHT),
            Mark => (10, 6, 18, 18),
            Brand => (35, 0, 68, TITLE_HEIGHT),
            Minimize => (w - 131, 0, 42, TITLE_HEIGHT),
            Maximize => (w - 86, 0, 42, TITLE_HEIGHT),
            Close => (w - 43, 0, 43, TITLE_HEIGHT),
            Updates => (w - 45, TITLE_HEIGHT, 45, 32),
            HomeTab => (106, 3, 145, 24),
            SessionTab => (255, 3, 164, 24),
            NewTab => (255, 3, 28, 24),
            SessionAddress => (32, TITLE_HEIGHT, w - 164, 32),
            SessionScale => (w - 128, TITLE_HEIGHT, 39, 32),
            SessionControl => (w - 88, TITLE_HEIGHT, 39, 32),
            Viewport => (0, 62, w, (self.height - 64).max(1)),
            Connecting => (0, (self.height + 62) / 2 - 14, w, 28),
            WebViewport => {
                let top = WEB_SESSION_HEIGHT;
                (0, top, w, (self.height - top).max(1))
            }
            WebConnecting => (0, (self.height + WEB_SESSION_HEIGHT) / 2 - 14, w, 28),
            ConnectionBar => (0, TITLE_HEIGHT, w, 32),
            InviteLabel => (29, 34, 16, 24),
            Invite => (32, 37, w - 244, 23),
            Paste => (w - 207, TITLE_HEIGHT, 30, 32),
            Connect => (w - 172, 33, 120, 26),
            LocalTitle => (center - 164, 80, 217, 32),
            ShareStateText => (center - 164, 112, 217, 22),
            Copy => (center + 57, 91, 108, 30),
            NameLabel => (right - 280, 141, 113, 29),
            NameShell => (right - 164, 142, 164, 27),
            Name => (right - 156, 146, 149, 20),
            Recent => (edge, 144, 114, 32),
            Favorites => (edge + 124, 144, 78, 32),
            UpdateSurface => (edge, updates_top, update_width, 178),
            LibraryRule => (edge, 175, span, 1),
            Devices => (edge, list_top, span, list_end - list_top),
            EmptyTitle => (edge, 187, span, 27),
            Empty => (edge, 216, span, 25),
            Reconnect => (edge, tools, 114, 32),
            Rename => (edge + 122, tools, 106, 32),
            RenameField => (edge, tools + 4, span - 204, 24),
            SaveRename => (right - 192, tools, 88, 32),
            CancelRename => (right - 96, tools, 96, 32),
            Remove => (right - 100, tools, 100, 32),
            UpdateTitle => (edge + 21, updates_top + 13, update_width - 205, 30),
            UpdateVersions => (edge + 21, updates_top + 52, update_width - 42, 26),
            UpdateState => (edge + 21, updates_top + 80, update_width - 42, 26),
            UpdateHint => (edge + 21, updates_top + 112, update_width - 300, 39),
            UpdateProgress => (edge + 21, updates_top + 122, update_width - 325, 10),
            UpdateLater => (update_right - 262, updates_top + 124, 91, 33),
            UpdateAction => (update_right - 162, updates_top + 124, 140, 33),
            StatusDot => (8, 38, 15, 15),
            Status => (edge, self.height - 29, span, 24),
            Stop => (w - 292, 3, 151, 24),
            StopViewing => (421, 3, 27, 24),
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
                NewTab,
                SessionTab,
                SessionAddress,
                SessionScale,
                SessionControl,
                Viewport,
                Connecting,
                WebViewport,
                WebConnecting,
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
                Copy,
                LibraryRule,
                UpdateSurface,
                Devices,
                EmptyTitle,
                Empty,
                Recent,
                Favorites,
                Reconnect,
                Rename,
                RenameField,
                SaveRename,
                CancelRename,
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
                (Brand, HomeTab),
                (HomeTab, NewTab),
                (HomeTab, SessionTab),
                (SessionTab, StopViewing),
                (StopViewing, Stop),
                (Stop, Minimize),
                (Invite, Paste),
                (LocalTitle, Copy),
                (ShareStateText, Copy),
                (Recent, Favorites),
                (SessionAddress, SessionScale),
                (SessionScale, SessionControl),
                (SessionControl, Updates),
                (Paste, Connect),
                (Connect, Updates),
                (Reconnect, Rename),
                (Rename, Remove),
                (RenameField, SaveRename),
                (SaveRename, CancelRename),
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
        assert_eq!(
            reference.rect(WebViewport),
            (0, WEB_SESSION_HEIGHT, 1536, 731)
        );
        assert_eq!(reference.rect(LocalTitle), (604, 80, 217, 32));
        assert_eq!(reference.rect(Copy), (825, 91, 108, 30));
        assert_eq!(reference.rect(LibraryRule), (18, 175, 1500, 1));
        assert_eq!(reference.rect(Devices), (18, 187, 1500, 562));
        assert_eq!(reference.rect(UpdateSurface), (18, 147, 800, 178));
        assert_eq!(Layout::new(2560, 1440).rect(Devices), (18, 187, 2524, 1179));
    }
}
