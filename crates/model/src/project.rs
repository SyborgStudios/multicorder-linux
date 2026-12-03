//! Projekt: Nodes, Kabel und ihre Regeln (Mac: `Model/Project.swift`).

use crate::composition::{CompositionModel, LayoutPreset, LANDSCAPE, PORTRAIT};
use crate::i18n::{all, tr};
use crate::kind::{Media, NodeKind};
use crate::mix::MixModel;
use crate::settings::{NodeSettings, Orientation};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Node {
    pub id: Uuid,
    pub kind: NodeKind,
    pub name: String,
    /// Position auf der Arbeitsfläche (oben links des Nodes)
    pub position: [f64; 2],
    #[serde(default)]
    pub settings: NodeSettings,
    #[serde(default)]
    pub composition: CompositionModel,
    #[serde(default)]
    pub mix: MixModel,
}

impl Node {
    pub fn is_bypassed(&self) -> bool {
        let s = &self.settings;
        match self.kind {
            NodeKind::BackgroundEffect => s.background_effect.bypass,
            NodeKind::MirrorEffect => s.mirror_effect.bypass,
            NodeKind::FilterEffect => s.filter_effect.bypass,
            NodeKind::LogoOverlay => s.logo_overlay.bypass,
            NodeKind::TextOverlay => s.text_overlay.bypass,
            NodeKind::VoiceCleanup => s.voice_cleanup.bypass,
            NodeKind::AudioEffect => s.plugin.bypass,
            _ => false,
        }
    }

    pub fn set_bypassed(&mut self, on: bool) {
        let s = &mut self.settings;
        match self.kind {
            NodeKind::BackgroundEffect => s.background_effect.bypass = on,
            NodeKind::MirrorEffect => s.mirror_effect.bypass = on,
            NodeKind::FilterEffect => s.filter_effect.bypass = on,
            NodeKind::LogoOverlay => s.logo_overlay.bypass = on,
            NodeKind::TextOverlay => s.text_overlay.bypass = on,
            NodeKind::VoiceCleanup => s.voice_cleanup.bypass = on,
            NodeKind::AudioEffect => s.plugin.bypass = on,
            _ => {}
        }
    }

    /// The node's power button is off: an effect lets its input pass, a source captures nothing.
    pub fn is_off(&self) -> bool {
        if self.kind.can_bypass() {
            self.is_bypassed()
        } else {
            self.is_switched_off_source()
        }
    }

    pub fn set_off(&mut self, off: bool) {
        if self.kind.can_bypass() {
            self.set_bypassed(off);
        } else if self.kind.can_switch_off() {
            self.settings.switched_off = off;
        }
    }

    /// A switched-off source: the engine doesn't run it at all.
    pub fn is_switched_off_source(&self) -> bool {
        self.kind.can_switch_off() && self.settings.switched_off
    }

    /// Seconds this source's sound is moved earlier (a negative audio delay, e.g. for a Bluetooth
    /// microphone that lags behind the camera). It is written ahead of real time, so whatever
    /// reads it has to wait that much longer.
    pub fn sound_advance(&self) -> f64 {
        if self.is_switched_off_source() {
            return 0.0;
        }
        let delay_ms = match self.kind {
            NodeKind::Microphone => self.settings.microphone.sync_offset_ms,
            NodeKind::SystemAudio => self.settings.system_audio.sync_offset_ms,
            _ => return 0.0,
        };
        (-delay_ms / 1000.0).max(0.0)
    }

    /// Whether the live panel shows this output's picture mirrored, like the self view in a
    /// meeting (only the preview: what the camera sends stays the right way round).
    pub fn is_preview_mirrored(&self) -> bool {
        self.kind == NodeKind::VirtualCamera && self.settings.virtual_camera.mirror_preview
    }

    /// Bildgröße einer Ausgabe (Pixel).
    pub fn output_size(&self) -> (u32, u32) {
        match self.kind {
            NodeKind::FileRecorder => self.settings.file_recorder.video_size(),
            NodeKind::Stream => self.settings.stream.video_size(),
            NodeKind::Compositing => self.settings.compositing.video_size(),
            // Der Rückweg zum Gast wird mit 720p gesendet
            NodeKind::Guest => (1280, 720),
            _ => (1920, 1080),
        }
    }

    pub fn output_frame_rate(&self) -> u32 {
        match self.kind {
            NodeKind::FileRecorder => self.settings.file_recorder.frame_rate,
            NodeKind::Stream => self.settings.stream.frame_rate,
            NodeKind::Compositing => self.settings.compositing.frame_rate,
            _ => 30,
        }
    }

    pub fn output_aspect(&self) -> f64 {
        let portrait = match self.kind {
            NodeKind::FileRecorder => self.settings.file_recorder.orientation == Orientation::Portrait,
            NodeKind::Stream => self.settings.stream.orientation == Orientation::Portrait,
            NodeKind::Compositing => self.settings.compositing.orientation == Orientation::Portrait,
            _ => false,
        };
        if portrait {
            PORTRAIT
        } else {
            LANDSCAPE
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: Uuid,
    pub from: Uuid,
    pub to: Uuid,
    pub media: Media,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectError {
    SameNode,
    Incompatible,
    Duplicate,
    Cycle,
    Missing,
}

impl ConnectError {
    /// Text für den Hinweis; `Duplicate` zeigt keinen.
    pub fn message(self) -> Option<&'static str> {
        match self {
            ConnectError::SameNode => Some(tr("Ein Node kann nicht mit sich selbst verbunden werden.", "A node can't be connected to itself.")),
            ConnectError::Incompatible => Some(tr("Diese Anschlüsse passen nicht zusammen.", "These ports don't fit together.")),
            ConnectError::Cycle => Some(tr("Das würde eine Schleife ergeben.", "That would create a loop.")),
            ConnectError::Duplicate | ConnectError::Missing => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub name: String,
    pub nodes: Vec<Node>,
    pub connections: Vec<Connection>,
    pub canvas_offset: [f64; 2],
    pub canvas_zoom: f64,
    #[serde(default)]
    pub recording_folder_name: Option<String>,
    /// Schnitt
    #[serde(default)]
    pub edit: crate::edit::EditTimeline,
    /// Protokolle der Takes (Smart Cut): außerhalb des Schnitts gesichert, Rückgängig verliert sie
    /// nie. Die letzten 100.
    #[serde(default)]
    pub take_activity: Vec<crate::smart_cut::TakeActivity>,


    /// Hinweise für die Oberfläche (z. B. „Gast bekommt jetzt …“); nicht gespeichert.
    #[serde(skip)]
    pub notices: Vec<String>,
}

impl Default for Project {
    fn default() -> Self {
        Self::new(untitled_name())
    }
}

pub fn untitled_name() -> String {
    tr("Unbenanntes Projekt", "Untitled Project").to_string()
}

pub fn is_untitled(name: &str) -> bool {
    let n = name.trim();
    n.is_empty() || all("Unbenanntes Projekt", "Untitled Project").contains(&n)
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            nodes: Vec::new(),
            connections: Vec::new(),
            canvas_offset: [0.0, 0.0],
            canvas_zoom: 1.0,
            recording_folder_name: None,
            edit: Default::default(),
            take_activity: Vec::new(),
            notices: Vec::new(),
        }
    }

    // ---------- Zugriff ----------

    pub fn node(&self, id: Uuid) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: Uuid) -> Option<&mut Node> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn kind(&self, id: Uuid) -> Option<NodeKind> {
        self.node(id).map(|n| n.kind)
    }

    pub fn sources(&self) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.kind.is_source()).collect()
    }

    pub fn outputs(&self) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.kind.is_output()).collect()
    }

    /// Eingänge eines Nodes in Kabelreihenfolge.
    pub fn inputs(&self, of: Uuid, media: Media) -> Vec<Uuid> {
        self.connections.iter().filter(|c| c.to == of && c.media == media).map(|c| c.from).collect()
    }

    /// Der Node, von dem ein Bild kommt – durch Effekte dazwischen hindurch.
    pub fn picture_source(&self, id: Uuid) -> Uuid {
        let mut current = id;
        let mut seen = std::collections::HashSet::new();
        while let Some(n) = self.node(current) {
            if !n.kind.is_video_effect() || !seen.insert(current) {
                break;
            }
            let Some(input) = self.inputs(current, Media::Video).first().copied() else { break };
            current = input;
        }
        current
    }

    /// Ob ein Bild zeigt, woran gearbeitet wird – ein Bildschirm, ein Fenster, eine andere
    /// Ausgabe oder ein Compositing – statt einer Person (Kamera, Gast).
    pub fn shows_content(&self, id: Uuid) -> bool {
        let Some(kind) = self.kind(self.picture_source(id)) else { return false };
        kind.has_program() || matches!(kind, NodeKind::Screen | NodeKind::Window | NodeKind::GuestScreen)
    }

    /// The sound that tells whether the person in a picture speaks: a guest's own, or the
    /// microphone linked to a camera (`CameraSettings::voice`). `None`: not known.
    pub fn voice(&self, picture: Uuid) -> Option<Uuid> {
        let source = self.picture_source(picture);
        let node = self.node(source)?;
        match node.kind {
            NodeKind::Guest => Some(source),
            NodeKind::Camera => node.settings.camera.voice.filter(|v| self.kind(*v) == Some(NodeKind::Microphone)),
            _ => None,
        }
    }

    /// What a camera's voice can be: the project's microphones.
    pub fn voice_candidates(&self) -> Vec<&Node> {
        self.nodes.iter().filter(|n| n.kind == NodeKind::Microphone).collect()
    }

    /// Nodes upstream of `id` (all media), nearest first.
    pub fn upstream_nodes(&self, id: Uuid) -> Vec<Uuid> {
        let mut result = Vec::new();
        let mut queue = std::collections::VecDeque::from([id]);
        let mut visited = std::collections::HashSet::from([id]);
        while let Some(current) = queue.pop_front() {
            for c in self.connections.iter().filter(|c| c.to == current) {
                if visited.insert(c.from) {
                    result.push(c.from);
                    queue.push_back(c.from);
                }
            }
        }
        result
    }

    /// Sources whose sound an audio input carries (itself, or what feeds the effects in between).
    pub fn sound_origins(&self, id: Uuid) -> std::collections::HashSet<Uuid> {
        std::iter::once(id)
            .chain(self.upstream_nodes(id))
            .filter(|origin| self.kind(*origin).is_some_and(|k| k.is_source() && k.produces(Media::Audio)))
            .collect()
    }

    /// Switched-off sources whose picture or sound would reach `id` – directly or through effects
    /// and other programs. (What goes back to a guest doesn't come out of the guest again.)
    pub fn switched_off_sources_feeding(&self, id: Uuid) -> Vec<&Node> {
        let mut seen = std::collections::HashSet::from([id]);
        let mut queue = vec![id];
        let mut result = Vec::new();
        while let Some(next) = queue.pop() {
            for input in self.inputs(next, Media::Video).into_iter().chain(self.inputs(next, Media::Audio)) {
                if !seen.insert(input) {
                    continue;
                }
                let Some(node) = self.node(input) else { continue };
                if node.is_switched_off_source() {
                    result.push(node);
                } else if node.kind != NodeKind::Guest {
                    queue.push(input);
                }
            }
        }
        result
    }

    /// The names of the switched-off sources a recording started now would be missing: those
    /// that feed a file output or stream that has something connected.
    pub fn switched_off_in_recording(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for output in self.nodes.iter().filter(|n| matches!(n.kind, NodeKind::FileRecorder | NodeKind::Stream)) {
            for node in self.switched_off_sources_feeding(output.id) {
                if !names.contains(&node.name) {
                    names.push(node.name.clone());
                }
            }
        }
        names
    }

    /// Ziele eines Nodes.
    pub fn targets(&self, of: Uuid, media: Media) -> Vec<Uuid> {
        self.connections.iter().filter(|c| c.from == of && c.media == media).map(|c| c.to).collect()
    }

    pub fn connection(&self, id: Uuid) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == id)
    }

    pub fn unique_name(&self, base: &str) -> String {
        if !self.nodes.iter().any(|n| n.name == base) {
            return base.to_string();
        }
        (2..).map(|i| format!("{base} {i}")).find(|c| !self.nodes.iter().any(|n| &n.name == c)).unwrap()
    }

    // ---------- Nodes ----------

    pub fn add_node(&mut self, kind: NodeKind, name: Option<&str>, position: [f64; 2]) -> Uuid {
        let name = self.unique_name(name.unwrap_or(kind.default_name()));
        let mut node = Node {
            id: Uuid::new_v4(),
            kind,
            name,
            position,
            settings: NodeSettings::default(),
            composition: CompositionModel::default(),
            mix: MixModel::default(),
        };
        if kind == NodeKind::TextOverlay {
            node.settings.text_overlay.title = tr("Dein Name", "Your Name").into();
            node.settings.text_overlay.subtitle = tr("Funktion oder Thema", "Title or topic").into();
        }
        node.composition.aspect = node.output_aspect();
        let id = node.id;
        self.nodes.push(node);
        id
    }

    /// Seitenverhältnis einer Ausgabe nach Änderung der Ausrichtung übernehmen.
    pub fn sync_composition_aspect(&mut self, id: Uuid) {
        if let Some(n) = self.node_mut(id) {
            let aspect = n.output_aspect();
            n.composition.set_aspect(aspect);
        }
    }

    // ---------- Kabel ----------

    /// Ist `to` von `from` aus erreichbar? Geht nicht durch Gäste hindurch.
    fn reachable(&self, from: Uuid, to: Uuid) -> bool {
        let mut stack = vec![from];
        let mut seen = vec![from];
        while let Some(n) = stack.pop() {
            if n == to {
                return true;
            }
            if n != from && self.kind(n) == Some(NodeKind::Guest) {
                continue;
            }
            for c in self.connections.iter().filter(|c| c.from == n) {
                if !seen.contains(&c.to) {
                    seen.push(c.to);
                    stack.push(c.to);
                }
            }
        }
        false
    }

    pub fn validate_connection(&self, from: Uuid, to: Uuid, media: Media) -> Result<(), ConnectError> {
        if from == to {
            return Err(ConnectError::SameNode);
        }
        let (Some(fk), Some(tk)) = (self.kind(from), self.kind(to)) else { return Err(ConnectError::Missing) };
        if !fk.produces(media) || !tk.accepts(media) {
            return Err(ConnectError::Incompatible);
        }
        if self.connections.iter().any(|c| c.from == from && c.to == to && c.media == media) {
            return Err(ConnectError::Duplicate);
        }
        if fk.passes_inputs_through() && tk.passes_inputs_through() && self.reachable(to, from) {
            return Err(ConnectError::Cycle);
        }
        Ok(())
    }

    pub fn connect(&mut self, from: Uuid, to: Uuid, media: Media) -> Result<Uuid, ConnectError> {
        self.validate_connection(from, to, media)?;
        let tk = self.kind(to).unwrap();
        let fk = self.kind(from).unwrap();
        if media == Media::Video && tk.single_video_input() {
            self.connections.retain(|c| !(c.to == to && c.media == Media::Video));
        }
        // Gast-Übernahme: ein direkt gestecktes Bild ersetzt die Bilder von Ausgaben und Compositings.
        if media == Media::Video && tk == NodeKind::Guest && !fk.has_program() {
            let before = self.connections.len();
            let outputs: Vec<Uuid> = self.nodes.iter().filter(|n| n.kind.has_program()).map(|n| n.id).collect();
            self.connections.retain(|c| !(c.to == to && c.media == Media::Video && outputs.contains(&c.from)));
            if self.connections.len() != before {
                self.notices.push(
                    tr(
                        "Der Gast sieht jetzt dieses Bild statt der Ausgabe.",
                        "The guest now sees this picture instead of the output.",
                    )
                    .into(),
                );
            }
        }
        let id = Uuid::new_v4();
        self.connections.push(Connection { id, from, to, media });
        self.refresh_inputs(to);
        Ok(id)
    }

    /// Wie `connect`, plus automatische Rückleitung zum Gast (Mac: `AppModel.connect`): ein Gast,
    /// der in eine Ausgabe oder ein Compositing geht, bekommt es zurück – sein Bild und seinen Mix
    /// ohne den Gast –, sofern noch nichts zu ihm zurückgeht (je Bild und Ton).
    pub fn connect_from_ui(&mut self, from: Uuid, to: Uuid, media: Media) -> Result<Uuid, ConnectError> {
        let id = self.connect(from, to, media)?;
        if self.kind(from) == Some(NodeKind::Guest) && self.kind(to).is_some_and(|k| k.has_program()) {
            for m in [Media::Video, Media::Audio] {
                if self.inputs(from, m).is_empty() {
                    let _ = self.connect(to, from, m);
                }
            }
        }
        Ok(id)
    }

    /// The output or compositing a picture goes into directly, if any.
    pub fn program_showing(&self, id: Uuid) -> Option<&Node> {
        self.nodes.iter().find(|n| n.kind.has_program() && self.inputs(n.id, Media::Video).contains(&id))
    }

    /// "Bring into the Picture": a compositing node gets what the guest sees and hears – the same
    /// pictures and sound – plus the guest's own picture and sound, to arrange and cut by who
    /// speaks. What goes back to the guest stays as it is.
    pub fn bring_into_picture(&mut self, guest: Uuid, position: [f64; 2]) -> Option<Uuid> {
        let node = self.node(guest).filter(|n| n.kind == NodeKind::Guest)?;
        let name = tr("Gespräch mit {}", "Conversation with {}").replace("{}", &node.name);
        let background = node.composition.background;
        let pictures = self.inputs(guest, Media::Video);
        let sounds = self.inputs(guest, Media::Audio);
        let id = self.add_node(NodeKind::Compositing, Some(&name), position);
        self.node_mut(id)?.composition.background = background;
        for from in pictures.iter().chain([&guest]) {
            let _ = self.connect(*from, id, Media::Video);
        }
        for from in sounds.iter().chain([&guest]) {
            let _ = self.connect(*from, id, Media::Audio);
        }
        // What is being worked on big, the people small – or side by side.
        let content = pictures.iter().copied().find(|p| self.shows_content(*p));
        let (preset, primary) = match (content, pictures.len()) {
            (Some(content), _) => (LayoutPreset::Presenter, Some(content)),
            (None, 0) => (LayoutPreset::Single, None),
            (None, 1) => (LayoutPreset::SideBySide, Some(pictures[0])),
            (None, _) => (LayoutPreset::Grid, Some(pictures[0])),
        };
        self.node_mut(id)?.composition.apply(preset, primary, false);
        Some(id)
    }

    /// The sound that goes back to a guest: their sound inputs – an output or compositing as the
    /// channels of its mixer, with its faders – without the guest's own voice. Nothing to set:
    /// it follows the mixers it is made from.
    pub fn guest_return_mix(&self, guest: Uuid) -> MixModel {
        let mut mix = MixModel::default();
        let mut add = |channel: crate::mix::MixChannel| {
            if channel.source_id != guest && mix.channel(channel.source_id).is_none() {
                mix.channels.push(channel);
            }
        };
        for input in self.inputs(guest, Media::Audio) {
            match self.node(input).filter(|n| n.kind.has_program()) {
                Some(program) => {
                    for source in self.inputs(input, Media::Audio) {
                        let channel = program.mix.channel(source).cloned().unwrap_or_else(|| crate::mix::MixChannel::new(source));
                        let audible = program.mix.is_audible(&channel);
                        add(crate::mix::MixChannel { is_muted: !audible, is_soloed: false, ..channel });
                    }
                }
                None => add(crate::mix::MixChannel::new(input)),
            }
        }
        mix
    }

    pub fn disconnect(&mut self, id: Uuid) {
        if let Some(i) = self.connections.iter().position(|c| c.id == id) {
            let c = self.connections.remove(i);
            self.refresh_inputs(c.to);
        }
    }

    pub fn disconnect_all(&mut self, node: Uuid) {
        let targets: Vec<Uuid> = self.connections.iter().filter(|c| c.from == node || c.to == node).map(|c| c.to).collect();
        self.connections.retain(|c| c.from != node && c.to != node);
        for t in targets {
            self.refresh_inputs(t);
        }
    }

    /// Quellen-Ende umstecken: das Kabel behält seine id, Ebene und Kanal wandern mit.
    pub fn reconnect_source(&mut self, conn: Uuid, new_from: Uuid) -> Result<(), ConnectError> {
        let Some(c) = self.connection(conn).cloned() else { return Err(ConnectError::Missing) };
        if c.from == new_from {
            return Ok(());
        }
        // Prüfen ohne das alte Kabel.
        let saved = self.connections.clone();
        self.connections.retain(|x| x.id != conn);
        let check = self.validate_connection(new_from, c.to, c.media);
        self.connections = saved;
        check?;
        if let Some(x) = self.connections.iter_mut().find(|x| x.id == conn) {
            x.from = new_from;
        }
        if let Some(target) = self.node_mut(c.to) {
            match c.media {
                Media::Video => target.composition.replace_source(c.from, new_from),
                Media::Audio => target.mix.replace_source(c.from, new_from),
            }
        }
        self.refresh_inputs(c.to);
        Ok(())
    }

    /// Ziel-Ende umstecken: trennen und neu verbinden.
    pub fn reconnect_target(&mut self, conn: Uuid, new_to: Uuid) -> Result<(), ConnectError> {
        let Some(c) = self.connection(conn).cloned() else { return Err(ConnectError::Missing) };
        if c.to == new_to {
            return Ok(());
        }
        let saved = self.connections.clone();
        self.connections.retain(|x| x.id != conn);
        if let Err(e) = self.validate_connection(c.from, new_to, c.media) {
            self.connections = saved;
            return Err(e);
        }
        self.refresh_inputs(c.to);
        self.connect(c.from, new_to, c.media).map(|_| ())
    }

    /// Effekt hinter eine Quelle setzen; er übernimmt deren Plätze in allen Zielen.
    pub fn insert(&mut self, effect: Uuid, after: Uuid, media: Media) {
        let outgoing: Vec<Uuid> = self.connections.iter().filter(|c| c.from == after && c.media == media).map(|c| c.id).collect();
        for cid in outgoing {
            let Some(c) = self.connection(cid).cloned() else { continue };
            if c.to == effect {
                continue;
            }
            if let Some(x) = self.connections.iter_mut().find(|x| x.id == cid) {
                x.from = effect;
            }
            if let Some(t) = self.node_mut(c.to) {
                match media {
                    Media::Video => t.composition.replace_source(after, effect),
                    Media::Audio => t.mix.replace_source(after, effect),
                }
            }
            self.refresh_inputs(c.to);
        }
        let _ = self.connect(after, effect, media);
    }

    /// Effekt mit Abstand rechts neben die Quelle setzen (Mac: `insertEffect`).
    pub fn insert_new_effect(&mut self, kind: NodeKind, after: Uuid, media: Media) -> Option<Uuid> {
        let source = self.node(after)?.clone();
        let gap = 70.0;
        let width = crate::canvas::NODE_WIDTH;
        let x = source.position[0] + width + gap;
        // Nodes rechts davon rücken, damit Platz bleibt.
        for n in self.nodes.iter_mut() {
            if n.id != after && n.position[0] > source.position[0] && n.position[0] < x + width + gap {
                n.position[0] += width + gap;
            }
        }
        let id = self.add_node(kind, None, [x, source.position[1]]);
        self.insert(id, after, media);
        Some(id)
    }

    pub fn remove_node(&mut self, id: Uuid) {
        let Some(kind) = self.kind(id) else { return };
        if kind.can_bypass() {
            self.bridge(id);
        }
        let targets: Vec<Uuid> = self.connections.iter().filter(|c| c.from == id).map(|c| c.to).collect();
        self.connections.retain(|c| c.from != id && c.to != id);
        self.nodes.retain(|n| n.id != id);
        for t in targets {
            self.refresh_inputs(t);
        }
    }

    /// Effekt überbrücken: was hineinging, geht direkt zu seinen Zielen (Mac: `bridge`).
    fn bridge(&mut self, effect: Uuid) {
        let kind = self.kind(effect).unwrap();
        for &media in kind.accepted_media() {
            if !kind.produces(media) {
                continue;
            }
            let inputs = self.inputs(effect, media);
            let Some(&first) = inputs.first() else { continue };
            let outgoing: Vec<Connection> = self.connections.iter().filter(|c| c.from == effect && c.media == media).cloned().collect();
            for c in outgoing {
                if self.connections.iter().any(|x| x.from == first && x.to == c.to && x.media == media) {
                    self.connections.retain(|x| x.id != c.id);
                } else {
                    if let Some(x) = self.connections.iter_mut().find(|x| x.id == c.id) {
                        x.from = first;
                    }
                    if let Some(t) = self.node_mut(c.to) {
                        match media {
                            Media::Video => t.composition.replace_source(effect, first),
                            Media::Audio => t.mix.replace_source(effect, first),
                        }
                    }
                }
                for &other in &inputs[1..] {
                    if self.validate_connection(other, c.to, media).is_ok() {
                        self.connections.push(Connection { id: Uuid::new_v4(), from: other, to: c.to, media });
                    }
                }
                self.refresh_inputs(c.to);
            }
        }
    }

    /// Anordnung und Mischpult eines Ziels an seine Eingänge anpassen (Mac: `refreshInputs`).
    pub fn refresh_inputs(&mut self, target: Uuid) {
        let Some(kind) = self.kind(target) else { return };
        let video = self.inputs(target, Media::Video);
        let audio = self.inputs(target, Media::Audio);
        let first_screen = video.iter().copied().find(|v| self.kind(*v) == Some(NodeKind::Screen));
        // Fenster und geteilte Bildschirme haben eine eigene Form: ganz zeigen, in ihrer Form,
        // statt sie auf den Platz zuzuschneiden.
        let fitting: Vec<Uuid> = video.iter().copied().filter(|v| matches!(self.kind(*v), Some(NodeKind::Window | NodeKind::GuestScreen))).collect();
        let Some(node) = self.node_mut(target) else { return };
        if kind.arranges_video() {
            let before = node.composition.layers.len();
            node.composition.sync_sources_fitting(&video, &fitting);
            // (not with Smart Cut on: it arranges by itself, and `apply` – "chosen by hand" – would switch it off)
            if before == 1 && node.composition.layers.len() == 2 && node.composition.preset == Some(LayoutPreset::Single) && node.composition.automation.is_none() {
                let primary = first_screen.or(video.first().copied());
                node.composition.apply(LayoutPreset::PictureInPicture, primary, true);
            }
        }
        if kind.has_program() {
            node.mix.sync_sources(&audio);
        }
    }

    /// Anzahl Ausgaben, Compositings und Prozessoren auf dem längsten Weg davor (für den Latenzausgleich).
    pub fn chain_depth(&self, id: Uuid) -> usize {
        // `known`: what is found already – without it every way into a node is walked again, and
        // nodes feeding each other in pairs double the ways with every pair.
        fn depth(p: &Project, id: Uuid, seen: &mut Vec<Uuid>, known: &mut std::collections::HashMap<Uuid, usize>) -> usize {
            if let Some(found) = known.get(&id) {
                return *found;
            }
            if seen.contains(&id) {
                return 0;
            }
            seen.push(id);
            let mut best = 0;
            for c in p.connections.iter().filter(|c| c.to == id) {
                let Some(k) = p.kind(c.from) else { continue };
                if k == NodeKind::Guest {
                    continue;
                }
                let own = usize::from(k.has_program() || k.is_processor());
                best = best.max(own + depth(p, c.from, seen, known));
            }
            seen.pop();
            known.insert(id, best);
            best
        }
        depth(self, id, &mut Vec::new(), &mut std::collections::HashMap::new())
    }

    /// Name einer getrennten Tonspur: ein Effekt mit genau einem Eingang heißt wie das, was er bearbeitet.
    pub fn audio_track_name(&self, id: Uuid) -> String {
        let mut current = id;
        for _ in 0..32 {
            let Some(n) = self.node(current) else { break };
            if !n.kind.is_audio_effect() {
                return n.name.clone();
            }
            let inputs = self.inputs(current, Media::Audio);
            if inputs.len() != 1 {
                return n.name.clone();
            }
            current = inputs[0];
        }
        self.node(id).map(|n| n.name.clone()).unwrap_or_default()
    }

    // ---------- Speichern und Laden ----------

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("Projekt ist serialisierbar")
    }

    /// Verlustarm laden: unlesbare Nodes überspringen, Kabel zu fehlenden Nodes weglassen.
    pub fn from_json(json: &str) -> Result<Project, serde_json::Error> {
        let v: serde_json::Value = serde_json::from_str(json)?;
        let mut p = Project::new(v.get("name").and_then(|n| n.as_str()).unwrap_or_default().to_string());
        if let Some(nodes) = v.get("nodes").and_then(|n| n.as_array()) {
            for n in nodes {
                if let Ok(node) = serde_json::from_value::<Node>(n.clone()) {
                    p.nodes.push(node);
                }
            }
        }
        if let Some(conns) = v.get("connections").and_then(|c| c.as_array()) {
            for c in conns {
                if let Ok(c) = serde_json::from_value::<Connection>(c.clone()) {
                    if p.node(c.from).is_some() && p.node(c.to).is_some() {
                        p.connections.push(c);
                    }
                }
            }
        }
        if let Some(o) = v.get("canvasOffset").and_then(|o| serde_json::from_value::<[f64; 2]>(o.clone()).ok()) {
            p.canvas_offset = o;
        }
        p.canvas_zoom = v.get("canvasZoom").and_then(|z| z.as_f64()).unwrap_or(1.0).clamp(0.3, 2.0);
        // The name of a folder inside the recordings folder. A file from somewhere else must not
        // lead out of it with an absolute path or "../..": it is a folder name, or nothing.
        p.recording_folder_name = v.get("recordingFolderName").and_then(|r| r.as_str()).map(crate::naming::sanitize).filter(|name| !name.is_empty());
        p.edit = v.get("edit").and_then(|e| serde_json::from_value(e.clone()).ok()).unwrap_or_default();
        // Protokolle einzeln: ein unlesbares kostet nur sich selbst
        if let Some(logs) = v.get("takeActivity").and_then(|l| l.as_array()) {
            p.take_activity = logs.iter().filter_map(|l| serde_json::from_value(l.clone()).ok()).collect();
        }
        let ids: Vec<Uuid> = p.nodes.iter().map(|n| n.id).collect();
        for id in ids {
            let aspect = p.node(id).unwrap().output_aspect();
            p.node_mut(id).unwrap().composition.aspect = aspect;
            p.refresh_inputs(id);
        }
        Ok(p)
    }
}
