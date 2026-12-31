use std::time::{Duration, Instant};

use a3_gateway::Call;
use a3_protocol::NetworkView;
use tokio::sync::mpsc;

use crate::world::new_state;

const INTERVAL: Duration = Duration::from_secs(15);
const VALID: Duration = Duration::from_secs(30);

#[derive(Default)]
pub(crate) struct Network {
    connections: u64,
    disconnected_at_ms: Option<u64>,
    sent: Option<(String, Instant)>,
    sample: Option<(Duration, Instant)>,
}

impl Network {
    pub fn connected(&mut self, replaced: bool, now_ms: u64) {
        if replaced {
            self.disconnected_at_ms = Some(now_ms);
        }
        self.connections = self.connections.saturating_add(1);
        self.sent = None;
        self.sample = None;
    }

    pub fn probe(&mut self, calls: &mpsc::Sender<Call>, now: Instant) {
        if calls.capacity() <= 1
            || self.sent.as_ref().is_some_and(|(_, at)| now.duration_since(*at) < INTERVAL)
        {
            return;
        }
        if let Ok(slot) = calls.try_reserve() {
            let token = new_state();
            slot.send(Call::Probe(token.clone()));
            self.sent = Some((token, now));
        }
    }

    pub fn receive(&mut self, token: &str, now: Instant) {
        let Some((expected, at)) = &mut self.sent else { return };
        let elapsed = now.duration_since(*at);
        if !expected.is_empty() && expected == token && elapsed < INTERVAL {
            expected.clear();
            self.sample = Some((elapsed, now));
        }
    }

    pub fn view(&self, online: bool, seen: Option<u64>, now: Instant) -> NetworkView {
        let sample = self.sample.filter(|(_, at)| online && now.duration_since(*at) < VALID);
        NetworkView {
            reconnects: self.connections.saturating_sub(1),
            disconnected_at_ms: seen.max(self.disconnected_at_ms),
            round_trip_ms: sample.and_then(|(duration, _)| u64::try_from(duration.as_millis()).ok()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_reply_on_the_current_connection_counts() {
        let now = Instant::now();
        let mut network = Network::default();
        network.connected(false, 10);
        let (calls, mut inbox) = mpsc::channel(2);
        network.probe(&calls, now);
        let Ok(Call::Probe(first)) = inbox.try_recv() else { panic!("应该收到探测") };
        network.receive("other", now);
        assert_eq!(network.view(true, None, now).round_trip_ms, None);
        network.receive(&first, now + Duration::from_millis(43));
        network.receive(&first, now + Duration::from_secs(1));
        network.probe(&calls, now + Duration::from_secs(2));
        assert!(inbox.is_empty());
        let view = network.view(true, Some(8), now + Duration::from_secs(3));
        assert_eq!(view.round_trip_ms, Some(43));
        assert_eq!(view.reconnects, 0);
        assert_eq!(view.disconnected_at_ms, Some(8));
        assert_eq!(network.view(false, None, now).round_trip_ms, None);
        assert_eq!(network.view(true, None, now + VALID + INTERVAL).round_trip_ms, None);
        network.probe(&calls, now + INTERVAL);
        let Ok(Call::Probe(second)) = inbox.try_recv() else { panic!("应该再次探测") };
        network.connected(true, 12);
        network.receive(&second, now + INTERVAL);
        let next = network.view(true, Some(8), now + INTERVAL);
        assert_eq!(next.round_trip_ms, None);
        assert_eq!(next.reconnects, 1);
        assert_eq!(next.disconnected_at_ms, Some(12));
        assert_eq!(network.view(false, Some(20), now).disconnected_at_ms, Some(20));
    }

    #[test]
    fn probes_leave_room_for_work_and_ignore_late_replies() {
        let now = Instant::now();
        let mut network = Network::default();
        let (calls, mut inbox) = mpsc::channel(2);
        calls.try_send(Call::Look("models".to_owned())).expect("查询入队");
        network.probe(&calls, now);
        assert_eq!(calls.capacity(), 1);
        assert!(matches!(inbox.try_recv(), Ok(Call::Look(_))));
        network.probe(&calls, now);
        let Ok(Call::Probe(token)) = inbox.try_recv() else { panic!("应该补探测") };
        network.receive(&token, now + INTERVAL);
        assert_eq!(network.view(true, None, now + INTERVAL).round_trip_ms, None);
    }
}
