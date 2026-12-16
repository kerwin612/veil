//! Official `busy-coder` Veil plugin built on `veil-sdk`.
//!
//! Renders an animated 52×24 GPU pixel-art programmer/hacker workstation onto
//! `custom/busy-coder/frame` (8 FPS) with 6 reactive states:
//! - `Coding` — furiously hammering mechanical keyboard, scrolling matrix code
//! - `Turbo` — triggered automatically when real AI Agents are `Running` on `std/agents`
//! - `Pacing` — jumps off chair, paces and hops around thinking with floating `?` / lightbulb
//! - `Coffee` — sips steaming pixel coffee mug to recharge energy
//! - `Alert` — triggered automatically via `bus.subscribe` when any Agent needs attention or fails
//! - `Celebrate` — happy double-jump + pixel confetti on task completion or user clicks (`ui_action`)

use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use veil_sdk::veil_protocol::AgentStatus;
use veil_sdk::{PixelGrid, PluginEvent, VeilPluginClient};

const STAGE_W: usize = 52;
const STAGE_H: usize = 24;
const NS: &str = "busy-coder";

const BUSY_COMMANDS: &[&str] = &[
    "> cargo build --release --no-sleep",
    "> fixing race condition in prod_mutex.rs...",
    "> git push --force-with-lease origin main",
    "> optimizing O(n!) -> O(1) via caffeine",
    "> grepping 42,180 kernel stack frames...",
    "> hot-patching zero-copy ring buffer",
    "> verifying quantum-safe handshake...",
    "> refactoring legacy_v0_final_REAL.rs",
    "> running 2,048 fuzz targets on 16 cores",
    "> calibrating neural weights (99.4%)",
    "> auditing firewall rules · 0 leaks",
    "> compiling shader_pipeline_v4.wgsl",
];

const TERMINAL_LINES: &[&str] = &[
    "[OK]   linked veil_kernel_rt.o (0.42ms)",
    "[INFO] worker-pool: 16 threads saturated @ 98%",
    "[PERF] L1 cache hit ratio: 99.7% (+4.2%)",
    "[SCAN] static analyzer: 0 warnings, 0 UB",
    "[SYNC] replicating vector shards -> cluster-03",
    "[GPU]  wgpu compute pass dispatched (128x128)",
    "[NET]  zero-copy pipe latency: 0.11ms p99",
    "[CAFE] espresso pressure nominal (9.2 bar)",
    "[GIT]  rebased 14 commits cleanly onto main",
    "[TEST] property fuzzing 100k cases... PASS",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CoderState {
    Coding,
    Turbo,
    Pacing,
    Coffee,
    Alert,
    Celebrate,
}

impl CoderState {
    fn mood_label(self) -> &'static str {
        match self {
            Self::Coding => "DEEP CODING",
            Self::Turbo => "TURBO MODE",
            Self::Pacing => "PACING & THINKING",
            Self::Coffee => "COFFEE REFILL",
            Self::Alert => "AGENT NEEDS YOU!",
            Self::Celebrate => "SHIPPED!",
        }
    }
}

struct BusSummary {
    running_agents: usize,
    attention_agents: usize,
    done_agents: usize,
}

struct Simulation {
    tick: u64,
    state: CoderState,
    state_ticks: u64,
    manual_override_ticks: u64,
    coffee: f32,
    wpm: u32,
    /// Horizontal position of the coder during pacing/jumping (`4.0..=22.0`).
    pos_x: f32,
    vel_x: f32,
    facing_left: bool,
    jump_phase: f32,
    cmd_idx: usize,
    terminal_offset: usize,
    spark_burst_ticks: u64,
    prev_done_agents: usize,
    bus: BusSummary,
}

impl Simulation {
    fn new() -> Self {
        Self {
            tick: 0,
            state: CoderState::Coding,
            state_ticks: 0,
            manual_override_ticks: 0,
            coffee: 88.0,
            wpm: 138,
            pos_x: 16.0,
            vel_x: -0.65,
            facing_left: true,
            jump_phase: 0.0,
            cmd_idx: 0,
            terminal_offset: 0,
            spark_burst_ticks: 0,
            prev_done_agents: 0,
            bus: BusSummary {
                running_agents: 0,
                attention_agents: 0,
                done_agents: 0,
            },
        }
    }

    fn apply_bus_summary(&mut self, summary: BusSummary) {
        let newly_done = summary.done_agents > self.prev_done_agents;
        self.prev_done_agents = summary.done_agents;
        self.bus = summary;

        if self.bus.attention_agents > 0 {
            self.set_state(CoderState::Alert);
            self.manual_override_ticks = 0;
        } else if newly_done {
            self.set_state(CoderState::Celebrate);
            self.spark_burst_ticks = 28;
            self.manual_override_ticks = 28;
        } else if self.state == CoderState::Alert && self.bus.attention_agents == 0 {
            self.set_state(if self.bus.running_agents > 0 {
                CoderState::Turbo
            } else {
                CoderState::Coding
            });
        }
    }

    fn handle_ui_action(&mut self, action: &str) {
        match action {
            "pet" => {
                self.set_state(CoderState::Celebrate);
                self.spark_burst_ticks = 24;
                self.manual_override_ticks = 24;
                self.cmd_idx = (self.cmd_idx + 1) % BUSY_COMMANDS.len();
            }
            "coffee" => {
                self.coffee = 100.0;
                self.set_state(CoderState::Coffee);
                self.manual_override_ticks = 32;
            }
            "next_mode" => {
                let next = match self.state {
                    CoderState::Coding => CoderState::Pacing,
                    CoderState::Pacing => CoderState::Coffee,
                    CoderState::Coffee => CoderState::Turbo,
                    CoderState::Turbo => CoderState::Celebrate,
                    CoderState::Celebrate | CoderState::Alert => CoderState::Coding,
                };
                self.set_state(next);
                self.manual_override_ticks = 48;
                self.cmd_idx = (self.cmd_idx + 1) % BUSY_COMMANDS.len();
            }
            _ => {}
        }
    }

    fn set_state(&mut self, next: CoderState) {
        if self.state != next {
            self.state = next;
            self.state_ticks = 0;
            self.jump_phase = 0.0;
        }
    }

    fn step(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        self.state_ticks += 1;
        if self.spark_burst_ticks > 0 {
            self.spark_burst_ticks -= 1;
        }
        if self.manual_override_ticks > 0 {
            self.manual_override_ticks -= 1;
        }

        // Slowly rotate fake-busy command & terminal lines.
        if self.tick % 26 == 0 {
            self.cmd_idx = (self.cmd_idx + 1) % BUSY_COMMANDS.len();
        }
        let term_period = if self.state == CoderState::Turbo {
            6
        } else {
            11
        };
        if self.tick % term_period == 0 {
            self.terminal_offset = (self.terminal_offset + 1) % TERMINAL_LINES.len();
        }

        // Autonomous state machine when not manually overridden or in Alert.
        if self.bus.attention_agents > 0 {
            self.set_state(CoderState::Alert);
        } else if self.manual_override_ticks == 0 {
            match self.state {
                CoderState::Coding => {
                    self.coffee = (self.coffee - 0.14).max(12.0);
                    if self.bus.running_agents > 0 && self.state_ticks > 16 {
                        self.set_state(CoderState::Turbo);
                    } else if self.coffee < 26.0 {
                        self.set_state(CoderState::Coffee);
                    } else if self.state_ticks > 56 {
                        self.set_state(CoderState::Pacing);
                    }
                }
                CoderState::Turbo => {
                    self.coffee = (self.coffee - 0.22).max(12.0);
                    if self.coffee < 24.0 {
                        self.set_state(CoderState::Coffee);
                    } else if (self.bus.running_agents == 0 && self.state_ticks > 48)
                        || self.state_ticks > 72
                    {
                        self.set_state(CoderState::Pacing);
                    }
                }
                CoderState::Pacing => {
                    self.coffee = (self.coffee - 0.08).max(12.0);
                    if self.state_ticks > 44 {
                        self.set_state(if self.bus.running_agents > 0 {
                            CoderState::Turbo
                        } else {
                            CoderState::Coding
                        });
                    }
                }
                CoderState::Coffee => {
                    self.coffee = (self.coffee + 2.4).min(100.0);
                    if self.coffee >= 99.0 && self.state_ticks > 24 {
                        self.set_state(if self.bus.running_agents > 0 {
                            CoderState::Turbo
                        } else {
                            CoderState::Coding
                        });
                    }
                }
                CoderState::Celebrate => {
                    if self.state_ticks > 24 {
                        self.set_state(if self.bus.running_agents > 0 {
                            CoderState::Turbo
                        } else {
                            CoderState::Coding
                        });
                    }
                }
                CoderState::Alert => {}
            }
        }

        // Update coder pacing / jump physics.
        match self.state {
            CoderState::Pacing => {
                self.pos_x += self.vel_x;
                if self.pos_x <= 5.0 {
                    self.pos_x = 5.0;
                    self.vel_x = 0.72;
                    self.facing_left = false;
                } else if self.pos_x >= 18.0 {
                    self.pos_x = 18.0;
                    self.vel_x = -0.72;
                    self.facing_left = true;
                }
                self.jump_phase = (self.jump_phase + 0.48) % std::f32::consts::TAU;
            }
            CoderState::Alert | CoderState::Celebrate => {
                self.pos_x = 13.0;
                self.facing_left = false;
                self.jump_phase = (self.jump_phase + 0.72) % std::f32::consts::TAU;
            }
            CoderState::Coding | CoderState::Turbo | CoderState::Coffee => {
                self.jump_phase = 0.0;
            }
        }

        // Update synthetic WPM indicator.
        let jitter = ((self.tick * 13) % 19) as u32;
        self.wpm = match self.state {
            CoderState::Turbo => 176 + jitter,
            CoderState::Coding => 128 + jitter,
            CoderState::Pacing => 0,
            CoderState::Coffee => 12,
            CoderState::Alert => 0,
            CoderState::Celebrate => 200 + jitter,
        };
    }

    fn render_frame(&self) -> veil_sdk::veil_protocol::PixelFrame {
        let mut g = PixelGrid::new(STAGE_W, STAGE_H);

        // 1. Subtle studio wall & floor
        g.fill_rect(0, 21, STAGE_W as i32, 3, 'f');
        g.hline(0, 20, STAGE_W as i32, 'n');

        // 2. Night window (top-left) with crescent moon & twinkling stars
        g.fill_rect(3, 2, 13, 9, 'n');
        g.fill_rect(4, 3, 11, 7, 'z');
        // Crescent moon
        g.set(12, 4, 'y');
        g.set(13, 4, 'y');
        g.set(13, 5, 'y');
        g.set(12, 6, 'y');
        g.set(13, 6, 'y');
        // Twinkling stars
        let star1 = if (self.tick / 7) % 2 == 0 { 'e' } else { 't' };
        let star2 = if (self.tick / 5) % 2 == 0 { 'c' } else { 't' };
        g.set(6, 4, star1);
        g.set(9, 6, star2);
        g.set(5, 8, 't');
        g.set(11, 8, star1);
        // Window muntins
        g.hline(4, 6, 11, 'w');

        // 3. Cozy wall shelf / neon sign on upper right
        let led_col = match (self.tick / 4) % 3 {
            0 => 'c',
            1 => 'p',
            _ => 'g',
        };
        g.hline(28, 3, 18, 'n');
        g.hline(29, 2, 16, led_col);

        // 4. Dual Monitors on the desk (right side)
        let alert_flash = self.state == CoderState::Alert && (self.tick / 2) % 2 == 0;
        // Left vertical monitor (logs)
        g.fill_rect(26, 6, 8, 9, 's');
        g.fill_rect(27, 7, 6, 7, if alert_flash { 'r' } else { 'm' });
        g.fill_rect(29, 15, 2, 1, 's');
        // Right main wide monitor (code)
        g.fill_rect(35, 7, 14, 8, 's');
        g.fill_rect(36, 8, 12, 6, if alert_flash { 'r' } else { 'm' });
        g.fill_rect(41, 15, 2, 1, 's');

        // Scrolling code pixels on both monitors
        let scroll = if self.state == CoderState::Turbo {
            self.tick * 2
        } else {
            self.tick
        };
        if !alert_flash {
            for row in 0..6 {
                let phase = (scroll as usize + row * 3) % 5;
                let col = match (row + phase) % 4 {
                    0 => 'g',
                    1 => 'c',
                    2 => 'p',
                    _ => 'y',
                };
                let len = 2 + ((row * 2 + phase) % 4) as i32;
                g.hline(27, 7 + row as i32, len.min(5), col);
            }
            for row in 0..5 {
                let phase = (scroll as usize + row * 2) % 6;
                let indent = (phase % 3) as i32;
                let len = 4 + ((row * 3 + phase) % 6) as i32;
                let col = match (row + (scroll as usize / 3)) % 4 {
                    0 => 'g',
                    1 => 'c',
                    2 => 'y',
                    _ => 'g',
                };
                g.hline(37 + indent, 8 + row as i32, len.min(10 - indent), col);
            }
        } else {
            // Red exclamation on main screen
            g.fill_rect(41, 9, 2, 2, 'e');
            g.fill_rect(41, 12, 2, 1, 'e');
        }

        // 5. Desk, RGB backlight, mechanical keyboard & steaming coffee mug
        g.fill_rect(25, 16, 25, 2, 'd');
        g.hline(26, 18, 23, led_col);
        g.fill_rect(26, 18, 2, 4, 'k');
        g.fill_rect(47, 18, 2, 4, 'k');

        // Mechanical keyboard
        g.hline(34, 15, 7, 's');
        g.set(35 + ((self.tick % 5) as i32), 15, led_col);

        // Steaming coffee mug (on desk unless coder is holding it)
        let mug_on_desk = self.state != CoderState::Coffee;
        if mug_on_desk {
            g.fill_rect(45, 13, 3, 3, 'o');
            g.set(48, 14, 'o');
            // Animated steam
            let sx = 46 + ((self.tick / 2) % 2) as i32;
            g.set(sx, 11, 't');
            g.set(46 + (((self.tick / 2) + 1) % 2) as i32, 10, 'e');
        }

        // 6. Ergonomic chair at desk
        g.fill_rect(27, 15, 2, 5, 'k');
        g.fill_rect(27, 19, 6, 1, 'k');
        g.fill_rect(29, 20, 2, 2, 's');

        // 7. Draw our animated Pixel Hacker / Coder character!
        match self.state {
            CoderState::Coding | CoderState::Turbo => {
                let fast = self.state == CoderState::Turbo;
                let frame = if fast {
                    self.tick % 2
                } else {
                    (self.tick / 2) % 2
                };
                let sprite = if frame == 0 {
                    CODER_TYPING_A
                } else {
                    CODER_TYPING_B
                };
                g.draw_sprite(28, 10, sprite, false);

                // Keyboard sparks!
                if fast || self.tick % 3 == 0 {
                    let sp_y = 13 - ((self.tick % 3) as i32);
                    g.set(35 + ((self.tick * 3) % 5) as i32, sp_y, 'y');
                    if fast {
                        g.set(34 + ((self.tick * 5) % 6) as i32, sp_y - 1, 'c');
                    }
                }
                // Turbo lightning indicator above head
                if fast {
                    let ly = if self.tick % 2 == 0 { 6 } else { 7 };
                    g.set(31, ly, 'y');
                    g.set(30, ly + 1, 'y');
                    g.set(31, ly + 1, 'y');
                    g.set(30, ly + 2, 'y');
                }
            }
            CoderState::Coffee => {
                let sip = (self.tick / 4) % 2 == 0;
                let sprite = if sip { CODER_COFFEE_A } else { CODER_COFFEE_B };
                g.draw_sprite(28, 10, sprite, false);
                // Rising warm steam from cup
                let sy = 9 - ((self.tick / 2) % 3) as i32;
                g.set(35, sy, 'e');
                g.set(36, sy - 1, 't');
            }
            CoderState::Pacing => {
                let hop = (self.jump_phase.sin().abs() * 3.2).round() as i32;
                let walk_frame = (self.tick / 2) % 2 == 0;
                let sprite = if hop >= 2 {
                    CODER_JUMP
                } else if walk_frame {
                    CODER_WALK_A
                } else {
                    CODER_WALK_B
                };
                let cx = self.pos_x.round() as i32;
                let cy = 12 - hop;
                // Ground shadow shrinks when jumping
                let shadow_w = if hop >= 2 { 4 } else { 6 };
                g.hline(cx + 1, 21, shadow_w, 'z');
                g.draw_sprite(cx, cy, sprite, self.facing_left);

                // Floating thinking lightbulb / `?`
                let icon_y = cy - 4 + ((self.tick / 3) % 2) as i32;
                if (self.tick / 12) % 2 == 0 {
                    // Lightbulb!
                    g.fill_rect(cx + 3, icon_y, 2, 2, 'y');
                    g.set(cx + 3, icon_y + 2, 't');
                } else {
                    // Cyan `?`
                    g.set(cx + 3, icon_y, 'c');
                    g.set(cx + 4, icon_y, 'c');
                    g.set(cx + 4, icon_y + 1, 'c');
                    g.set(cx + 3, icon_y + 2, 'c');
                }
            }
            CoderState::Alert => {
                let hop = (self.jump_phase.sin().abs() * 4.5).round() as i32;
                let cx = self.pos_x.round() as i32;
                let cy = 12 - hop;
                g.hline(cx + 1, 21, 5, 'z');
                g.draw_sprite(cx, cy, CODER_JUMP, false);
                // Flashing red `!` above head
                if self.tick % 4 != 0 {
                    g.fill_rect(cx + 3, cy - 5, 2, 3, 'r');
                    g.fill_rect(cx + 3, cy - 1, 2, 1, 'r');
                }
            }
            CoderState::Celebrate => {
                let hop = (self.jump_phase.sin().abs() * 5.0).round() as i32;
                let cx = self.pos_x.round() as i32;
                let cy = 12 - hop;
                g.hline(cx + 1, 21, 4, 'z');
                g.draw_sprite(cx, cy, CODER_JUMP, false);
                // Colorful pixel confetti!
                let colors = ['g', 'c', 'y', 'r', 'p'];
                for i in 0..9 {
                    let px = (6 + ((i * 5 + self.tick as i32 * 2) % 38)).clamp(1, 50);
                    let py = (2 + ((i * 3 + self.tick as i32) % 16)).clamp(1, 19);
                    g.set(px, py, colors[(i as usize) % colors.len()]);
                }
            }
        }

        // Extra celebratory sparkles after click
        if self.spark_burst_ticks > 0 {
            let t = self.tick as i32;
            g.set(10 + (t * 3) % 28, 4 + (t % 7), 'y');
            g.set(14 + (t * 5) % 26, 5 + ((t * 2) % 6), 'c');
        }

        g.into_frame(Some("#070B14"), build_palette())
    }

    fn terminal_block(&self) -> String {
        let mut lines = Vec::with_capacity(5);
        for i in 0..5 {
            let idx = (self.terminal_offset + i) % TERMINAL_LINES.len();
            lines.push(TERMINAL_LINES[idx]);
        }
        lines.join("\n")
    }

    fn stats_line(&self) -> String {
        format!(
            "{} WPM · Coffee {:.0}% · {} active agent(s)",
            self.wpm, self.coffee, self.bus.running_agents
        )
    }
}

// ---- Crisp 8×10 Pixel Sprites for our Hooded Hacker/Coder ----
// b/l = blue hoodie, h = face/hands, c = glowing cyan visor/glasses, k = pants, e = white highlight, o = mug

const CODER_TYPING_A: &[&str] = &[
    "..bbbb..", ".bllllb.", ".bhhccb.", ".bhhhhb.", "..bbbb..", ".bllllbb", ".bllllhh", "..bllb..",
    "..k..k..", "..k..k..",
];

const CODER_TYPING_B: &[&str] = &[
    "..bbbb..", ".bllllb.", ".bhhccb.", ".bhhhhb.", "..bbbb..", ".bllllhh", ".bllllbb", "..bllb..",
    "..k..k..", "..k..k..",
];

const CODER_COFFEE_A: &[&str] = &[
    "..bbbb..", ".bllllb.", ".bhhccb.", ".bhhhhb.", "..bbbb..", ".bllllbo", ".bllllho", "..bllb..",
    "..k..k..", "..k..k..",
];

const CODER_COFFEE_B: &[&str] = &[
    "..bbbb..", ".bllllb.", ".bhhccb.", ".bhhhho.", "..bbbbho", ".bllllb.", ".bllllb.", "..bllb..",
    "..k..k..", "..k..k..",
];

const CODER_WALK_A: &[&str] = &[
    "..bbbb..", ".bllllb.", ".bchhcb.", ".bhhhhb.", "..bbbb..", ".hbllbh.", "..bllb..", "..k..k..",
    ".k....k.", ".k....k.",
];

const CODER_WALK_B: &[&str] = &[
    "..bbbb..", ".bllllb.", ".bchhcb.", ".bhhhhb.", "..bbbb..", "..bllb..", ".hbllbh.", "...kk...",
    "..k..k..", "..k..k..",
];

const CODER_JUMP: &[&str] = &[
    "h.bbbb.h", ".bllllb.", ".bchhcb.", ".bhhhhb.", "..bbbb..", "..bllb..", "..bllb..", ".k....k.",
    ".k....k.", "........",
];

fn build_palette() -> BTreeMap<String, String> {
    let entries = [
        ("w", "#111827"),
        ("n", "#1E293B"),
        ("f", "#141D2E"),
        ("s", "#64748B"),
        ("m", "#0B1324"),
        ("d", "#293548"),
        ("k", "#334155"),
        ("g", "#34D399"),
        ("c", "#38BDF8"),
        ("b", "#3B82F6"),
        ("l", "#60A5FA"),
        ("p", "#A78BFA"),
        ("y", "#FBBF24"),
        ("r", "#F87171"),
        ("o", "#FB923C"),
        ("h", "#FDE68A"),
        ("e", "#F1F5F9"),
        ("t", "#94A3B8"),
        ("z", "#020617"),
    ];
    entries
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn fetch_bus_summary(client: &VeilPluginClient) -> Option<BusSummary> {
    let snap = client.get_snapshot(Duration::from_millis(250)).ok()?;
    let running_agents = snap
        .agents
        .iter()
        .filter(|a| a.status == AgentStatus::Running)
        .count();
    let attention_agents = snap
        .agents
        .iter()
        .filter(|a| a.status.needs_attention())
        .count();
    let done_agents = snap
        .agents
        .iter()
        .filter(|a| a.status == AgentStatus::Done)
        .count();
    Some(BusSummary {
        running_agents,
        attention_agents,
        done_agents,
    })
}

fn main() {
    let Ok(client) = VeilPluginClient::connect(NS) else {
        return;
    };

    let mut sim = Simulation::new();
    let mut snapshot_dirty = true;
    let mut ui_visible = true;
    let mut last_snapshot_fetch = Instant::now() - Duration::from_secs(5);
    let mut last_status_fetch = Instant::now() - Duration::from_secs(5);
    let mut last_mood = String::new();
    let mut last_cmd = String::new();
    let mut last_stats = String::new();
    let mut last_term = String::new();

    loop {
        // 1. Drain incoming Veil host events (`SnapshotChanged`, `UiAction`, `Shutdown`).
        while let Some(ev) = client.try_recv_event() {
            match ev {
                PluginEvent::SnapshotChanged { .. } => {
                    snapshot_dirty = true;
                    last_status_fetch = Instant::now() - Duration::from_secs(5);
                }
                PluginEvent::UiAction { action, .. } => {
                    sim.handle_ui_action(&action);
                }
                PluginEvent::LockRequested { .. } => {
                    // Instantly look super busy when lock screen engages!
                    ui_visible = true;
                    sim.set_state(CoderState::Turbo);
                    sim.manual_override_ticks = 40;
                }
                PluginEvent::Shutdown => return,
                PluginEvent::Welcome { .. } => {}
            }
        }

        // Check whether any non-blacked-out Veil UI window is currently visible (<= 0.5 Hz,
        // or immediately upon `SnapshotChanged`). When hidden in tray or during pure-black
        // `soft_blackout`, pause 8 FPS pixel publishing to keep background idle CPU near zero.
        if last_status_fetch.elapsed() >= Duration::from_secs(2) {
            last_status_fetch = Instant::now();
            if let Ok(status) = client.get_status(Duration::from_millis(300)) {
                ui_visible = status.ui_visible;
            }
        }

        if !ui_visible {
            if let Some(ev) = client.recv_event_timeout(Duration::from_secs(1)) {
                match ev {
                    PluginEvent::Shutdown => return,
                    PluginEvent::SnapshotChanged { .. } => {
                        snapshot_dirty = true;
                        last_status_fetch = Instant::now() - Duration::from_secs(5);
                    }
                    PluginEvent::UiAction { action, .. } => {
                        sim.handle_ui_action(&action);
                    }
                    PluginEvent::LockRequested { .. } => {
                        ui_visible = true;
                        sim.set_state(CoderState::Turbo);
                        sim.manual_override_ticks = 40;
                    }
                    PluginEvent::Welcome { .. } => {}
                }
            }
            continue;
        }

        // 2. Periodically sync real Agent state from Veil Bus (throttled to <= 1.25 Hz).
        if snapshot_dirty && last_snapshot_fetch.elapsed() >= Duration::from_millis(800) {
            snapshot_dirty = false;
            last_snapshot_fetch = Instant::now();
            if let Some(summary) = fetch_bus_summary(&client) {
                sim.apply_bus_summary(summary);
            }
        }

        // 3. Step pixel animation & publish frame (~8 FPS).
        sim.step();
        let frame = sim.render_frame();
        if client
            .publish_pixel_frame(NS, "frame", &frame, Some(15))
            .is_err()
        {
            return;
        }

        let mood = sim.state.mood_label().to_string();
        if mood != last_mood {
            let _ = client.publish_channel(NS, "mood", serde_json::json!(&mood), Some(30));
            last_mood = mood;
        }

        let cmd = BUSY_COMMANDS[sim.cmd_idx].to_string();
        if cmd != last_cmd {
            let _ = client.publish_channel(NS, "cmd", serde_json::json!(&cmd), Some(30));
            last_cmd = cmd;
        }

        let stats = sim.stats_line();
        if stats != last_stats {
            let _ = client.publish_channel(NS, "stats", serde_json::json!(&stats), Some(30));
            last_stats = stats;
        }

        let term = sim.terminal_block();
        if term != last_term {
            let _ = client.publish_channel(NS, "terminal", serde_json::json!(&term), Some(30));
            last_term = term;
        }

        std::thread::sleep(Duration::from_millis(125));
    }
}
