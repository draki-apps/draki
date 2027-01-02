use draki_contract::{draki_actions, draki_model};

#[draki_model]
#[derive(Debug, Clone)]
pub struct State {
    pub range: String,
    pub labels: Vec<String>,
    pub gpui_fps: Vec<f32>,
    pub iced_fps: Vec<f32>,
    pub engine_labels: Vec<String>,
    pub engine_shares: Vec<f32>,
    pub frame_p95: String,
    pub throughput: String,
    pub memory_mb: String,
    pub selected_point: String,
}

impl Default for State {
    fn default() -> Self {
        let mut s = Self {
            range: "7d".to_string(),
            labels: Vec::new(),
            gpui_fps: Vec::new(),
            iced_fps: Vec::new(),
            engine_labels: vec![
                "GPUI".to_string(),
                "Iced".to_string(),
                "GPUI WASM".to_string(),
            ],
            engine_shares: vec![50.0, 30.0, 20.0],
            frame_p95: String::new(),
            throughput: String::new(),
            memory_mb: String::new(),
            selected_point: "Click any data point to inspect".to_string(),
        };
        s.apply_range("7d");
        s
    }
}

impl State {
    fn apply_range(&mut self, range: &str) {
        match range {
            "30d" => {
                self.range = "30d".to_string();
                self.labels = vec!["W1", "W2", "W3", "W4", "W5", "W6"]
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                self.gpui_fps = vec![114.0, 117.0, 118.5, 119.0, 119.4, 120.0];
                self.iced_fps = vec![96.0, 102.0, 105.0, 108.0, 111.0, 113.0];
                self.engine_shares = vec![53.0, 28.0, 19.0];
                self.frame_p95 = "4.8 ms".to_string();
                self.throughput = "119.4 fps".to_string();
                self.memory_mb = "18.2 MB".to_string();
            }
            "90d" => {
                self.range = "90d".to_string();
                self.labels = vec!["M1", "M2", "M3", "M4", "M5", "M6"]
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                self.gpui_fps = vec![104.0, 109.0, 114.0, 117.0, 118.8, 120.0];
                self.iced_fps = vec![88.0, 94.0, 99.0, 104.0, 109.0, 112.0];
                self.engine_shares = vec![56.0, 26.0, 18.0];
                self.frame_p95 = "4.3 ms".to_string();
                self.throughput = "120.0 fps".to_string();
                self.memory_mb = "17.4 MB".to_string();
            }
            _ => {
                self.range = "7d".to_string();
                self.labels = vec!["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                self.gpui_fps = vec![116.0, 118.0, 117.0, 119.5, 120.0, 119.2, 120.0];
                self.iced_fps = vec![101.0, 104.0, 103.0, 107.0, 110.0, 108.0, 111.0];
                self.engine_shares = vec![50.0, 30.0, 20.0];
                self.frame_p95 = "5.1 ms".to_string();
                self.throughput = "118.5 fps".to_string();
                self.memory_mb = "18.9 MB".to_string();
            }
        }
    }
}

#[draki_actions]
impl State {
    pub fn set_range(&mut self, range: String) {
        self.apply_range(&range);
        self.selected_point = format!(
            "Loaded {} window ({} samples)",
            self.range,
            self.labels.len()
        );
    }

    pub fn select_point(&mut self, label: String) {
        self.selected_point = format!("Focused bucket: {label} ({})", self.range);
    }

    pub fn simulate_spike(&mut self) {
        if let Some(last) = self.gpui_fps.last_mut() {
            *last = if *last >= 119.0 { 108.0 } else { 120.0 };
        }
        if let Some(last) = self.iced_fps.last_mut() {
            *last = if *last >= 110.0 { 95.0 } else { 114.0 };
        }
        self.selected_point =
            "Injected live GPU load delta — smooth interpolation active".to_string();
    }
}
