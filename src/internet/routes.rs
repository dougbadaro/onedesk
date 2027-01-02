use iroh::endpoint::transports::{Addr, PathSelection, PathSelectionContext, PathSelector};

#[derive(Debug)]
pub(super) struct Interactive;

// Compare paths in microseconds. Avoid treating the first lost probe on a
// newly opened path as sustained congestion. Keep relays as fallback.
fn score(rtt: u64, sent: u64, lost: u64, current: bool) -> u64 {
    let penalty = if sent >= 32 {
        lost.saturating_mul(500_000)
            .checked_div(sent)
            .unwrap_or_default()
            .min(80_000)
    } else {
        0
    };
    rtt.saturating_add(penalty)
        .saturating_add(if current { 0 } else { 5_000 })
}

impl PathSelector for Interactive {
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        let mut selection = PathSelection::none();
        let mut best = None;
        for path in ctx.paths() {
            let Some(stats) = path.stats() else {
                continue;
            };
            let net = path.network_path();
            let current = ctx.current() == Some(net);
            let rank = (
                !matches!(net.remote(), Addr::Ip(_)),
                score(
                    stats.rtt.as_micros() as u64,
                    stats.sent_packets,
                    stats.lost_packets,
                    current,
                ),
                !current,
            );
            if best.as_ref().is_none_or(|(old, _)| rank < *old) {
                best = Some((rank, path));
            }
        }
        if let Some(((_, _, true), path)) = best {
            selection.set(&path);
        }
        selection
    }
}

#[test]
fn avoid_flapping_and_penalize_sustained_loss() {
    assert!(score(30000, 100, 0, true) < score(27000, 100, 0, false));
    assert!(score(30000, 100, 5, true) > score(38000, 100, 0, false));
    assert_eq!(score(30000, 1, 1, true), 30000);
}
