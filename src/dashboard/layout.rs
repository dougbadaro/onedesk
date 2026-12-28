pub(super) const INITIAL_SIZE: (i32, i32) = (900, 530);
pub(super) const MIN_SIZE: (i32, i32) = (800, 450);

#[derive(Clone, Copy)]
pub(super) enum Slot {
    Toolbar,
    ConnectionBar,
    Mark,
    MarkText,
    Brand,
    InviteLabel,
    Invite,
    Paste,
    NameLabel,
    Name,
    Connect,
    LocalPanel,
    LocalTitle,
    ShareStateText,
    Share,
    Copy,
    Revoke,
    DevicesPanel,
    DevicesDivider,
    DevicesTitle,
    DevicesHint,
    Devices,
    Empty,
    Reconnect,
    Remove,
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
        let footer = self.height - 48;
        let name_left = w - 191;
        let paste_left = w - 270;
        let local_left = (w - 688) / 2;
        let devices_bottom = footer - 36;
        match slot {
            Toolbar => (0, 0, w, 43),
            ConnectionBar => (0, 43, w, 51),
            Mark => (24, 7, 30, 30),
            MarkText => (25, 13, 28, 20),
            Brand => (65, 10, 120, 25),
            InviteLabel => (24, 57, 122, 22),
            Invite => (153, 51, paste_left - 163, 34),
            Paste => (paste_left, 51, 70, 34),
            NameLabel => (name_left - 130, 13, 122, 23),
            Name => (name_left, 7, 167, 30),
            Connect => (w - 190, 51, 166, 34),
            LocalPanel => (0, 94, w, 134),
            LocalTitle => (local_left, 134, 190, 32),
            ShareStateText => (local_left + 192, 124, 270, 46),
            Share => (local_left + 478, 128, 210, 36),
            Copy => (local_left + 192, 177, 151, 31),
            Revoke => (local_left + 355, 177, 233, 31),
            DevicesPanel => (0, 228, w, footer - 228),
            DevicesDivider => (44, 303, w - 88, 1),
            DevicesTitle => (44, 243, 330, 31),
            DevicesHint => (44, 278, w - 88, 22),
            Devices => (44, 308, w - 88, devices_bottom - 308),
            Empty => (56, (308 + devices_bottom) / 2 - 9, w - 112, 24),
            Reconnect => (w - 294, 243, 120, 34),
            Remove => (w - 162, 243, 118, 34),
            Footer => (0, footer, w, 48),
            StatusDot => (24, footer + 20, 8, 8),
            Status => (42, footer + 12, w - 242, 34),
            Stop => (w - 178, footer + 7, 154, 34),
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
                ConnectionBar,
                Mark,
                MarkText,
                Brand,
                InviteLabel,
                Invite,
                Paste,
                NameLabel,
                Name,
                Connect,
                LocalPanel,
                LocalTitle,
                ShareStateText,
                Share,
                Copy,
                Revoke,
                DevicesPanel,
                DevicesDivider,
                DevicesTitle,
                DevicesHint,
                Devices,
                Empty,
                Reconnect,
                Remove,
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
                (InviteLabel, Invite),
                (Invite, Paste),
                (Paste, Connect),
                (NameLabel, Name),
                (LocalTitle, ShareStateText),
                (ShareStateText, Share),
                (Copy, Revoke),
                (DevicesTitle, Reconnect),
                (Reconnect, Remove),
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
            465
        );
        assert_eq!(
            maximized.rect(Slot::Devices).3 - restored.rect(Slot::Devices).3,
            190
        );
    }
}
