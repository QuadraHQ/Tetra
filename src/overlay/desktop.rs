use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use super::gpu::GpuSensors;
use super::panel::Panel;
use super::telemetry::{FrameInfo, SAMPLE_PERIOD, Sample, Telemetry};
use crate::launcher::OverlaySettings;

const MARGIN: f32 = 16.0;

struct Desktop {
    telemetry: Telemetry,
    sampled: Option<Instant>,
    history: VecDeque<Sample>,
    shown: Option<Shown>,
    revision: u64,
}

#[derive(Clone)]
pub struct Shown {
    pub panel: Arc<Panel>,
    pub settings: OverlaySettings,
    pub revision: u64,
}

static DESKTOP: Mutex<Option<Desktop>> = Mutex::new(None);

pub fn next_frame(screen: (u32, u32), sensors: impl FnOnce() -> Option<GpuSensors>) -> Option<Shown> {
    let mut desktop = DESKTOP.lock().unwrap_or_else(|e| e.into_inner());
    let desktop = desktop.get_or_insert_with(|| Desktop {
        telemetry: Telemetry::new(sensors()),
        sampled: None,
        history: VecDeque::new(),
        shown: None,
        revision: 0,
    });
    let now = Instant::now();
    desktop.telemetry.record_frame(now);
    if desktop.sampled.is_none_or(|sampled| now.duration_since(sampled) >= SAMPLE_PERIOD) {
        let elapsed = desktop.sampled.replace(now).map(|sampled| now.duration_since(sampled));
        let settings = crate::launcher::live().overlay();
        let info = FrameInfo {
            refresh_rate: crate::window::surface().map(|surface| f64::from(surface.refresh_rate())),
            picture_size: screen,
            headset: false,
        };
        let metrics = desktop.telemetry.sample(now, elapsed, settings, info, &mut desktop.history);
        desktop.revision += 1;
        desktop.shown = settings
            .enabled
            .then(|| Panel::render(settings, &metrics, &desktop.history, now))
            .flatten()
            .map(|panel| Shown { panel: Arc::new(panel), settings, revision: desktop.revision });
    }
    desktop.shown.clone()
}

impl Shown {
    pub fn placement(&self, (width, height): (u32, u32), display_scale: f32) -> ([f32; 2], f32) {
        let (panel_width, panel_height) = (self.panel.extent.width as f32, self.panel.extent.height as f32);
        let (width, height) = (width as f32, height as f32);
        let fitting = ((width - 2.0 * MARGIN) / panel_width).min((height - 2.0 * MARGIN) / panel_height);
        let scale = (self.settings.scale() * display_scale.max(1.0)).min(fitting).max(0.1);
        let x = MARGIN + (width - 2.0 * MARGIN - panel_width * scale) * self.settings.horizontal_fraction();
        let y = if self.settings.at_top() { MARGIN } else { height - MARGIN - panel_height * scale };
        ([x.round(), y.round()], scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk;

    #[test]
    fn the_panel_stays_inside_the_window_at_every_size() {
        let panel = Panel { extent: vk::Extent2D { width: 484, height: 84 }, pixels: Vec::new() };
        let shown = Shown { panel: Arc::new(panel), settings: OverlaySettings::default(), revision: 1 };
        for (width, height) in [(1280, 720), (3840, 2160), (400, 300), (200, 90)] {
            for display_scale in [1.0, 2.0] {
                let ([x, y], scale) = shown.placement((width, height), display_scale);
                assert!(x >= 0.0 && y >= 0.0 && scale > 0.0);
                assert!(x + 484.0 * scale <= width as f32 && y + 84.0 * scale <= height as f32);
            }
        }
        assert_eq!(shown.placement((1280, 720), 1.0), ([16.0, 620.0], 1.0));
    }
}
