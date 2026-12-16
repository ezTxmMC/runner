use std::collections::HashMap;
use std::io::{self, IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use docker_api::models::ProgressDetail;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
const MAX_VISIBLE_LAYERS: usize = 10;
const BAR_WIDTH: usize = 20;
const REDRAW_INTERVAL: Duration = Duration::from_millis(50);

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1m";
const DIM: &str = "\x1b[2m";
const RED: &str = "\x1b[31m";
const GREEN: &str = "\x1b[32m";
const YELLOW: &str = "\x1b[33m";
const MAGENTA: &str = "\x1b[35m";
const CYAN: &str = "\x1b[36m";

const HIDE_CURSOR: &str = "\x1b[?25l";
const SHOW_CURSOR: &str = "\x1b[?25h";
const SYNC_START: &str = "\x1b[?2026h";
const SYNC_END: &str = "\x1b[?2026l";
const CLEAR_LINE: &str = "\x1b[2K";

pub fn is_tty() -> bool {
    io::stdout().is_terminal()
}

pub fn colors_enabled() -> bool {
    is_tty() && std::env::var_os("NO_COLOR").is_none()
}

fn style(text: &str, code: &str, use_color: bool) -> String {
    if use_color {
        format!("{code}{text}{RESET}")
    } else {
        text.to_string()
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;

    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn format_duration(duration: Duration) -> String {
    let secs = duration.as_secs_f64();
    if secs >= 60.0 {
        let mins = duration.as_secs() / 60;
        let rem = duration.as_secs() % 60;
        format!("{mins}m {rem:02}s")
    } else {
        format!("{secs:.1}s")
    }
}

pub fn render_bar(
    current: u64,
    total: u64,
    width: usize,
    color_code: &str,
    use_color: bool,
) -> String {
    if width == 0 {
        return String::new();
    }

    let ratio = if total == 0 {
        0.0
    } else {
        (current as f64 / total as f64).clamp(0.0, 1.0)
    };

    let filled_exact = ratio * width as f64;
    let filled = filled_exact.floor() as usize;
    let has_head = filled < width && (filled_exact - filled as f64) >= 0.25;
    let empty = width.saturating_sub(filled + usize::from(has_head));

    let mut filled_part = "━".repeat(filled);
    if has_head {
        filled_part.push('╸');
    }
    let empty_part = "─".repeat(empty);

    format!(
        "{}{}",
        style(&filled_part, color_code, use_color),
        style(&empty_part, DIM, use_color)
    )
}

pub fn print_workflow_header(workflow_name: &str, file_name: &str, image: &str) {
    let c = colors_enabled();
    let title = format!("Workflow: {workflow_name}");
    let meta = format!("({file_name} • {image})");
    println!(
        "\n{} {} {}",
        style("╭─", CYAN, c),
        style(&title, BOLD, c),
        style(&meta, DIM, c)
    );
    println!("{}", style("│", CYAN, c));
}

pub fn print_workflow_ok(workflow_name: &str, elapsed: Duration) {
    let c = colors_enabled();
    let time = format_duration(elapsed);
    println!("{}", style("│", CYAN, c));
    println!(
        "{} {} {} {}",
        style("╰─", CYAN, c),
        style("✔", GREEN, c),
        style(&format!("Workflow \"{workflow_name}\" succeeded"), BOLD, c),
        style(&format!("({time})"), DIM, c)
    );
}

pub fn print_workflow_err(workflow_name: &str, err: &str, elapsed: Duration) {
    let c = colors_enabled();
    let time = format_duration(elapsed);
    println!("{}", style("│", CYAN, c));
    eprintln!(
        "{} {} {} {}",
        style("╰─", RED, c),
        style("✖", RED, c),
        style(&format!("Workflow \"{workflow_name}\" failed"), BOLD, c),
        style(&format!("({time})"), DIM, c)
    );
    eprintln!("   {}", style(err, RED, c));
}

pub fn print_step_header(index: usize, total: usize, name: &str, command: &str) {
    let c = colors_enabled();
    println!(
        "\n  {} {} {}  {}",
        style("▸", CYAN, c),
        style(&format!("[{index}/{total}]"), DIM, c),
        style(name, BOLD, c),
        style(&format!("$ {command}"), DIM, c)
    );
}

pub fn print_step_ok(name: &str, elapsed: Duration) {
    let c = colors_enabled();
    println!(
        "  {} {} {}",
        style("✔", GREEN, c),
        format!("Step \"{name}\" passed"),
        style(&format!("({})", format_duration(elapsed)), DIM, c)
    );
}

pub fn print_step_err(name: &str, elapsed: Duration) {
    let c = colors_enabled();
    eprintln!(
        "  {} {} {}",
        style("✖", RED, c),
        style(&format!("Step \"{name}\" failed"), RED, c),
        style(&format!("({})", format_duration(elapsed)), DIM, c)
    );
}

pub struct Spinner {
    running: Arc<AtomicBool>,
    notify: Arc<Notify>,
    message: Arc<Mutex<String>>,
    handle: Option<JoinHandle<()>>,
    started_at: Instant,
    is_tty: bool,
    use_color: bool,
}

impl Spinner {
    pub fn start(message: impl Into<String>) -> Self {
        let msg = message.into();
        let tty = is_tty();
        let use_color = colors_enabled();
        let started_at = Instant::now();
        let running = Arc::new(AtomicBool::new(true));
        let notify = Arc::new(Notify::new());
        let message = Arc::new(Mutex::new(msg.clone()));

        let handle = if tty {
            let r = Arc::clone(&running);
            let n = Arc::clone(&notify);
            let m = Arc::clone(&message);

            Some(tokio::spawn(async move {
                let mut frame_idx = 0usize;
                let mut ticker = tokio::time::interval(Duration::from_millis(80));
                loop {
                    tokio::select! {
                        _ = ticker.tick() => {
                            if !r.load(Ordering::Relaxed) {
                                break;
                            }
                            let text = m.lock().map(|g| g.clone()).unwrap_or_default();
                            let frame = SPINNER_FRAMES[frame_idx % SPINNER_FRAMES.len()];
                            frame_idx = frame_idx.wrapping_add(1);
                            let elapsed = format_duration(started_at.elapsed());

                            let mut out = io::stdout().lock();
                            let _ = write!(
                                out,
                                "\r{CLEAR_LINE}  {} {} {}",
                                style(frame, CYAN, use_color),
                                text,
                                style(&format!("({elapsed})"), DIM, use_color)
                            );
                            let _ = out.flush();
                        }
                        _ = n.notified() => {
                            break;
                        }
                    }
                }
            }))
        } else {
            println!("  … {msg}");
            None
        };

        Self {
            running,
            notify,
            message,
            handle,
            started_at,
            is_tty: tty,
            use_color,
        }
    }

    #[allow(dead_code)]
    pub fn set_message(&self, message: impl Into<String>) {
        if let Ok(mut guard) = self.message.lock() {
            *guard = message.into();
        }
    }

    pub async fn finish_ok(mut self, message: impl AsRef<str>) {
        self.stop_task().await;
        let elapsed = format_duration(self.started_at.elapsed());
        let mut out = io::stdout().lock();
        if self.is_tty {
            let _ = write!(out, "\r{CLEAR_LINE}");
        }
        let _ = writeln!(
            out,
            "  {} {} {}",
            style("✔", GREEN, self.use_color),
            message.as_ref(),
            style(&format!("({elapsed})"), DIM, self.use_color)
        );
        let _ = out.flush();
    }

    pub async fn finish_err(mut self, message: impl AsRef<str>) {
        self.stop_task().await;
        let elapsed = format_duration(self.started_at.elapsed());
        let mut out = io::stdout().lock();
        if self.is_tty {
            let _ = write!(out, "\r{CLEAR_LINE}");
        }
        let _ = writeln!(
            out,
            "  {} {} {}",
            style("✖", RED, self.use_color),
            style(message.as_ref(), RED, self.use_color),
            style(&format!("({elapsed})"), DIM, self.use_color)
        );
        let _ = out.flush();
    }

    async fn stop_task(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        self.notify.notify_waiters();
        if let Some(handle) = self.handle.take() {
            let _ = handle.await;
        }
    }
}

impl Drop for Spinner {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        self.notify.notify_waiters();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LayerPhase {
    Waiting,
    Downloading,
    Verifying,
    Extracting,
    Complete,
    Other,
}

impl LayerPhase {
    fn from_status(status: &str) -> Self {
        match status {
            "Pulling fs layer" | "Waiting" => Self::Waiting,
            "Downloading" => Self::Downloading,
            "Verifying Checksum" | "Download complete" => Self::Verifying,
            "Extracting" => Self::Extracting,
            "Pull complete" | "Already exists" => Self::Complete,
            _ => Self::Other,
        }
    }

    fn is_active(self) -> bool {
        matches!(self, Self::Downloading | Self::Extracting)
    }

    fn sort_priority(self) -> u8 {
        match self {
            Self::Downloading => 0,
            Self::Extracting => 1,
            Self::Verifying => 2,
            Self::Waiting => 3,
            Self::Other => 4,
            Self::Complete => 5,
        }
    }
}

#[derive(Debug, Clone)]
struct LayerState {
    phase: LayerPhase,
    status: String,
    current: u64,
    total: u64,
}

pub struct PullProgress {
    image: String,
    started_at: Instant,
    layer_order: Vec<String>,
    layers: HashMap<String, LayerState>,
    last_status: String,
    spinner_idx: usize,
    rendered_lines: usize,
    last_draw: Instant,
    is_tty: bool,
    use_color: bool,
    finished: bool,
}

impl PullProgress {
    pub fn new(image: &str) -> Self {
        let tty = is_tty();
        let use_color = colors_enabled();

        let mut progress = Self {
            image: image.to_string(),
            started_at: Instant::now(),
            layer_order: Vec::new(),
            layers: HashMap::new(),
            last_status: "Connecting to registry...".to_string(),
            spinner_idx: 0,
            rendered_lines: 0,
            last_draw: Instant::now() - REDRAW_INTERVAL,
            is_tty: tty,
            use_color,
            finished: false,
        };

        if tty {
            let mut out = io::stdout().lock();
            let _ = write!(out, "{HIDE_CURSOR}");
            let _ = out.flush();
            progress.draw();
        } else {
            println!("  … Pulling image {image}");
        }

        progress
    }

    pub fn update(
        &mut self,
        id: Option<String>,
        status: String,
        progress_detail: Option<ProgressDetail>,
    ) {
        let mut important_change = false;

        if let Some(layer_id) = id {
            let new_phase = LayerPhase::from_status(&status);

            if !self.layers.contains_key(&layer_id) {
                self.layer_order.push(layer_id.clone());
                important_change = true;
            }

            let entry = self.layers.entry(layer_id).or_insert_with(|| LayerState {
                phase: new_phase,
                status: status.clone(),
                current: 0,
                total: 0,
            });

            if entry.phase != new_phase {
                important_change = true;
                if new_phase == LayerPhase::Extracting {
                    entry.current = 0;
                    entry.total = 0;
                }
            }

            entry.phase = new_phase;
            entry.status = status;

            if let Some(detail) = progress_detail {
                if let Some(total) = detail.total {
                    if total > 0 {
                        entry.total = total;
                    }
                }
                if let Some(current) = detail.current {
                    entry.current = current;
                }
            }

            if matches!(new_phase, LayerPhase::Complete | LayerPhase::Verifying) && entry.total > 0 {
                entry.current = entry.total;
            }
        } else if !status.is_empty() {
            self.last_status = status;
            important_change = true;
        }

        if self.is_tty && (important_change || self.last_draw.elapsed() >= REDRAW_INTERVAL) {
            self.draw();
        }
    }

    pub fn finish_ok(&mut self) {
        if self.finished {
            return;
        }
        self.finished = true;

        let elapsed = format_duration(self.started_at.elapsed());
        let summary = if self.layer_order.is_empty() {
            format!("Image {} is up to date", self.image)
        } else {
            let count = self.layer_order.len();
            let label = if count == 1 { "layer" } else { "layers" };
            format!("Image {} ready ({count} {label})", self.image)
        };

        self.clear_frame_and_restore_cursor();

        let mut out = io::stdout().lock();
        let _ = writeln!(
            out,
            "  {} {} {}",
            style("✔", GREEN, self.use_color),
            summary,
            style(&format!("({elapsed})"), DIM, self.use_color)
        );
        let _ = out.flush();
    }

    pub fn finish_err(&mut self, message: &str) {
        if self.finished {
            return;
        }
        self.finished = true;

        let elapsed = format_duration(self.started_at.elapsed());
        self.clear_frame_and_restore_cursor();

        let mut out = io::stdout().lock();
        let _ = writeln!(
            out,
            "  {} {} {}",
            style("✖", RED, self.use_color),
            style(message, RED, self.use_color),
            style(&format!("({elapsed})"), DIM, self.use_color)
        );
        let _ = out.flush();
    }

    fn completed_layer_count(&self) -> usize {
        self.layers
            .values()
            .filter(|layer| layer.phase == LayerPhase::Complete)
            .count()
    }

    fn overall_percent(&self) -> u64 {
        if self.layer_order.is_empty() {
            return 0;
        }

        let mut sum = 0.0f64;
        for id in &self.layer_order {
            if let Some(layer) = self.layers.get(id) {
                let layer_progress = match layer.phase {
                    LayerPhase::Complete => 1.0,
                    LayerPhase::Verifying => 0.55,
                    LayerPhase::Downloading => {
                        let frac = if layer.total > 0 {
                            (layer.current as f64 / layer.total as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        0.5 * frac
                    }
                    LayerPhase::Extracting => {
                        let frac = if layer.total > 0 {
                            (layer.current as f64 / layer.total as f64).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        0.55 + 0.45 * frac
                    }
                    LayerPhase::Waiting | LayerPhase::Other => 0.0,
                };
                sum += layer_progress;
            }
        }

        ((sum / self.layer_order.len() as f64) * 100.0)
            .round()
            .clamp(0.0, 100.0) as u64
    }

    fn build_lines(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        let frame = SPINNER_FRAMES[self.spinner_idx % SPINNER_FRAMES.len()];
        self.spinner_idx = self.spinner_idx.wrapping_add(1);
        let elapsed = format_duration(self.started_at.elapsed());

        let total_layers = self.layer_order.len();
        if total_layers == 0 {
            lines.push(format!(
                "  {} Pulling {}  {}  {}",
                style(frame, CYAN, self.use_color),
                style(&self.image, BOLD, self.use_color),
                style(truncate(&self.last_status, 30), DIM, self.use_color),
                style(&elapsed, DIM, self.use_color)
            ));
            return lines;
        }

        let done_layers = self.completed_layer_count();
        let pct = self.overall_percent();
        let overall_bar = render_bar(pct, 100, 16, CYAN, self.use_color);

        lines.push(format!(
            "  {} Pulling {}  {done_layers}/{total_layers} layers  {overall_bar} {:>3}%  {}",
            style(frame, CYAN, self.use_color),
            style(truncate(&self.image, 24), BOLD, self.use_color),
            pct,
            style(&elapsed, DIM, self.use_color)
        ));

        let mut visible_ids: Vec<&String> = self.layer_order.iter().collect();
        if visible_ids.len() > MAX_VISIBLE_LAYERS {
            visible_ids.sort_by_key(|id| {
                self.layers
                    .get(*id)
                    .map(|l| l.phase.sort_priority())
                    .unwrap_or(9)
            });
            visible_ids.truncate(MAX_VISIBLE_LAYERS);
        }

        for id in visible_ids {
            if let Some(layer) = self.layers.get(id) {
                lines.push(self.format_layer_line(id, layer));
            }
        }

        if self.layer_order.len() > MAX_VISIBLE_LAYERS {
            let hidden = self.layer_order.len() - MAX_VISIBLE_LAYERS;
            lines.push(format!(
                "    {}",
                style(&format!("… +{hidden} more layers"), DIM, self.use_color)
            ));
        }

        lines
    }

    fn format_layer_line(&self, id: &str, layer: &LayerState) -> String {
        let short_id = truncate(id, 12);

        if layer.phase.is_active() && layer.total > 0 {
            let color = match layer.phase {
                LayerPhase::Downloading => CYAN,
                LayerPhase::Extracting => YELLOW,
                _ => MAGENTA,
            };
            let label = match layer.phase {
                LayerPhase::Downloading => "Downloading",
                LayerPhase::Extracting => "Extracting",
                _ => truncate(&layer.status, 11),
            };
            let bar = render_bar(layer.current, layer.total, BAR_WIDTH, color, self.use_color);
            let pct = ((layer.current as f64 / layer.total as f64) * 100.0)
                .round()
                .clamp(0.0, 100.0) as u64;
            let cur = format_bytes(layer.current);
            let tot = format_bytes(layer.total);

            return format!(
                "    {}  {}  {bar} {:>8} / {:<8} {:>3}%",
                style(&format!("{short_id:<12}"), DIM, self.use_color),
                style(&format!("{label:<11}"), color, self.use_color),
                cur,
                tot,
                pct
            );
        }

        match layer.phase {
            LayerPhase::Complete => format!(
                "    {}  {} {}",
                style(&format!("{short_id:<12}"), DIM, self.use_color),
                style("✔", GREEN, self.use_color),
                style(truncate(&layer.status, 32), DIM, self.use_color)
            ),
            LayerPhase::Verifying => format!(
                "    {}  {} {}",
                style(&format!("{short_id:<12}"), DIM, self.use_color),
                style("•", CYAN, self.use_color),
                style(truncate(&layer.status, 32), CYAN, self.use_color)
            ),
            _ => format!(
                "    {}  {}",
                style(&format!("{short_id:<12}"), DIM, self.use_color),
                style(truncate(&layer.status, 36), DIM, self.use_color)
            ),
        }
    }

    fn draw(&mut self) {
        let lines = self.build_lines();
        let new_count = lines.len();
        let prev_count = self.rendered_lines;

        let mut out = io::stdout().lock();
        let _ = write!(out, "{SYNC_START}");

        if prev_count > 0 {
            let _ = write!(out, "\x1b[{prev_count}A\r");
        }

        for line in &lines {
            let _ = write!(out, "{CLEAR_LINE}{line}\n");
        }

        if prev_count > new_count {
            let extra = prev_count - new_count;
            for _ in 0..extra {
                let _ = write!(out, "{CLEAR_LINE}\n");
            }
            let _ = write!(out, "\x1b[{extra}A");
        }

        let _ = write!(out, "{SYNC_END}");
        let _ = out.flush();

        self.rendered_lines = new_count;
        self.last_draw = Instant::now();
    }

    fn clear_frame_and_restore_cursor(&mut self) {
        if !self.is_tty {
            return;
        }

        let mut out = io::stdout().lock();
        let _ = write!(out, "{SYNC_START}");
        if self.rendered_lines > 0 {
            let _ = write!(out, "\x1b[{}A\r", self.rendered_lines);
            for _ in 0..self.rendered_lines {
                let _ = write!(out, "{CLEAR_LINE}\n");
            }
            let _ = write!(out, "\x1b[{}A\r", self.rendered_lines);
            self.rendered_lines = 0;
        }
        let _ = write!(out, "{SHOW_CURSOR}{SYNC_END}");
        let _ = out.flush();
    }
}

impl Drop for PullProgress {
    fn drop(&mut self) {
        if self.is_tty && !self.finished {
            self.clear_frame_and_restore_cursor();
        }
    }
}

fn truncate(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_bytes_human_readably() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(Duration::from_millis(1250)), "1.2s");
        assert_eq!(format_duration(Duration::from_secs(75)), "1m 15s");
    }

    #[test]
    fn renders_progress_bar_without_color() {
        assert_eq!(render_bar(0, 100, 10, CYAN, false), "──────────");
        assert_eq!(render_bar(50, 100, 10, CYAN, false), "━━━━━─────");
        assert_eq!(render_bar(100, 100, 10, CYAN, false), "━━━━━━━━━━");
    }

    #[test]
    fn tracks_pull_layer_progress() {
        let mut progress = PullProgress {
            image: "rust:trixie".to_string(),
            started_at: Instant::now(),
            layer_order: Vec::new(),
            layers: HashMap::new(),
            last_status: String::new(),
            spinner_idx: 0,
            rendered_lines: 0,
            last_draw: Instant::now(),
            is_tty: false,
            use_color: false,
            finished: true,
        };

        progress.update(
            Some("layer1".to_string()),
            "Downloading".to_string(),
            Some(ProgressDetail {
                current: Some(50),
                total: Some(100),
            }),
        );
        progress.update(
            Some("layer2".to_string()),
            "Pull complete".to_string(),
            None,
        );

        assert_eq!(progress.completed_layer_count(), 1);
        // layer1 = 25% (half of 50% download phase), layer2 = 100% -> average 62.5% -> 63%
        assert_eq!(progress.overall_percent(), 63);
    }
}
