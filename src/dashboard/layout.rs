pub(super) const INITIAL_SIZE: (i32, i32) = (1040, 632);
pub(super) const MIN_SIZE: (i32, i32) = (780, 500);

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Toolbar,
    Mark,
    Brand,
    Updates,
    ConnectionBar,
    InviteLabel,
    Invite,
    Paste,
    Connect,
    NameLabel,
    Name,
    LocalPanel,
    LocalTitle,
    ShareStateText,
    LocalHint,
    Share,
    Copy,
    Revoke,
    DevicesPanel,
    DevicesDivider,
    Recent,
    Favorites,
    Grid,
    Rows,
    Devices,
    Empty,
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
        let edge = if w >= 1000 { 36 } else { 24 };
        let right = w - edge;
        let span = right - edge;
        let footer = self.height - 47;
        let list_top = 356;
        let list_end = footer - 52;
        match slot {
            Toolbar => (0, 0, w, 54),
            Mark => (edge, 10, 34, 34),
            Brand => (edge + 44, 14, 150, 28),
            Updates => (right - 218, 10, 218, 34),
            ConnectionBar => (0, 54, w, 94),
            InviteLabel => (edge, 63, 240, 20),
            Invite => (edge, 86, span - 250, 36),
            Paste => (right - 240, 86, 72, 36),
            Connect => (right - 158, 86, 158, 36),
            NameLabel => (edge, 125, 132, 20),
            Name => (edge + 134, 122, 228, 25),
            LocalPanel => (edge, 168, span, 136),
            LocalTitle => (edge + 22, 180, 312, 23),
            ShareStateText => (edge + 22, 206, span - 302, 45),
            LocalHint => (edge + 23, 262, span - 282, 22),
            Share => (right - 234, 182, 212, 35),
            Copy => (right - 234, 222, 212, 32),
            Revoke => (right - 234, 259, 212, 30),
            DevicesPanel => (edge, 316, span, footer - 326),
            DevicesDivider => (edge, 351, span, 1),
            Recent => (edge, 316, 100, 33),
            Favorites => (edge + 108, 316, 104, 33),
            Grid => (right - 161, 316, 76, 33),
            Rows => (right - 76, 316, 76, 33),
            Devices => (edge, list_top, span, list_end - list_top),
            Empty => (edge + 12, (list_top + list_end) / 2 - 10, span - 24, 21),
            Reconnect => (edge, footer - 43, 128, 33),
            Favorite => (edge + 137, footer - 43, 145, 33),
            Remove => (right - 112, footer - 43, 112, 33),
            UpdateTitle => (edge + 16, 323, 230, 28),
            UpdateVersions => (edge + 16, 352, span - 32, 22),
            UpdateState => (edge + 16, 377, span - 32, 24),
            UpdateHint => (edge + 16, 405, span - 292, 32),
            UpdateProgress => (edge + 16, 408, span - 300, 10),
            UpdateLater => (right - 270, footer - 41, 94, 33),
            UpdateAction => (right - 165, footer - 41, 165, 33),
            Footer => (0, footer, w, 47),
            StatusDot => (edge, footer + 20, 8, 8),
            Status => (edge + 17, footer + 13, span - 190, 30),
            Stop => (right - 158, footer + 7, 158, 33),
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
                ConnectionBar,
                InviteLabel,
                Invite,
                Paste,
                Connect,
                NameLabel,
                Name,
                LocalPanel,
                LocalTitle,
                ShareStateText,
                LocalHint,
                Share,
                Copy,
                Revoke,
                DevicesPanel,
                DevicesDivider,
                Recent,
                Favorites,
                Grid,
                Rows,
                Devices,
                Empty,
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
                (Paste, Connect),
                (NameLabel, Name),
                (ShareStateText, Share),
                (LocalHint, Revoke),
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
    fn invite_and_device_list_use_the_extra_space_when_maximized() {
        let restored = Layout::new(INITIAL_SIZE.0, INITIAL_SIZE.1);
        let maximized = Layout::new(1365, 720);
        assert_eq!(
            maximized.rect(Slot::Invite).2 - restored.rect(Slot::Invite).2,
            325
        );
        assert_eq!(
            maximized.rect(Slot::Devices).3 - restored.rect(Slot::Devices).3,
            88
        );
    }
}
