//! Node-Geometrie und „Neu anordnen“ (Mac: `UI/Canvas/NodeGeometry.swift`, `CanvasLayout.swift`).

use crate::kind::{Media, NodeKind};
use crate::project::Project;
use std::collections::HashMap;
use uuid::Uuid;

pub const NODE_WIDTH: f64 = 232.0;
pub const HEADER: f64 = 40.0;
pub const VIDEO_ROW: f64 = 136.0;
pub const AUDIO_ROW: f64 = 40.0;
pub const FOOTER: f64 = 30.0;
pub const BOTTOM_PADDING: f64 = 8.0;
pub const PORT: f64 = 14.0;

/// Zeilen eines Nodes in Anzeigereihenfolge.
pub fn rows(kind: NodeKind) -> Vec<Media> {
    if kind.arranges_video() {
        return vec![Media::Video, Media::Audio];
    }
    let mut r: Vec<Media> = Vec::new();
    for m in kind.produced_media().iter().chain(kind.accepted_media()) {
        if !r.contains(m) {
            r.push(*m);
        }
    }
    r.sort();
    r
}

pub fn has_footer(kind: NodeKind) -> bool {
    kind.has_program() || (kind.is_processor() && kind != NodeKind::VoiceCleanup) || kind == NodeKind::Guest
}

pub fn row_height(media: Media) -> f64 {
    match media {
        Media::Video => VIDEO_ROW,
        Media::Audio => AUDIO_ROW,
    }
}

pub fn node_height(kind: NodeKind) -> f64 {
    HEADER + rows(kind).iter().map(|m| row_height(*m)).sum::<f64>() + if has_footer(kind) { FOOTER } else { 0.0 } + BOTTOM_PADDING
}

/// y der Port-Mitte relativ zur Oberkante des Nodes.
pub fn port_y(kind: NodeKind, media: Media) -> Option<f64> {
    let mut y = HEADER;
    for m in rows(kind) {
        let h = row_height(m);
        if m == media {
            return Some(y + h / 2.0);
        }
        y += h;
    }
    None
}

/// The nearest place at or below `near` where a node of `kind` overlaps no other node (with a
/// little room around each).
pub fn free_spot(project: &Project, near: [f64; 2], kind: NodeKind) -> [f64; 2] {
    let (width, height) = (NODE_WIDTH, node_height(kind));
    let mut spot = near;
    while let Some(blocking) = project.nodes.iter().find(|n| {
        let (x, y) = (n.position[0] - 12.0, n.position[1] - 12.0);
        let (w, h) = (NODE_WIDTH + 24.0, node_height(n.kind) + 24.0);
        x < spot[0] + width && spot[0] < x + w && y < spot[1] + height && spot[1] < y + h
    }) {
        spot[1] = blocking.position[1] + node_height(blocking.kind) + 24.0;
    }
    spot
}

/// Neue Positionen für alle Nodes (Mac: `CanvasLayout.rearranged`). Ändert nichts am Projekt.
pub fn rearranged(project: &Project) -> HashMap<Uuid, [f64; 2]> {
    const COLUMN_GAP: f64 = 100.0;
    const ROW_GAP: f64 = 32.0;
    let nodes = &project.nodes;
    if nodes.is_empty() {
        return HashMap::new();
    }
    let kind = |id: Uuid| project.kind(id).unwrap();
    // 1. Kanten (Rückleitungen Ausgabe oder Compositing → Gast zählen nicht)
    let edges: Vec<(Uuid, Uuid, Media)> = project
        .connections
        .iter()
        .filter(|c| !(kind(c.from).has_program() && kind(c.to) == NodeKind::Guest))
        .map(|c| (c.from, c.to, c.media))
        .collect();

    // 2. Spalten
    let mut col: HashMap<Uuid, i64> = nodes.iter().map(|n| (n.id, if n.kind.is_source() { 0 } else { 1 })).collect();
    let relax = |col: &mut HashMap<Uuid, i64>| {
        for _ in 0..nodes.len() {
            let mut changed = false;
            for (f, t, _) in &edges {
                let need = col[f] + 1;
                if col[t] < need {
                    col.insert(*t, need);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    };
    relax(&mut col);
    let first_output = nodes.iter().filter(|n| !n.kind.is_output()).map(|n| col[&n.id]).max().unwrap_or(-1) + 1;
    for n in nodes.iter().filter(|n| n.kind.is_output()) {
        let c = col[&n.id].max(first_output);
        col.insert(n.id, c);
    }
    relax(&mut col);

    // 3. Reihenfolge je Spalte
    let last = *col.values().max().unwrap();
    let mut columns: Vec<Vec<Uuid>> = vec![Vec::new(); (last + 1) as usize];
    let mut sorted: Vec<&crate::project::Node> = nodes.iter().collect();
    sorted.sort_by(|a, b| {
        (a.position[1], a.position[0]).partial_cmp(&(b.position[1], b.position[0])).unwrap_or(std::cmp::Ordering::Equal)
    });
    for n in sorted {
        columns[col[&n.id] as usize].push(n.id);
    }
    let mut rank: HashMap<Uuid, f64> = HashMap::new();
    let set_ranks = |c: &Vec<Uuid>, rank: &mut HashMap<Uuid, f64>| {
        let len = c.len() as f64;
        for (i, id) in c.iter().enumerate() {
            rank.insert(*id, (i as f64 + 0.5) / len);
        }
    };
    for c in &columns {
        set_ranks(c, &mut rank);
    }
    let reorder = |c: &mut Vec<Uuid>, by_inputs: bool, rank: &mut HashMap<Uuid, f64>| {
        let keyed: Vec<(f64, usize, Uuid)> = c
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let neighbours: Vec<f64> = edges
                    .iter()
                    .filter_map(|(f, t, _)| {
                        if by_inputs && t == id {
                            Some(rank[f])
                        } else if !by_inputs && f == id {
                            Some(rank[t])
                        } else {
                            None
                        }
                    })
                    .collect();
                let key = if neighbours.is_empty() { rank[id] } else { neighbours.iter().sum::<f64>() / neighbours.len() as f64 };
                (key, i, *id)
            })
            .collect();
        let mut keyed = keyed;
        keyed.sort_by(|a, b| (a.0, a.1).partial_cmp(&(b.0, b.1)).unwrap_or(std::cmp::Ordering::Equal));
        *c = keyed.into_iter().map(|k| k.2).collect();
        set_ranks(c, rank);
    };
    if last > 0 {
        for _ in 0..2 {
            for ci in 1..=last as usize {
                reorder(&mut columns[ci], true, &mut rank);
            }
            for ci in (0..last as usize).rev() {
                reorder(&mut columns[ci], false, &mut rank);
            }
        }
        for ci in 1..=last as usize {
            reorder(&mut columns[ci], true, &mut rank);
        }
    }

    // 4. Höhen
    let mut top: HashMap<Uuid, f64> = HashMap::new();
    for (ci, c) in columns.iter().enumerate() {
        let mut bottom = f64::NEG_INFINITY;
        let mut offsets: Vec<f64> = Vec::new();
        for id in c {
            let k = kind(*id);
            let desired = if ci == 0 {
                None
            } else {
                let wishes: Vec<f64> = edges
                    .iter()
                    .filter(|(_, t, _)| t == id)
                    .filter_map(|(f, _, m)| {
                        let ft = top.get(f)?;
                        Some(ft + port_y(kind(*f), *m)? - port_y(k, *m)?)
                    })
                    .collect();
                (!wishes.is_empty()).then(|| wishes.iter().sum::<f64>() / wishes.len() as f64)
            };
            let floor = if bottom.is_finite() { bottom + ROW_GAP } else { f64::NEG_INFINITY };
            let y = desired.unwrap_or(if bottom.is_finite() { bottom + ROW_GAP } else { 0.0 }).max(floor);
            if let Some(d) = desired {
                offsets.push(d - y);
            }
            bottom = y + node_height(k);
            top.insert(*id, y);
        }
        if !offsets.is_empty() {
            let lift = offsets.iter().sum::<f64>() / offsets.len() as f64;
            for id in c {
                *top.get_mut(id).unwrap() += lift;
            }
        }
    }

    // 5. Positionen
    let min_x = nodes.iter().map(|n| n.position[0]).fold(f64::INFINITY, f64::min);
    let min_y = nodes.iter().map(|n| n.position[1]).fold(f64::INFINITY, f64::min);
    let min_top = top.values().copied().fold(f64::INFINITY, f64::min);
    nodes
        .iter()
        .map(|n| {
            let x = min_x + col[&n.id] as f64 * (NODE_WIDTH + COLUMN_GAP);
            let y = min_y + top[&n.id] - min_top;
            (n.id, [x.round(), y.round()])
        })
        .collect()
}

/// Ansicht einpassen: (Versatz, Zoom) für eine Fläche der Größe `view` (Mac: Rand 60, Zoom 0,3–1,5).
pub fn fit(project: &Project, view: [f64; 2]) -> Option<([f64; 2], f64)> {
    if project.nodes.is_empty() {
        return None;
    }
    let min_x = project.nodes.iter().map(|n| n.position[0]).fold(f64::INFINITY, f64::min);
    let min_y = project.nodes.iter().map(|n| n.position[1]).fold(f64::INFINITY, f64::min);
    let max_x = project.nodes.iter().map(|n| n.position[0] + NODE_WIDTH).fold(f64::NEG_INFINITY, f64::max);
    let max_y = project.nodes.iter().map(|n| n.position[1] + node_height(n.kind)).fold(f64::NEG_INFINITY, f64::max);
    let (bw, bh) = (max_x - min_x, max_y - min_y);
    let zoom = ((view[0] - 120.0) / bw).min((view[1] - 120.0) / bh).clamp(0.3, 1.5);
    let offset = [view[0] / 2.0 - (min_x + bw / 2.0) * zoom, view[1] / 2.0 - (min_y + bh / 2.0) * zoom];
    Some((offset, zoom))
}
