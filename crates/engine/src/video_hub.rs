//! Das jeweils neueste Bild jeder Quelle bzw. jedes Programms (Mac: `Engine/Core/VideoHub.swift`).

use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

#[derive(Clone)]
pub struct Frame {
    pub texture: Arc<wgpu::Texture>,
    /// Erfassungszeit (Host-Sekunden)
    pub time: f64,
    /// Bild horizontal spiegeln (Kamera „gespiegelt“; wird im Compositor angewendet)
    pub mirrored: bool,
    /// fortlaufend; ändert sich mit jedem neuen Bild
    pub sequence: u64,
}

impl Frame {
    pub fn size(&self) -> (u32, u32) {
        let s = self.texture.size();
        (s.width, s.height)
    }
}

#[derive(Default)]
struct Slot {
    frame: Option<Frame>,
    /// geglättete Lieferlatenz (Ankunft − Bildzeit), EMA 0,05, 0–0,5 s
    latency: Option<f64>,
    /// Ankunftszeiten der letzten Bilder (für „liefert laufend“)
    last_arrival: f64,
    interval: f64,
}

/// How waiting for pictures ended (`wait_for_all`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// They came while waiting
    Came,
    /// They were there already: the one waiting is behind
    WereThere,
    /// Not all of them came in time
    TimedOut,
}

#[derive(Default)]
struct Shared {
    slots: Mutex<HashMap<Uuid, Slot>>,
    /// Signalled with every new picture, for those that wait for one (`wait_for`)
    published: Condvar,
}

#[derive(Clone, Default)]
pub struct VideoHubs(Arc<Shared>);

impl VideoHubs {
    pub fn publish(&self, node: Uuid, frame: Frame, arrival: f64) {
        let mut map = self.0.slots.lock();
        let slot = map.entry(node).or_default();
        let lat = (arrival - frame.time).clamp(0.0, 0.5);
        slot.latency = Some(match slot.latency {
            Some(l) => l + (lat - l) * 0.05,
            None => lat,
        });
        if slot.last_arrival > 0.0 {
            let d = arrival - slot.last_arrival;
            slot.interval = if slot.interval == 0.0 { d } else { slot.interval + (d - slot.interval) * 0.1 };
        }
        slot.last_arrival = arrival;
        slot.frame = Some(frame);
        self.0.published.notify_all();
    }

    /// Waits until every node of `awaited` – (node, the number of its picture shown last, step) –
    /// has a picture at least `step` after that number (or has started numbering anew), until
    /// `deadline` in host seconds at the latest.
    pub fn wait_for_all(&self, awaited: &[(Uuid, u64, u64)], deadline: f64) -> Waited {
        let mut map = self.0.slots.lock();
        let mut waited = false;
        loop {
            let all = awaited.iter().all(|(node, after, step)| {
                map.get(node).and_then(|s| s.frame.as_ref()).is_some_and(|f| f.sequence >= after + step || f.sequence < *after)
            });
            if all {
                return if waited { Waited::Came } else { Waited::WereThere };
            }
            let left = deadline - crate::clock::now();
            if left <= 0.0 {
                return Waited::TimedOut;
            }
            waited = true;
            self.0.published.wait_for(&mut map, Duration::from_secs_f64(left));
        }
    }

    pub fn latest(&self, node: Uuid) -> Option<Frame> {
        self.0.slots.lock().get(&node).and_then(|s| s.frame.clone())
    }

    /// Liefert die Quelle laufend (letztes Bild jünger als 2,5 Bildabstände)?
    pub fn is_live(&self, node: Uuid, now: f64) -> bool {
        self.0.slots.lock().get(&node).is_some_and(|s| s.interval > 0.0 && now - s.last_arrival < 2.5 * s.interval.max(1.0 / 60.0))
    }

    pub fn latency(&self, node: Uuid) -> Option<f64> {
        self.0.slots.lock().get(&node).and_then(|s| s.latency)
    }

    /// Die Form (Breite / Höhe) des neuesten Bildes jedes Nodes – Ebenen, die ihre Form behalten,
    /// folgen ihr (ein Fenster wird in der Größe verändert).
    pub fn aspects(&self) -> HashMap<Uuid, f64> {
        self.0
            .slots
            .lock()
            .iter()
            .filter_map(|(id, s)| {
                let (w, h) = s.frame.as_ref()?.size();
                (w > 0 && h > 0).then(|| (*id, w as f64 / h as f64))
            })
            .collect()
    }

    pub fn clear(&self, node: Uuid) {
        self.0.slots.lock().remove(&node);
    }
}
