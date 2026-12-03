use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Thinking,
    Code,
    Tool,
    Prose,
}

#[derive(Debug, Clone)]
pub struct GravRipple {
    pub radius: f32,
    pub speed: f32,
    pub intensity: f32,
    pub is_error: bool,
}

#[derive(Debug, Clone)]
pub struct InfallFragment {
    pub text: String,
    pub is_file: bool,
    pub r: f32,
    pub angle: f32,
    pub v_angle: f32,
    pub infall_rate: f32,
    pub plane_tilt: f32,
}

pub struct VisualizerEngine {
    pub time_sec: f64,
    pub disk_phase: f64,
    pub energy: f32,
    pub flare: f32,
    pub thinking_heat: f32,
    pub tok_per_sec: f32,
    pub peak_tok_per_sec: f32,
    pub spectral_slow: [f32; 4],
    pub velocity_scope: VecDeque<f32>,
    pub ripples: Vec<GravRipple>,
    pub infall_fragments: Vec<InfallFragment>,
    recent_tokens: VecDeque<(f64, f32)>,
    spawn_slot: usize,
}

impl Default for VisualizerEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl VisualizerEngine {
    pub fn new() -> Self {
        let mut velocity_scope = VecDeque::with_capacity(64);
        for _ in 0..64 {
            velocity_scope.push_back(0.0);
        }
        Self {
            time_sec: 0.0,
            disk_phase: 0.0,
            energy: 0.14,
            flare: 0.0,
            thinking_heat: 0.0,
            tok_per_sec: 0.0,
            peak_tok_per_sec: 0.0,
            spectral_slow: [0.0; 4],
            velocity_scope,
            ripples: Vec::with_capacity(8),
            infall_fragments: Vec::with_capacity(24),
            recent_tokens: VecDeque::with_capacity(256),
            spawn_slot: 0,
        }
    }

    pub fn reset(&mut self) {
        self.energy = 0.14;
        self.flare = 0.0;
        self.thinking_heat = 0.0;
        self.tok_per_sec = 0.0;
        self.peak_tok_per_sec = 0.0;
        self.spectral_slow = [0.0; 4];
        self.ripples.clear();
        self.infall_fragments.clear();
        self.recent_tokens.clear();
    }

    pub fn push_chunk(&mut self, text: &str, kind: StreamKind) {
        let approx_tok = (text.chars().count() as f32 / 4.0).max(0.5);
        self.recent_tokens.push_back((self.time_sec, approx_tok));

        let band = match kind {
            StreamKind::Thinking => {
                self.thinking_heat = (self.thinking_heat + 0.24).min(1.0);
                0
            }
            StreamKind::Code => 1,
            StreamKind::Tool => 2,
            StreamKind::Prose => 3,
        };
        self.spectral_slow[band] = (self.spectral_slow[band] + approx_tok * 0.06).min(2.0);
        self.energy = (self.energy + 0.04).min(1.0);

        if kind == StreamKind::Thinking
            && self.infall_fragments.len() < 20
            && let Some(word) = text.split_whitespace().find(|w| w.len() >= 4)
        {
            self.spawn_infall(word, false);
        }
    }

    pub fn push_tool_event(&mut self, target: Option<&str>, is_error: bool) {
        self.flare = (self.flare + 0.45).min(1.0);
        self.thinking_heat = (self.thinking_heat + 0.30).min(1.0);
        self.spawn_ripple(if is_error { 1.0 } else { 0.75 }, is_error);
        if let Some(t) = target {
            self.spawn_infall(t, true);
        }
    }

    pub fn spawn_ripple(&mut self, intensity: f32, is_error: bool) {
        if self.ripples.len() >= 8 {
            self.ripples.remove(0);
        }
        self.ripples.push(GravRipple {
            radius: 1.05,
            speed: 0.75 + intensity * 0.45,
            intensity: intensity.clamp(0.35, 1.0),
            is_error,
        });
    }

    fn spawn_infall(&mut self, raw: &str, is_file: bool) {
        if self.infall_fragments.len() >= 24 {
            return;
        }
        let base = raw.rsplit('/').next().unwrap_or(raw);
        let clean: String = base
            .trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '.' && c != '-')
            .chars()
            .filter(|c| c.is_ascii_graphic())
            .take(12)
            .collect();
        if clean.len() < 3 {
            return;
        }
        let slot = self.spawn_slot;
        self.spawn_slot = self.spawn_slot.wrapping_add(1);
        let frac = ((slot as f32) * 0.618_034).fract() - 0.5;
        let angle = if slot.is_multiple_of(2) {
            std::f32::consts::PI + frac * 1.6
        } else {
            frac * 1.6
        };
        self.infall_fragments.push(InfallFragment {
            text: clean,
            is_file,
            r: 2.5 + fastrand::f32() * 1.0,
            angle: angle.rem_euclid(std::f32::consts::TAU),
            v_angle: 0.25 + fastrand::f32() * 0.15,
            infall_rate: 0.50 + fastrand::f32() * 0.20,
            plane_tilt: 0.48 + fastrand::f32() * 0.20,
        });
    }

    pub fn tick(&mut self, dt_raw: f32) {
        let dt = dt_raw.clamp(0.001, 0.08);
        self.time_sec += dt as f64;

        let cutoff = self.time_sec - 1.0;
        while let Some(&(t, _)) = self.recent_tokens.front() {
            if t < cutoff {
                self.recent_tokens.pop_front();
            } else {
                break;
            }
        }
        let raw_tps: f32 = self.recent_tokens.iter().map(|(_, tok)| *tok).sum();
        let alpha = 1.0 - (-dt * 7.5).exp();
        self.tok_per_sec = self.tok_per_sec * (1.0 - alpha) + raw_tps * alpha;
        if self.tok_per_sec > self.peak_tok_per_sec {
            self.peak_tok_per_sec = self.tok_per_sec;
        }

        self.velocity_scope.push_back(self.tok_per_sec);
        while self.velocity_scope.len() > 64 {
            self.velocity_scope.pop_front();
        }

        for s in &mut self.spectral_slow {
            *s *= (-dt * 0.22).exp();
        }

        let norm_vel = (self.tok_per_sec / 120.0).clamp(0.0, 1.0);
        let breath = 0.13 + 0.02 * (self.time_sec as f32 * 1.2).sin();
        let target_energy = (breath + norm_vel * 0.85).clamp(0.12, 1.0);
        let spring = 1.0 - (-dt * 3.5).exp();
        self.energy += (target_energy - self.energy) * spring;
        self.flare = (self.flare - dt * 1.1).max(0.0);
        self.thinking_heat *= (-dt * 0.6).exp();

        let omega = 0.28 + (self.energy as f64) * 0.34;
        self.disk_phase += omega * (dt as f64);

        for r in &mut self.ripples {
            r.radius += r.speed * dt;
            r.intensity = (r.intensity - dt * 0.55).max(0.0);
        }
        self.ripples
            .retain(|r| r.radius < 3.5 && r.intensity > 0.03);

        let pull = 0.75 + self.energy * 0.65 + self.thinking_heat * 0.85;
        let orb_mult = 0.7 + self.energy * 0.5;
        self.infall_fragments.retain_mut(|frag| {
            let r_clamped = frag.r.max(0.85);
            frag.r -= (frag.infall_rate + 0.55 / (r_clamped * r_clamped)) * pull * dt;
            frag.angle = (frag.angle + (frag.v_angle + 0.65 / r_clamped.powf(1.2)) * orb_mult * dt)
                .rem_euclid(std::f32::consts::TAU);
            frag.r > 1.02
        });
    }

    /// True while physics/ripples/velocity are actively settling; false allows the UI loop to sleep at 0% CPU.
    pub fn needs_animation(&self) -> bool {
        self.tok_per_sec > 0.4
            || !self.ripples.is_empty()
            || !self.infall_fragments.is_empty()
            || self.flare > 0.02
            || self.thinking_heat > 0.04
            || self.energy > 0.17
    }

    pub fn spectral_shares(&self) -> [f32; 4] {
        let sum: f32 = self.spectral_slow.iter().sum();
        if sum <= 0.0001 {
            [0.25, 0.35, 0.15, 0.25]
        } else {
            [
                self.spectral_slow[0] / sum,
                self.spectral_slow[1] / sum,
                self.spectral_slow[2] / sum,
                self.spectral_slow[3] / sum,
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_settles_to_idle_when_no_events_arrive() {
        let mut eng = VisualizerEngine::new();
        eng.push_chunk("fn test() {}", StreamKind::Code);
        assert!(eng.needs_animation());
        for _ in 0..200 {
            eng.tick(0.05);
        }
        assert!(!eng.needs_animation());
    }
}
