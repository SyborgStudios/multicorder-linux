//! Projektmodell von Multicorder: Nodes, Kabel, Anordnungen, Szenen, Mischpult.
//! Enthält keinen Medien-Code und lässt sich ohne GStreamer testen. Vorbild ist das Mac-Modell
//! (`App/Sources/Model` der Mac-App).

pub mod canvas;
pub mod captions;
pub mod composition;
pub mod edit;
pub mod i18n;
pub mod kind;
pub mod mix;
pub mod naming;
pub mod normalize;
pub mod project;
pub mod settings;
pub mod smart_cut;
pub mod templates;

pub use composition::{CompositionModel, LayerPlacement, LayoutPreset, LayoutStyle, Rect};
pub use kind::{Media, NodeKind};
pub use mix::{MixChannel, MixModel};
pub use project::{ConnectError, Connection, Node, Project};
pub use uuid::Uuid;
