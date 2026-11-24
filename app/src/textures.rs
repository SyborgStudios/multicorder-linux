//! Bilder der Engine (wgpu-Texturen auf demselben Gerät) als egui-Texturen anmelden – ohne Kopie.

use eframe::egui;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Default)]
pub struct TextureCache {
    /// Zeiger der wgpu-Textur → (Textur am Leben halten, egui-Id, zuletzt benutzt in Frame n)
    map: HashMap<usize, (Arc<wgpu::Texture>, egui::TextureId, u64)>,
    frame: u64,
}

impl TextureCache {
    pub fn begin_frame(&mut self, rs: &egui_wgpu::RenderState) {
        self.frame += 1;
        // Nicht mehr benutzte Texturen (z. B. nach Größenwechsel) freigeben
        let stale: Vec<usize> = self.map.iter().filter(|(_, v)| self.frame - v.2 > 120).map(|(k, _)| *k).collect();
        if !stale.is_empty() {
            let mut r = rs.renderer.write();
            for k in stale {
                if let Some((_, id, _)) = self.map.remove(&k) {
                    r.free_texture(&id);
                }
            }
        }
    }

    pub fn id(&mut self, rs: &egui_wgpu::RenderState, tex: &Arc<wgpu::Texture>) -> egui::TextureId {
        let key = Arc::as_ptr(tex) as usize;
        let frame = self.frame;
        if let Some(e) = self.map.get_mut(&key) {
            e.2 = frame;
            return e.1;
        }
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        let id = rs.renderer.write().register_native_texture(&rs.device, &view, wgpu::FilterMode::Linear);
        self.map.insert(key, (tex.clone(), id, frame));
        id
    }
}
