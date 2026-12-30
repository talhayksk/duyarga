//! Bounded in-memory event queue (architecture §6.6, §7): capacity 50 000
//! events; when full the oldest event is dropped and `lost_events` grows.
//! Capture threads push; the writer loop drains FIFO in batches.

use duyarga_contract::d_event::DEvent;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Default memory queue capacity (architecture §6.6: "Bellek kuyruğu sınırlı
/// (50 000 olay)").
pub const DEFAULT_QUEUE_CAPACITY: usize = 50_000;

struct QueueInner {
    ring: VecDeque<DEvent>,
    lost: u32,
}

pub struct EventQueue {
    capacity: usize,
    inner: Mutex<QueueInner>,
}

impl EventQueue {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            inner: Mutex::new(QueueInner {
                ring: VecDeque::new(),
                lost: 0,
            }),
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Pushes one event; returns `true` when the push evicted the oldest event
    /// (the lost counter grows by one).
    pub fn push(&self, event: DEvent) -> bool {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let mut evicted = false;
        while inner.ring.len() >= self.capacity {
            inner.ring.pop_front();
            inner.lost = inner.lost.saturating_add(1);
            evicted = true;
        }
        inner.ring.push_back(event);
        evicted
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).ring.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of events dropped because the queue was full (saturating u32).
    pub fn lost_events(&self) -> u32 {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).lost
    }

    /// Restores the persisted lost counter (service restart) or resets it.
    pub fn set_lost_events(&self, value: u32) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).lost = value;
    }

    /// Drains at most `max` events in FIFO order.
    pub fn drain_batch(&self, max: usize) -> Vec<DEvent> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let take = inner.ring.len().min(max);
        inner.ring.drain(..take).collect()
    }

    /// Drains every queued event in FIFO order.
    pub fn drain_all(&self) -> Vec<DEvent> {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.ring.drain(..).collect()
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use duyarga_contract::d_event::{
        DApp, DBytesQuality, DCaptureBackend, DContentVisibility, DDest, DDirection, DEvent,
        DHostSource, DProtocol,
    };

    /// Minimal deterministic event used across d_agent unit tests.
    pub fn event(uuid: &str) -> DEvent {
        DEvent {
            event_uuid: uuid.to_string(),
            ts_utc: "2026-12-29T10:00:00.000Z".to_string(),
            app: DApp {
                name: "chrome.exe".to_string(),
                path: None,
                signer: None,
                bundle_id: None,
            },
            pid: Some(1000),
            dest: DDest {
                host: Some("example.com".to_string()),
                host_source: DHostSource::Dns,
                sni: None,
                ip: Some("203.0.113.10".to_string()),
                port: Some(443),
                protocol: DProtocol::Tcp,
            },
            direction: DDirection::Outbound,
            bytes_out: 512,
            bytes_quality: DBytesQuality::Approximate,
            capture_backend: DCaptureBackend::WinEtwKernelNetwork,
            content_visibility: DContentVisibility::NotVisible,
            agent_version: "0.1.0".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::event;
    use super::*;

    #[test]
    fn capacity_fifty_thousand_holds_every_event_without_loss() {
        let queue = EventQueue::new(DEFAULT_QUEUE_CAPACITY);
        for i in 0..DEFAULT_QUEUE_CAPACITY {
            assert!(!queue.push(event(&format!("e-{i}"))));
        }
        assert_eq!(queue.len(), 50_000);
        assert_eq!(queue.lost_events(), 0);
        let first = queue.drain_batch(3);
        assert_eq!(first.len(), 3);
        assert_eq!(first[0].event_uuid, "e-0");
        assert_eq!(first[2].event_uuid, "e-2");
        let rest = queue.drain_all();
        assert_eq!(rest.len(), 49_997);
        assert_eq!(rest.last().unwrap().event_uuid, "e-49999");
        assert!(queue.is_empty());
    }

    #[test]
    fn overflow_drops_the_oldest_event_and_counts_it() {
        let queue = EventQueue::new(3);
        assert!(!queue.push(event("e1")));
        assert!(!queue.push(event("e2")));
        assert!(!queue.push(event("e3")));
        assert!(queue.push(event("e4")));
        assert!(queue.push(event("e5")));
        assert_eq!(queue.len(), 3, "capacity never grows");
        assert_eq!(queue.lost_events(), 2);
        let kept: Vec<String> = queue.drain_all().into_iter().map(|e| e.event_uuid).collect();
        assert_eq!(kept, vec!["e3", "e4", "e5"], "oldest dropped, newest kept");
    }

    #[test]
    fn lost_counter_is_saturating_and_restorable() {
        let queue = EventQueue::new(1);
        queue.set_lost_events(u32::MAX - 1);
        assert!(!queue.push(event("a")));
        assert!(queue.push(event("b")));
        assert!(queue.push(event("c")));
        assert_eq!(queue.lost_events(), u32::MAX, "lost counter saturates");
        queue.set_lost_events(0);
        assert_eq!(queue.lost_events(), 0);
    }

    #[test]
    fn drain_batch_respects_max_and_keeps_order() {
        let queue = EventQueue::new(10);
        for i in 0..5 {
            queue.push(event(&format!("e{i}")));
        }
        let batch = queue.drain_batch(2);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].event_uuid, "e0");
        assert_eq!(batch[1].event_uuid, "e1");
        assert_eq!(queue.len(), 3);
        assert_eq!(queue.drain_batch(0).len(), 0);
    }
}
