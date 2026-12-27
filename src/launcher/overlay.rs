use serde_json::{Map, Value};

use super::field::{Setting, choice, toggle};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct OverlaySettings {
    pub enabled: bool,
    pub transparent: bool,
    pub fps: bool,
    pub cpu: bool,
    pub ram: bool,
    pub fps_graph: bool,
    pub frame_graph: bool,
    pub frame_time: bool,
    pub slow_frame: bool,
    pub refresh_rate: bool,
    pub eye_resolution: bool,
    pub gpu: bool,
    pub vram: bool,
    pub gpu_temperature: bool,
    pub logo: bool,
    graph_history: usize,
    visibility: usize,
    position: usize,
    edge: usize,
    size: usize,
    glance_depth: usize,
}

impl Default for OverlaySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            transparent: true,
            fps: true,
            cpu: true,
            ram: true,
            logo: true,
            fps_graph: false,
            frame_graph: false,
            frame_time: false,
            slow_frame: false,
            refresh_rate: false,
            eye_resolution: false,
            gpu: false,
            vram: false,
            gpu_temperature: false,
            graph_history: 1,
            visibility: 0,
            position: 0,
            edge: 0,
            size: 1,
            glance_depth: 1,
        }
    }
}

const OPTIONS: &[Setting<OverlaySettings>] = &[
    toggle("enabled", "enabled", "show the performance panel, on the desktop and in the headset", |s| &mut s.enabled),
    toggle("fps", "fps", "frames shown each second", |s| &mut s.fps),
    toggle("fps_graph", "fps graph", "frame rate over time", |s| &mut s.fps_graph),
    toggle("frame_time", "frame time", "average time to make one frame", |s| &mut s.frame_time),
    toggle("frame_graph", "frame time graph", "frame time over time", |s| &mut s.frame_graph),
    toggle("slow_frame", "p99 frame time", "the slowest one percent of recent frames", |s| &mut s.slow_frame),
    toggle("cpu", "process cpu", "processor use of the runtime", |s| &mut s.cpu),
    toggle("ram", "process ram", "memory use of the runtime", |s| &mut s.ram),
    toggle("gpu", "gpu load", "graphics card load", |s| &mut s.gpu),
    toggle("vram", "gpu vram", "graphics memory in use", |s| &mut s.vram),
    toggle("gpu_temperature", "gpu temperature", "graphics card temperature", |s| &mut s.gpu_temperature),
    toggle("refresh_rate", "refresh rate", "refresh rate of the monitor or headset", |s| &mut s.refresh_rate),
    toggle("eye_resolution", "resolution", "resolution of the window, or of each eye", |s| &mut s.eye_resolution),
    choice("graph_history", "graph history", "how far back the graphs go", |s| &mut s.graph_history, &["10s", "30s", "60s"]),
    choice("visibility", "visibility", "in the headset, show the panel when you look down, or always", |s| &mut s.visibility, &["look down", "always"]),
    choice("glance_depth", "look angle", "in the headset, how far down you look to see the panel", |s| &mut s.glance_depth, &["shallow", "normal", "deep"]),
    choice("position", "position", "which side the panel sits on", |s| &mut s.position, &["left", "center", "right"]),
    choice("edge", "desktop edge", "on the desktop, the edge of the window the panel sits at", |s| &mut s.edge, &["bottom", "top"]),
    choice("size", "size", "size of the panel", |s| &mut s.size, &["small", "medium", "large"]),
    toggle("transparent", "transparent", "see the game through the panel", |s| &mut s.transparent),
    toggle("logo", "quadra logo", "show the quadra logo on the panel", |s| &mut s.logo),
];

impl OverlaySettings {
    pub(super) fn options() -> &'static [Setting<Self>] {
        OPTIONS
    }

    pub(super) fn load(stored: &Value) -> Self {
        let mut settings = Self::default();
        for option in OPTIONS {
            option.load(&mut settings, stored);
        }
        settings
    }

    pub(super) fn save(self) -> Value {
        let mut stored = Map::new();
        for option in OPTIONS {
            option.save(self, &mut stored);
        }
        Value::Object(stored)
    }

    pub fn history_seconds(self) -> u64 {
        [10, 30, 60][self.graph_history]
    }

    pub fn always_visible(self) -> bool {
        self.visibility == 1
    }

    pub fn horizontal_offset(self) -> f32 {
        [-0.24, 0.0, 0.24][self.position]
    }

    pub fn horizontal_fraction(self) -> f32 {
        [0.0, 0.5, 1.0][self.position]
    }

    pub fn at_top(self) -> bool {
        self.edge == 1
    }

    pub fn scale(self) -> f32 {
        [0.8, 1.0, 1.25][self.size]
    }

    pub fn look_angle(self) -> f32 {
        [18.0, 25.0, 35.0][self.glance_depth]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_preferences_keep_their_values_and_new_preferences_get_defaults() {
        let loaded = OverlaySettings::load(&serde_json::json!({"cpu": false, "size": "invalid"}));
        assert!(!loaded.cpu);
        assert!(loaded.ram);
        assert!(!loaded.fps_graph);
        assert_eq!(loaded.scale(), 1.0);
        assert_eq!(loaded.history_seconds(), 30);
        let mut changed = loaded;
        for option in OPTIONS {
            option.change(&mut changed, false);
        }
        assert!(changed == OverlaySettings::load(&changed.save()));
    }
}
