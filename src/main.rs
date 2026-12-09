#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod service;
mod netcfg;
mod sys;
mod tray;
mod updater;

use dns_switcher::i18n::{fill, tr};
use dns_switcher::ipc::Request;
use dns_switcher::probe;
use dns_switcher::providers::{Provider, GROUPS, QUICK};
use dns_switcher::theme::{self, bold, mono, secondary};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::Instant;
use sys::CurrentDns;

// More at once floods home routers and shows up as false packet loss.
const PARALLEL_PROBES: usize = 6;
const PAD: f32 = theme::SPACE_PAGE;

#[derive(PartialEq, Clone, Copy)]
enum Mode {
    Simple,
    Advanced,
}

/// Status bar tone: progress and hints, success, failure.
#[derive(PartialEq, Clone, Copy)]
enum Tone {
    Info,
    Ok,
    Err,
}

/// What a finished service call did, so the GUI can word the result in the user's language.
enum Done {
    Applied { dns: String, adapter: String },
    Restored { adapter: String },
    Flushed,
}

enum Msg {
    Status(String, Tone),
    Current(String, CurrentDns, Vec<String>),
    TestResult(u64, usize, probe::Probe),
}

struct App {
    mode: Mode,
    ipv6: bool,
    adapters: Vec<String>,
    adapter_idx: usize,
    group_idx: usize,
    server_idx: usize,
    custom1: String,
    custom2: String,
    use_custom: bool,
    provider: Vec<String>,
    use_provider: bool,
    tested_provider: bool,
    status: String,
    tone: Tone,
    busy: bool,
    results: Vec<Option<probe::Probe>>,
    tested_simple: bool,
    test_got: usize,
    test_gen: u64,
    testing: bool,
    current: Option<CurrentDns>,
    tray_adapter: std::sync::Arc<std::sync::Mutex<String>>,
    tray_ready: bool,
    best: Option<usize>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    shot_path: Option<String>,
    frames: u32,
    prev_mode: Mode,
    mode_since: Instant,
    /// Set when a test finishes, so the winner scrolls into view once.
    reveal_best: bool,
    best_at: Option<Instant>,
    status_seen: String,
    status_at: Instant,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, shot_path: Option<String>) -> Self {
        theme::install(&cc.egui_ctx);
        let mode = match std::env::var("DNS_SWITCHER_MODE").as_deref() {
            Ok("advanced") => Mode::Advanced,
            _ => Mode::Simple,
        };

        let (tx, rx) = std::sync::mpsc::channel();
        let adapters = sys::adapters();
        App {
            mode,
            ipv6: false,
            adapters,
            adapter_idx: 0,
            group_idx: 0,
            server_idx: 0,
            custom1: String::new(),
            custom2: String::new(),
            use_custom: false,
            provider: Vec::new(),
            use_provider: false,
            tested_provider: false,
            status: tr().ready.into(),
            tone: Tone::Info,
            busy: false,
            results: Vec::new(),
            tested_simple: false,
            test_got: 0,
            test_gen: 0,
            testing: false,
            current: None,
            tray_adapter: Default::default(),
            tray_ready: false,
            best: None,
            tx,
            rx,
            shot_path,
            frames: 0,
            prev_mode: mode,
            mode_since: Instant::now() - std::time::Duration::from_secs(1),
            reveal_best: false,
            best_at: None,
            status_seen: String::new(),
            status_at: Instant::now(),
        }
    }

    fn current_list(&self) -> &'static [Provider] {
        let g = &GROUPS[self.group_idx];
        if self.ipv6 {
            g.ipv6
        } else {
            g.ipv4
        }
    }

    fn refresh_current(&mut self) {
        let adapter = self.adapter_name();
        if adapter.is_empty() {
            return;
        }
        let tx = self.tx.clone();
        thread::spawn(move || {
            let dns = sys::current_dns(&adapter);
            let provider = sys::provider_dns(&adapter).iter().map(|ip| ip.to_string()).collect();
            let _ = tx.send(Msg::Current(adapter, dns, provider));
        });
    }

    fn sync_tray_adapter(&self) {
        if let Ok(mut a) = self.tray_adapter.lock() {
            *a = self.adapter_name();
        }
    }

    fn adapter_name(&self) -> String {
        self.adapters.get(self.adapter_idx).cloned().unwrap_or_default()
    }

    /// Servers set by hand on the adapter, as text. Empty when DNS is automatic or unknown.
    fn static_servers(&self) -> Vec<String> {
        match &self.current {
            Some(CurrentDns::Static(v)) => v.iter().map(|ip| ip.to_string()).collect(),
            _ => Vec::new(),
        }
    }

    fn provider_in_use(&self) -> bool {
        matches!(self.current, Some(CurrentDns::Auto(_)))
    }

    fn chosen_dns(&self) -> (String, String) {
        if self.use_custom {
            (self.custom1.trim().to_string(), self.custom2.trim().to_string())
        } else {
            let list = self.current_list();
            match list.get(self.server_idx) {
                Some(p) => (p.dns1.to_string(), p.dns2.to_string()),
                None => (String::new(), String::new()),
            }
        }
    }

    fn apply(&mut self, auto_flush: bool) {
        if self.use_provider {
            return self.restore();
        }
        let (d1, d2) = self.chosen_dns();
        if d1.is_empty() {
            self.set_status(tr().enter_dns, Tone::Err);
            return;
        }
        let adapter = self.adapter_name();
        if adapter.is_empty() {
            self.set_status(tr().no_adapter, Tone::Err);
            return;
        }
        let req = match Request::apply(&adapter, self.ipv6, &d1, &d2) {
            Ok(r) => r,
            Err(e) => return self.set_status(&e, Tone::Err),
        };
        let tx = self.tx.clone();
        self.busy = true;
        self.set_status(tr().applying, Tone::Info);
        thread::spawn(move || {
            let r = service::perform(&req);
            if r.is_ok() && auto_flush {
                let _ = service::perform(&Request::Flush);
            }
            let _ = tx.send(status_msg(r, Done::Applied { dns: d1, adapter }));
        });
    }

    fn restore(&mut self) {
        let adapter = self.adapter_name();
        if adapter.is_empty() {
            self.set_status(tr().no_adapter, Tone::Err);
            return;
        }
        let tx = self.tx.clone();
        self.busy = true;
        self.set_status(tr().restoring, Tone::Info);
        thread::spawn(move || {
            let r = service::perform(&Request::Restore { adapter: adapter.clone() });
            let _ = tx.send(status_msg(r, Done::Restored { adapter }));
        });
    }

    fn flush(&mut self) {
        let tx = self.tx.clone();
        self.busy = true;
        self.set_status(tr().flushing, Tone::Info);
        thread::spawn(move || {
            let _ = tx.send(status_msg(service::perform(&Request::Flush), Done::Flushed));
        });
    }

    fn start_test(&mut self, simple: bool) {
        let list: &[Provider] = if simple { QUICK } else { self.current_list() };
        let mut servers: Vec<String> = list.iter().map(|p| p.dns1.to_string()).collect();
        let with_provider = !self.ipv6 || simple;
        self.clear_results();
        self.tested_provider = false;
        if with_provider {
            if let Some(p) = self.provider.first() {
                servers.push(p.clone());
                self.tested_provider = true;
            }
        }
        self.results = vec![None; servers.len()];
        self.tested_simple = simple;
        self.test_got = 0;
        self.best = None;
        self.best_at = None;
        self.testing = true;
        self.set_status(&fill(tr().testing, &[&0, &servers.len()]), Tone::Info);
        let queue: Vec<(usize, String)> = servers.into_iter().enumerate().collect();
        let queue = std::sync::Arc::new(std::sync::Mutex::new(queue));
        for _ in 0..PARALLEL_PROBES.min(self.results.len()) {
            let (tx, queue, gen) = (self.tx.clone(), queue.clone(), self.test_gen);
            thread::spawn(move || {
                while let Some((i, server)) = queue.lock().ok().and_then(|mut q| q.pop()) {
                    if tx.send(Msg::TestResult(gen, i, probe::probe(&server))).is_err() {
                        break;
                    }
                }
            });
        }
    }

    fn clear_results(&mut self) {
        self.results.clear();
        self.best = None;
        self.best_at = None;
        self.testing = false;
        self.test_gen += 1;
    }

    fn tested_list(&self) -> &'static [Provider] {
        if self.tested_simple {
            QUICK
        } else {
            self.current_list()
        }
    }

    fn finish_test(&mut self) {
        self.testing = false;
        let Some(i) = probe::best(&self.results) else {
            self.set_status(tr().no_answer, Tone::Err);
            return;
        };
        self.best = Some(i);
        self.reveal_best = true;
        self.best_at = Some(Instant::now());
        let r = self.results[i].as_ref().expect("best has a result");
        let speed = |r: &probe::Probe| {
            let cold = r.cold_median().map(|c| c.to_string()).unwrap_or("–".into());
            let mut t = fill(tr().speed_summary, &[&r.median().unwrap_or(0), &cold]);
            if let Some(c) = r.cdn {
                t.push_str(&fill(tr().speed_sites, &[&c]));
            }
            if let Some(p) = r.place() {
                t.push_str(&fill(tr().speed_from, &[&p]));
            }
            t
        };
        if self.tested_provider && i == self.results.len() - 1 {
            let msg = fill(tr().best_provider, &[&self.provider.join(", "), &speed(r)]);
            self.use_provider = true;
            self.use_custom = false;
            return self.set_status(&msg, Tone::Ok);
        }
        let msg_speed = speed(r);
        let loss = r.loss_pct();
        self.use_provider = false;
        let winner = &self.tested_list()[i];
        if self.tested_simple {
            self.use_custom = true;
            self.custom1 = winner.dns1.to_string();
            self.custom2 = winner.dns2.to_string();
        } else {
            self.server_idx = i;
            self.use_custom = false;
        }
        let msg = fill(tr().best_server, &[&winner.name, &msg_speed, &loss]);
        self.set_status(&msg, Tone::Ok);
    }

    fn set_status(&mut self, s: &str, tone: Tone) {
        self.status = s.to_string();
        self.tone = tone;
    }

    fn pump(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(s, tone) => {
                    self.status = s;
                    self.tone = tone;
                    self.busy = false;
                    self.refresh_current();
                }
                Msg::Current(adapter, dns, provider) => {
                    if adapter == self.adapter_name() {
                        self.current = Some(dns);
                        self.provider = provider;
                    }
                }
                Msg::TestResult(gen, i, r) => {
                    if gen != self.test_gen {
                        continue;
                    }
                    if let Some(slot) = self.results.get_mut(i) {
                        *slot = Some(r);
                        self.test_got += 1;
                        if self.test_got == self.results.len() {
                            self.finish_test();
                        } else {
                            self.status = fill(tr().testing, &[&self.test_got, &self.results.len()]);
                        }
                    }
                }
            }
        }
    }
}

fn status_msg(r: Result<String, String>, done: Done) -> Msg {
    match r {
        Ok(service_text) => {
            let text = match done {
                Done::Applied { dns, adapter } => {
                    let mut t = fill(tr().applied, &[&dns, &adapter]);
                    // The service words this warning in English; keep the domain, reword the rest.
                    if let Some(domain) = service_text.split("(*.").nth(1).and_then(|s| s.split(')').next()) {
                        t.push(' ');
                        t.push_str(&fill(tr().local_domain_warning, &[&domain]));
                    }
                    t
                }
                Done::Restored { adapter } => fill(tr().restored, &[&adapter]),
                Done::Flushed => tr().flushed.to_string(),
            };
            Msg::Status(text, Tone::Ok)
        }
        Err(e) => {
            let first = e.lines().find(|l| !l.trim().is_empty()).unwrap_or(&e).trim().to_string();
            Msg::Status(first, Tone::Err)
        }
    }
}

/// Name of a known resolver with this primary address, if any list has it.
fn known_name(dns1: &str) -> Option<&'static str> {
    GROUPS
        .iter()
        .flat_map(|g| g.ipv4.iter().chain(g.ipv6.iter()))
        .find(|p| p.dns1 == dns1)
        .map(|p| p.name)
}

fn ips_text(dns1: &str, dns2: &str) -> String {
    if dns2.is_empty() {
        dns1.to_string()
    } else {
        format!("{dns1}  ·  {dns2}")
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.pump();
        if self.tray_ready && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            tray::hide_window();
            tray::set_pending(tr().tray_still_running.into());
        }

        if self.mode != self.prev_mode {
            self.prev_mode = self.mode;
            self.clear_results();
            self.mode_since = Instant::now();
        }

        self.header(ctx);
        egui::TopBottomPanel::bottom("footer")
            .frame(egui::Frame::none().fill(theme::SURFACE).inner_margin(egui::Margin { left: PAD, right: PAD, top: theme::SPACE_3, bottom: theme::SPACE_4 }))
            .show_separator_line(false)
            .show(ctx, |ui| {
                self.status_line(ui);
                ui.add_space(theme::SPACE_2);
                match self.mode {
                    Mode::Simple => self.simple_actions(ui),
                    Mode::Advanced => self.advanced_actions(ui),
                }
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::SURFACE).inner_margin(egui::Margin { left: PAD, right: PAD, top: theme::SPACE_1, bottom: 0.0 }))
            .show(ctx, |ui| {
                let ease = ease_out((self.mode_since.elapsed().as_secs_f32() / theme::motion(theme::MOTION)).clamp(0.0, 1.0));
                if ease < 1.0 {
                    ui.add_space((1.0 - ease) * 10.0);
                    ui.ctx().request_repaint();
                }
                ui.scope(|ui| {
                    ui.multiply_opacity(0.25 + 0.75 * ease);
                    match self.mode {
                        Mode::Simple => self.simple_ui(ui),
                        Mode::Advanced => self.advanced_ui(ui),
                    }
                });
            });

        if self.shot_path.is_some() {
            self.frames += 1;
            if self.frames == 90 {
                ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot);
            }
            let img = ctx.input(|i| {
                i.events.iter().find_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let (Some(image), Some(path)) = (img, self.shot_path.as_ref()) {
                save_screenshot(&image, path);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
        if self.testing || self.busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }
}

impl App {
    fn header(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::none().fill(theme::SURFACE).inner_margin(egui::Margin { left: PAD, right: PAD, top: theme::SPACE_4, bottom: theme::SPACE_4 });
        egui::TopBottomPanel::top("top").frame(frame).show_separator_line(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_2;
                self.adapter_combo(ui, 180.0);
                self.refresh_button(ui);
                ui.add_space(theme::SPACE_3);
                self.current_dns_line(ui);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    segmented(ui, &mut self.mode, &[(Mode::Advanced, tr().mode_advanced), (Mode::Simple, tr().mode_simple)]);
                });
            });
        });
    }

    /// Progress of the one-time highlight on the fastest server, while it runs.
    fn reveal(&self, ctx: &egui::Context) -> Option<f32> {
        let t = self.best_at?.elapsed().as_secs_f32() / theme::motion(theme::MOTION_REVEAL);
        (t < 1.0).then(|| {
            ctx.request_repaint();
            t
        })
    }

    fn status_line(&mut self, ui: &mut egui::Ui) {
        if !self.testing && self.status != self.status_seen {
            self.status_seen = self.status.clone();
            self.status_at = Instant::now();
        }
        let shown = ease_out((self.status_at.elapsed().as_secs_f32() / theme::motion(theme::MOTION)).min(1.0));
        if shown < 1.0 {
            ui.ctx().request_repaint();
        }
        ui.horizontal(|ui| {
            ui.multiply_opacity(shown);
            ui.set_min_height(20.0);
            ui.spacing_mut().item_spacing.x = theme::SPACE_2;
            if self.busy || self.testing {
                ui.add(egui::Spinner::new().size(12.0).color(theme::TEXT_SECONDARY));
            } else {
                status_icon(ui, self.tone);
            }
            let color = if self.tone == Tone::Err { theme::DANGER } else { theme::TEXT_SECONDARY };
            let resp = ui.add(egui::Label::new(egui::RichText::new(&self.status).size(theme::SIZE_SECONDARY).color(color)).truncate());
            if resp.hovered() {
                resp.on_hover_text(&self.status);
            }
        });
    }

    fn adapter_combo(&mut self, ui: &mut egui::Ui, width: f32) {
        let before = self.adapter_idx;
        egui::ComboBox::from_id_source("adapter")
            .selected_text(self.adapter_name())
            .width(width)
            .show_ui(ui, |ui| {
                for (i, a) in self.adapters.iter().enumerate() {
                    ui.selectable_value(&mut self.adapter_idx, i, a);
                }
            });
        if self.adapter_idx != before {
            self.sync_tray_adapter();
            self.current = None;
            self.refresh_current();
        }
    }

    fn refresh_button(&mut self, ui: &mut egui::Ui) {
        let button = action_ex(ui, "⟳", Kind::Tertiary, true, false, theme::CONTROL_HEIGHT);
        if button.on_hover_text(tr().refresh_adapters).clicked() {
            self.adapters = sys::adapters();
            if self.adapter_idx >= self.adapters.len() {
                self.adapter_idx = 0;
            }
            self.refresh_current();
        }
    }

    /// "Automatic · 192.168.1.1" or "45.90.28.230 · 45.90.30.230", plus a status dot.
    fn current_dns_line(&self, ui: &mut egui::Ui) {
        let (dot, label, ips) = match &self.current {
            None => (theme::TEXT_TERTIARY, String::new(), "…".to_string()),
            Some(CurrentDns::Unknown) => (theme::TEXT_TERTIARY, String::new(), tr().unknown.to_string()),
            Some(CurrentDns::Auto(v)) => (theme::ACCENT_TEXT, tr().automatic.to_string(), v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" · ")),
            Some(CurrentDns::Static(v)) => {
                let first = v.first().map(|i| i.to_string()).unwrap_or_default();
                let name = known_name(&first).unwrap_or("").to_string();
                (theme::ACCENT_TEXT, name, v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" · "))
            }
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 3.0, dot);
        if !label.is_empty() {
            ui.label(bold(label, theme::SIZE_BODY));
        }
        ui.label(mono(ips, theme::SIZE_MONO).color(theme::TEXT_SECONDARY));
    }

    fn simple_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(secondary(tr().pick_dns, theme::SIZE_SECONDARY));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(tr().metrics_legend).size(theme::SIZE_HEADER).color(theme::TEXT_TERTIARY));
            });
        });
        ui.add_space(theme::SPACE_1);

        let shown = self.tested_simple;
        let statics = self.static_servers();
        let custom_current = statics.first().filter(|d| !QUICK.iter().any(|q| q.dns1 == d.as_str())).cloned();
        let mut pending: Option<(String, String)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::SPACE_1;
            if let Some(p1) = self.provider.first().cloned() {
                let i = QUICK.len();
                let metric = if shown && self.tested_provider { row_metric(self.results.get(i), self.testing) } else { None };
                let p2 = self.provider.get(1).cloned().unwrap_or_default();
                let row = CardRow {
                    selected: self.use_provider,
                    in_use: self.provider_in_use(),
                    fastest: shown && self.tested_provider && self.best == Some(i),
                    name: tr().your_provider,
                    tag: tr().provider_tag,
                    ips: ips_text(&p1, &p2),
                    metric,
                };
                if dns_card(ui, &row, self.reveal(ui.ctx())).on_hover_text(tr().provider_hover).clicked() {
                    self.use_provider = true;
                    self.use_custom = false;
                }
            }
            // A server set outside the quick picks still shows, so the list always says what is active.
            if let Some(d1) = custom_current {
                let d2 = statics.get(1).cloned().unwrap_or_default();
                let row = CardRow {
                    selected: !self.use_provider && self.use_custom && self.custom1 == d1,
                    in_use: true,
                    fastest: false,
                    name: known_name(&d1).unwrap_or(tr().current_dns),
                    tag: if known_name(&d1).is_some() { tr().current_dns } else { "" },
                    ips: ips_text(&d1, &d2),
                    metric: None,
                };
                if dns_card(ui, &row, None).clicked() {
                    pending = Some((d1.clone(), d2));
                }
            }
            let reveal = self.reveal(ui.ctx());
            for (i, q) in QUICK.iter().enumerate() {
                let row = CardRow {
                    selected: !self.use_provider && self.use_custom && self.custom1 == q.dns1,
                    in_use: statics.first().map(String::as_str) == Some(q.dns1),
                    fastest: shown && self.best == Some(i),
                    name: q.name,
                    tag: tr().quick_tags.get(i).copied().unwrap_or(""),
                    ips: ips_text(q.dns1, q.dns2),
                    metric: if shown { row_metric(self.results.get(i), self.testing) } else { None },
                };
                let resp = dns_card(ui, &row, reveal);
                if row.fastest && self.reveal_best {
                    resp.scroll_to_me(Some(egui::Align::Center));
                    self.reveal_best = false;
                }
                if resp.clicked() {
                    pending = Some((q.dns1.to_string(), q.dns2.to_string()));
                }
            }
        });
        if let Some((d1, d2)) = pending {
            self.use_provider = false;
            self.use_custom = true;
            self.custom1 = d1;
            self.custom2 = d2;
        }
    }

    fn simple_actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if action(ui, tr().apply, Kind::Primary, !self.busy).clicked() {
                self.apply(true);
            }
            if action(ui, tr().find_fastest, Kind::Secondary, !self.testing).clicked() {
                self.start_test(true);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_1;
                if action(ui, tr().flush_cache, Kind::Tertiary, !self.busy).clicked() {
                    self.flush();
                }
                if action(ui, tr().use_automatic, Kind::Tertiary, !self.busy).on_hover_text(tr().use_automatic_tip).clicked() {
                    self.restore();
                }
            });
        });
    }

    fn advanced_actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if action(ui, tr().apply, Kind::Primary, !self.busy).clicked() {
                self.apply(true);
            }
            if action(ui, tr().find_fastest, Kind::Secondary, !self.testing).clicked() {
                self.start_test(false);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::SPACE_1;
                if action(ui, tr().restore_default, Kind::Tertiary, !self.busy).on_hover_text(tr().use_automatic_tip).clicked() {
                    self.restore();
                }
                if action(ui, tr().flush_cache, Kind::Tertiary, !self.busy).clicked() {
                    self.flush();
                }
            });
        });
    }

    fn advanced_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let before = self.group_idx;
            let labels: Vec<String> = GROUPS
                .iter()
                .enumerate()
                .map(|(i, g)| {
                    let n = if self.ipv6 { g.ipv6.len() } else { g.ipv4.len() };
                    format!("{}  {}", tr().group_titles.get(i).copied().unwrap_or(g.title), n)
                })
                .collect();
            let options: Vec<(usize, &str)> = labels.iter().enumerate().map(|(i, l)| (i, l.as_str())).collect();
            segmented(ui, &mut self.group_idx, &options);
            if self.group_idx != before {
                self.server_idx = 0;
                self.clear_results();
            }
            ui.add_space(theme::SPACE_4);
            if toggle(ui, &mut self.ipv6, tr().ipv6).changed() {
                self.server_idx = 0;
                self.clear_results();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let b = action_ex(ui, tr().custom_dns, Kind::Tertiary, true, self.use_custom, theme::CONTROL_HEIGHT);
                if b.clicked() {
                    self.use_custom = !self.use_custom;
                }
            });
        });
        if self.use_custom {
            ui.add_space(theme::SPACE_2);
            ui.horizontal(|ui| {
                ui.label(secondary(tr().dns1, theme::SIZE_SECONDARY));
                ui.add(egui::TextEdit::singleline(&mut self.custom1).font(egui::TextStyle::Monospace).desired_width(170.0));
                ui.add_space(theme::SPACE_3);
                ui.label(secondary(tr().dns2, theme::SIZE_SECONDARY));
                ui.add(egui::TextEdit::singleline(&mut self.custom2).font(egui::TextStyle::Monospace).desired_width(170.0));
            });
        }
        ui.add_space(theme::SPACE_3);
        self.server_table(ui);
    }

    fn server_table(&mut self, ui: &mut egui::Ui) {
        const ROW_H: f32 = theme::ROW_HEIGHT;
        let shown = !self.tested_simple;
        let testing = self.testing;
        let best = self.best;
        let list = self.current_list();
        let provider_row = !self.ipv6 && !self.provider.is_empty();

        struct Row {
            name: String,
            ips: String,
            selected: bool,
            fastest: bool,
            in_use: bool,
            result: Option<probe::Probe>,
            pending: bool,
        }
        let statics = self.static_servers();
        let mut rows = Vec::new();
        if provider_row {
            let i = list.len();
            let on = shown && self.tested_provider;
            rows.push(Row {
                name: tr().your_provider.into(),
                ips: format!("{} · {}", self.provider.join(" / "), tr().provider_tag),
                selected: self.use_provider,
                fastest: on && best == Some(i),
                in_use: self.provider_in_use(),
                result: if on { self.results.get(i).cloned().flatten() } else { None },
                pending: testing && on,
            });
        }
        for (i, p) in list.iter().enumerate() {
            rows.push(Row {
                name: p.name.into(),
                ips: format!("{} / {}", p.dns1, if p.dns2.is_empty() { "—" } else { p.dns2 }),
                selected: !self.use_provider && !self.use_custom && self.server_idx == i,
                fastest: shown && best == Some(i),
                in_use: statics.first().map(String::as_str) == Some(p.dns1),
                result: if shown { self.results.get(i).cloned().flatten() } else { None },
                pending: testing && shown,
            });
        }

        // name, addresses, median, p95, jitter, loss, cold, cdn; location takes the rest.
        let widths = [36.0, 160.0, 252.0, 60.0, 58.0, 56.0, 50.0, 60.0, 56.0];
        let fixed: f32 = widths.iter().sum();
        // Leave room for the scroll bar, which floats over the content.
        let table_w = (ui.available_width() - 12.0).max(fixed + 140.0);
        let mut cols = Vec::with_capacity(widths.len() + 1);
        let mut x = theme::SPACE_2;
        for w in widths {
            cols.push((x, w));
            x += w;
        }
        cols.push((x, table_w - x - 10.0));

        let mut pick: Option<usize> = None;
        egui::Frame::none().fill(theme::SURFACE_RAISED).rounding(theme::RADIUS).show(ui, |ui| {
            // Sideways scrolling moves the header with the rows; up and down scrolls only the rows.
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // Header
                let (head, _) = ui.allocate_exact_size(Vec2::new(table_w, 36.0), Sense::hover());
                ui.painter().line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0_f32, theme::LINE));
                let headers: [(&str, String, bool); 10] = [
                    ("", String::new(), false),
                    (tr().col_server, String::new(), false),
                    (tr().col_addresses, String::new(), false),
                    (tr().col_median, fill(tr().col_median_tip, &[&probe::SAMPLES, &probe::WARM_DOMAIN]), true),
                    ("p95", tr().col_p95_tip.into(), true),
                    (tr().col_jitter, tr().col_jitter_tip.into(), true),
                    (tr().col_loss, fill(tr().col_loss_tip, &[&probe::TIMEOUT_MS]), true),
                    (tr().col_cold, tr().col_cold_tip.into(), true),
                    ("CDN", fill(tr().col_cdn_tip, &[&probe::CDN_HOSTS.join(", ")]), true),
                    (tr().col_location, tr().col_location_tip.into(), false),
                ];
                for (c, (label, tip, right)) in headers.iter().enumerate() {
                    let mut cell = col_rect(head, cols[c]);
                    if c == 9 {
                        cell.min.x += 14.0;
                    }
                    cell_text(ui, cell, label, FontId::proportional(theme::SIZE_HEADER), theme::TEXT_TERTIARY, *right);
                    if !tip.is_empty() {
                        ui.interact(cell, ui.id().with(("head", c)), Sense::hover()).on_hover_text(tip);
                    }
                }

                ui.add_space(theme::SPACE_1);
                egui::ScrollArea::vertical().id_source("rows").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let reveal = self.reveal(ui.ctx());
                for (r, row) in rows.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(table_w, ROW_H), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let radio = col_rect(rect, cols[0]).center() + Vec2::new(4.0, 0.0);
                    let tag_alpha = paint_choice(ui, &resp, rect.shrink2(Vec2::new(theme::SPACE_1, 1.0)), theme::RADIUS_SMALL, Color32::TRANSPARENT, row.selected, row.fastest.then_some(reveal).flatten(), radio, 7.0);

                    let name_cell = col_rect(rect, cols[1]);
                    let name_font = if row.selected { FontId::new(theme::SIZE_BODY, theme::semibold()) } else { FontId::proportional(theme::SIZE_BODY) };
                    let name_w = cell_text(ui, name_cell, &row.name, name_font, theme::TEXT, false);
                    let mut bx = name_cell.left() + name_w + theme::SPACE_2;
                    // Labels that don't fit beside the name are left out; the header also shows the DNS in use.
                    for (on, text, color) in [(row.fastest, tr().fastest_badge, theme::ACCENT_TEXT.gamma_multiply(tag_alpha)), (row.in_use, tr().in_use_badge, theme::TEXT_TERTIARY)] {
                        if on && bx + tag_width(ui, text) <= name_cell.right() - theme::SPACE_2 {
                            bx += tag(ui, Pos2::new(bx, rect.center().y), text, color) + theme::SPACE_2;
                        }
                    }
                    cell_text(ui, col_rect(rect, cols[2]), &row.ips, FontId::monospace(theme::SIZE_MONO_TABLE), theme::TEXT_SECONDARY, false);
                    self.result_cells(ui, rect, &cols, row.result.as_ref(), row.pending, r);

                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, row.selected, &row.name));
                    if row.fastest && self.reveal_best {
                        resp.scroll_to_me(Some(egui::Align::Center));
                        self.reveal_best = false;
                    }
                    if resp.clicked() {
                        pick = Some(r);
                    }
                }
                });
            });
        });
        if let Some(r) = pick {
            if provider_row && r == 0 {
                self.use_provider = true;
                self.use_custom = false;
            } else {
                self.server_idx = r - usize::from(provider_row);
                self.use_custom = false;
                self.use_provider = false;
            }
        }
    }

    fn result_cells(&self, ui: &mut egui::Ui, rect: Rect, cols: &[(f32, f32)], r: Option<&probe::Probe>, pending: bool, row: usize) {
        let mono_font = FontId::monospace(theme::SIZE_MONO);
        let shown = fade(ui.ctx(), ui.id().with(("result", row)), r.is_some(), theme::MOTION);
        let Some(r) = r else {
            let mark = if pending { "…" } else { "–" };
            let color = if pending { theme::TEXT_TERTIARY.gamma_multiply(breathe(ui.ctx())) } else { theme::TEXT_TERTIARY };
            for &col in &cols[3..=8] {
                cell_text(ui, col_rect(rect, col), mark, mono_font.clone(), color, true);
            }
            let loc = col_rect(rect, cols[9]);
            cell_text(ui, Rect::from_min_max(Pos2::new(loc.left() + 14.0, loc.top()), loc.right_bottom()), mark, mono_font, color, false);
            return;
        };
        let ms = |v: Option<u32>, slow: u32| match v {
            Some(v) => (format!("{v} ms"), if v >= slow { theme::WARN } else { theme::TEXT_SECONDARY }),
            None => ("–".to_string(), theme::TEXT_TERTIARY),
        };
        let loss = r.loss_pct();
        let loss_color = if loss >= 20 {
            theme::DANGER
        } else if loss >= 10 {
            theme::WARN
        } else {
            theme::TEXT_SECONDARY
        };
        let cells = [
            ms(r.median(), 100),
            ms(r.p95(), 100),
            (r.jitter().map(|v| format!("{v} ms")).unwrap_or("–".into()), theme::TEXT_SECONDARY),
            (format!("{loss}%"), loss_color),
            ms(r.cold_median(), 150),
            ms(r.cdn, 80),
        ];
        for (k, (text, color)) in cells.iter().enumerate() {
            cell_text(ui, col_rect(rect, cols[3 + k]), text, mono_font.clone(), color.gamma_multiply(shown), true);
        }

        let id = ui.id().with(("cell", row));
        let cold_samples: Vec<String> = r.cold.iter().map(|c| c.map(|v| format!("{v} ms")).unwrap_or(tr().no_reply.into())).collect();
        ui.interact(col_rect(rect, cols[7]), id.with("cold"), Sense::hover())
            .on_hover_text(format!("{}: {}", tr().cold_lookups, cold_samples.join(", ")));
        let detail: Vec<String> = r
            .cdn_detail
            .iter()
            .map(|(h, ip, ms)| format!("{h} → {ip}: {}", ms.map(|m| format!("{m} ms")).unwrap_or(tr().no_connection.into())))
            .collect();
        if !detail.is_empty() {
            ui.interact(col_rect(rect, cols[8]), id.with("cdn"), Sense::hover()).on_hover_text(detail.join("\n"));
        }

        let mut hover = Vec::new();
        if let Some(ip) = r.egress {
            hover.push(fill(tr().fetches_from, &[&ip]));
        }
        if let Some(l) = &r.location {
            hover.push([l.city.as_str(), l.region.as_str(), l.country.as_str()].iter().filter(|x| !x.is_empty()).copied().collect::<Vec<_>>().join(", "));
            if !l.org.is_empty() {
                hover.push(l.org.clone());
            }
        }
        if let Some(site) = &r.site {
            hover.push(fill(tr().anycast_site, &[site]));
        }
        let loc_cell = col_rect(rect, cols[9]);
        let text_cell = Rect::from_min_max(Pos2::new(loc_cell.left() + 14.0, loc_cell.top()), loc_cell.right_bottom());
        let (label, color) = match r.place() {
            Some(p) => (p, theme::TEXT_SECONDARY),
            None => (tr().unknown.to_string(), theme::TEXT_TERTIARY),
        };
        cell_text(ui, text_cell, &label, FontId::proportional(theme::SIZE_SECONDARY), color.gamma_multiply(shown), false);
        if hover.is_empty() {
            hover.push(tr().unknown_tip.into());
        }
        ui.interact(loc_cell, id.with("loc"), Sense::hover()).on_hover_text(hover.join("\n"));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Primary,
    Secondary,
    Tertiary,
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn fade(ctx: &egui::Context, id: egui::Id, on: bool, secs: f32) -> f32 {
    ease_out(ctx.animate_bool_with_time(id, on, theme::motion(secs)))
}

/// Eases toward `target` whenever it changes, starting from where the value is now.
fn glide(ctx: &egui::Context, id: egui::Id, target: f32, secs: f32) -> f32 {
    let now = ctx.input(|i| i.time);
    let (from, to, start) = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id)).unwrap_or((target, target, now));
    let at = |start: f64| ((now - start) as f32 / theme::motion(secs)).clamp(0.0, 1.0);
    let current = from + (to - from) * ease_out(at(start));
    let (from, start) = if to == target { (from, start) } else { (current, now) };
    ctx.data_mut(|d| d.insert_temp(id, (from, target, start)));
    let t = at(start);
    if t < 1.0 {
        ctx.request_repaint();
    }
    from + (target - from) * ease_out(t)
}

/// Opacity for placeholders while a test runs: a slow, shallow pulse.
fn breathe(ctx: &egui::Context) -> f32 {
    if theme::reduced_motion() {
        return 0.7;
    }
    ctx.request_repaint();
    let phase = (ctx.input(|i| i.time) * std::f64::consts::TAU / 1.6).sin() as f32;
    0.55 + 0.3 * phase
}

fn action(ui: &mut egui::Ui, label: &str, kind: Kind, enabled: bool) -> egui::Response {
    action_ex(ui, label, kind, enabled, false, theme::BUTTON_HEIGHT)
}

fn action_ex(ui: &mut egui::Ui, label: &str, kind: Kind, enabled: bool, selected: bool, height: f32) -> egui::Response {
    let font = if kind == Kind::Primary { FontId::new(theme::SIZE_BODY, theme::semibold()) } else { FontId::proportional(theme::SIZE_BODY) };
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, theme::TEXT);
    let pad = if label.chars().count() == 1 { 0.0 } else { theme::SPACE_3 + 2.0 };
    let min_w = if kind == Kind::Primary { 128.0 } else { height };
    let size = Vec2::new((galley.size().x + 2.0 * pad).max(min_w), height);
    let (rect, resp) = ui.allocate_exact_size(size, if enabled { Sense::click() } else { Sense::hover() });
    let ctx = ui.ctx().clone();
    let hover = fade(&ctx, resp.id.with("hover"), enabled && resp.hovered(), theme::MOTION_FAST);
    let on = fade(&ctx, resp.id.with("on"), selected, theme::MOTION);
    let (rest, over, down, ink, ink_over) = match kind {
        Kind::Primary => (theme::ACCENT, theme::ACCENT_HOVER, theme::ACCENT_PRESSED, theme::ON_ACCENT, theme::ON_ACCENT),
        Kind::Secondary => (theme::SURFACE_HOVER, theme::LINE, theme::SURFACE_SELECTED, theme::TEXT, theme::TEXT),
        Kind::Tertiary => (Color32::TRANSPARENT, theme::SURFACE_HOVER, theme::SURFACE_SELECTED, theme::TEXT_SECONDARY, theme::TEXT),
    };
    let mut fill = rest.lerp_to_gamma(over, hover).lerp_to_gamma(theme::SURFACE_SELECTED, on);
    if enabled && resp.is_pointer_button_down_on() {
        fill = down;
    }
    let alpha = if enabled { 1.0 } else { 0.4 };
    let p = ui.painter();
    p.rect_filled(rect, theme::RADIUS_SMALL, fill.gamma_multiply(alpha));
    if resp.has_focus() {
        p.rect_stroke(rect.expand(2.0), theme::RADIUS_SMALL + 2.0, Stroke::new(1.5_f32, theme::ACCENT_TEXT));
    }
    let ink = ink.lerp_to_gamma(ink_over, hover.max(on)).gamma_multiply(alpha);
    p.galley(rect.center() - galley.size() / 2.0, galley, ink);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

/// Background, radio and one-time highlight for a selectable server. Returns the opacity for its "Fastest" label.
#[allow(clippy::too_many_arguments)]
fn paint_choice(ui: &egui::Ui, resp: &egui::Response, bg: Rect, rounding: f32, rest: Color32, selected: bool, reveal: Option<f32>, radio: Pos2, r: f32) -> f32 {
    let ctx = ui.ctx();
    let hover = fade(ctx, resp.id.with("hover"), resp.hovered(), theme::MOTION_FAST);
    let on = fade(ctx, resp.id.with("on"), selected, theme::MOTION);
    let p = ui.painter();
    p.rect_filled(bg, rounding, rest.lerp_to_gamma(theme::SURFACE_HOVER, hover).lerp_to_gamma(theme::SURFACE_SELECTED, on));
    radio_mark(p, radio, r, on);
    let Some(t) = reveal else { return 1.0 };
    let fall = 1.0 - ease_out(t);
    p.rect_filled(bg, rounding, theme::ACCENT_TEXT.gamma_multiply(0.10 * fall));
    p.circle_stroke(radio, r + 14.0 * ease_out(t), Stroke::new(1.2_f32, theme::ACCENT_TEXT.gamma_multiply(0.6 * fall)));
    ease_out((t * 4.0).min(1.0))
}

/// A row of mutually exclusive choices; the selection slides between them.
fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    const H: f32 = 28.0;
    const INSET: f32 = 2.0;
    let font = FontId::proportional(theme::SIZE_SECONDARY);
    let parts: Vec<_> = options
        .iter()
        .map(|(_, label)| {
            let (name, count) = label.rsplit_once("  ").map_or((*label, None), |(n, c)| (n, Some(c)));
            let name = ui.painter().layout_no_wrap(name.to_string(), font.clone(), theme::TEXT);
            let count = count.map(|c| ui.painter().layout_no_wrap(c.to_string(), font.clone(), theme::TEXT_TERTIARY));
            let w = name.size().x + count.as_ref().map_or(0.0, |c| 6.0 + c.size().x) + 2.0 * theme::SPACE_3;
            (name, count, w)
        })
        .collect();
    let total = parts.iter().map(|p| p.2).sum::<f32>() + 2.0 * INSET;
    let (outer, outer_resp) = ui.allocate_exact_size(Vec2::new(total, H + 2.0 * INSET), Sense::hover());
    let id = outer_resp.id;
    let mut x = outer.left() + INSET;
    let mut cells = Vec::with_capacity(parts.len());
    for (i, (v, label)) in options.iter().enumerate() {
        let rect = Rect::from_min_size(Pos2::new(x, outer.top() + INSET), Vec2::new(parts[i].2, H));
        x += parts[i].2;
        let resp = ui.interact(rect, id.with(i), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        if resp.clicked() {
            *value = *v;
        }
        cells.push((rect, resp, *label));
    }
    let sel = options.iter().position(|(v, _)| *v == *value).unwrap_or(0);
    let ctx = ui.ctx().clone();
    let left = glide(&ctx, id.with("left"), cells[sel].0.left(), theme::MOTION);
    let width = glide(&ctx, id.with("width"), cells[sel].0.width(), theme::MOTION);
    let p = ui.painter();
    p.rect_filled(outer, theme::RADIUS, theme::SURFACE_RAISED);
    p.rect_filled(Rect::from_min_size(Pos2::new(left, outer.top() + INSET), Vec2::new(width, H)), theme::RADIUS_SMALL, theme::SURFACE_SELECTED);
    for (i, ((rect, resp, label), (name, count, _))) in cells.iter().zip(parts).enumerate() {
        let on = i == sel;
        let hover = fade(&ctx, resp.id.with("hover"), resp.hovered() && !on, theme::MOTION_FAST);
        let lit = fade(&ctx, resp.id.with("on"), on, theme::MOTION);
        let ink = theme::TEXT_SECONDARY.lerp_to_gamma(theme::TEXT, lit.max(hover * 0.6));
        if resp.has_focus() {
            p.rect_stroke(rect.expand(1.0), theme::RADIUS_SMALL, Stroke::new(1.5_f32, theme::ACCENT_TEXT));
        }
        let mut tx = rect.left() + theme::SPACE_3;
        let y = rect.center().y - name.size().y / 2.0;
        let name_w = name.size().x;
        p.galley(Pos2::new(tx, y), name, ink);
        tx += name_w + 6.0;
        if let Some(c) = count {
            p.galley(Pos2::new(tx, y), c, theme::TEXT_TERTIARY);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, *label));
    }
}

fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    let size = Vec2::new(32.0, 18.0);
    let text = egui::WidgetText::from(egui::RichText::new(label).size(theme::SIZE_BODY).color(theme::TEXT_SECONDARY));
    let galley = text.into_galley(ui, Some(egui::TextWrapMode::Extend), f32::INFINITY, egui::TextStyle::Body);
    let total = Vec2::new(size.x + 8.0 + galley.size().x, size.y.max(galley.size().y));
    let (rect, mut resp) = ui.allocate_exact_size(total, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = Rect::from_min_size(Pos2::new(rect.left(), rect.center().y - size.y / 2.0), size);
    let p = ui.painter();
    let fill = theme::LINE.lerp_to_gamma(theme::ACCENT, t);
    p.rect_filled(track, Rounding::same(size.y / 2.0), fill);
    let knob_x = egui::lerp(track.left() + 9.0..=track.right() - 9.0, t);
    p.circle_filled(Pos2::new(knob_x, track.center().y), 7.0, theme::TEXT_SECONDARY.lerp_to_gamma(theme::ON_ACCENT, t));
    if resp.has_focus() {
        p.rect_stroke(track.expand(2.0), Rounding::same(size.y / 2.0 + 2.0), Stroke::new(1.5_f32, theme::ACCENT_TEXT));
    }
    p.galley(Pos2::new(track.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT_SECONDARY);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn status_icon(ui: &mut egui::Ui, tone: Tone) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    match tone {
        Tone::Ok => {
            let s = Stroke::new(1.6_f32, theme::ACCENT_TEXT);
            p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.5, 3.5)], s);
            p.line_segment([c + Vec2::new(-1.5, 3.5), c + Vec2::new(5.0, -4.0)], s);
        }
        Tone::Err => {
            p.circle_stroke(c, 6.0, Stroke::new(1.6_f32, theme::DANGER));
            p.line_segment([c + Vec2::new(0.0, -3.0), c + Vec2::new(0.0, 1.0)], Stroke::new(1.6_f32, theme::DANGER));
            p.circle_filled(c + Vec2::new(0.0, 3.2), 0.9, theme::DANGER);
        }
        Tone::Info => {
            p.circle_filled(c, 3.0, theme::TEXT_TERTIARY);
        }
    }
}

fn radio_mark(p: &egui::Painter, c: Pos2, r: f32, on: f32) {
    p.circle_stroke(c, r, Stroke::new(1.5_f32, theme::TEXT_TERTIARY.lerp_to_gamma(theme::ACCENT_TEXT, on)));
    if on > 0.0 {
        p.circle_filled(c, r * 0.5 * on, theme::ACCENT_TEXT);
    }
}

/// A short status word beside a server name, vertically centered on `left`. Returns its width.
fn tag(ui: &egui::Ui, left: Pos2, text: &str, color: Color32) -> f32 {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(theme::SIZE_HEADER), color);
    let w = g.size().x;
    ui.painter().galley(Pos2::new(left.x, left.y - g.size().y / 2.0), g, color);
    w
}

fn tag_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(theme::SIZE_HEADER), theme::TEXT).size().x
}

fn col_rect(row: Rect, (x, w): (f32, f32)) -> Rect {
    Rect::from_min_size(Pos2::new(row.left() + x, row.top()), Vec2::new(w, row.height()))
}

/// Single-line text clipped to `cell`, padded 8 px on the aligned side. Returns the text width.
fn cell_text(ui: &egui::Ui, cell: Rect, text: &str, font: FontId, color: Color32, right: bool) -> f32 {
    let clip = if right { cell } else { Rect::from_min_max(cell.min, Pos2::new(cell.right() - 8.0, cell.bottom())) };
    let p = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    let g = p.layout_no_wrap(text.to_string(), font, color);
    let w = g.size().x;
    let x = if right { cell.right() - 8.0 - w } else { cell.left() };
    p.galley(Pos2::new(x, cell.center().y - g.size().y / 2.0), g, color);
    w
}

struct CardRow<'a> {
    selected: bool,
    in_use: bool,
    fastest: bool,
    name: &'a str,
    tag: &'a str,
    ips: String,
    metric: Option<(String, String)>,
}

fn dns_card(ui: &mut egui::Ui, row: &CardRow, reveal: Option<f32>) -> egui::Response {
    // Leave room for the scroll bar, which floats over the content.
    let w = ui.available_width() - 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, theme::CARD_HEIGHT), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let tag_alpha = paint_choice(ui, &resp, rect, theme::RADIUS, theme::SURFACE_RAISED, row.selected, row.fastest.then_some(reveal).flatten(), Pos2::new(rect.left() + 24.0, rect.center().y), 8.0);
    let p = ui.painter();

    let x = rect.left() + 48.0;
    let top = rect.top() + 10.0;
    let name = p.layout_no_wrap(row.name.to_string(), FontId::new(theme::SIZE_BODY, theme::semibold()), theme::TEXT);
    let mut tx = x + name.size().x + theme::SPACE_2;
    p.galley(Pos2::new(x, top), name, theme::TEXT);
    let line_y = top + 9.0;
    if !row.tag.is_empty() {
        tx += tag(ui, Pos2::new(tx, line_y), row.tag, theme::TEXT_TERTIARY) + theme::SPACE_3;
    }
    for (on, text, color) in [(row.fastest, tr().fastest_badge, theme::ACCENT_TEXT.gamma_multiply(tag_alpha)), (row.in_use, tr().in_use_badge, theme::TEXT_TERTIARY)] {
        if on {
            tx += tag(ui, Pos2::new(tx, line_y), text, color) + theme::SPACE_3;
        }
    }
    p.text(Pos2::new(x, rect.bottom() - 10.0), Align2::LEFT_BOTTOM, &row.ips, FontId::monospace(theme::SIZE_MONO), theme::TEXT_SECONDARY);

    if let Some((main, sub)) = &row.metric {
        let right = rect.right() - theme::SPACE_4;
        let main_g = p.layout_no_wrap(main.clone(), FontId::monospace(theme::SIZE_FIGURE), theme::TEXT);
        let sub_g = p.layout_no_wrap(sub.clone(), FontId::monospace(11.5), theme::TEXT_SECONDARY);
        p.galley(Pos2::new(right - main_g.size().x, rect.top() + 8.0), main_g, theme::TEXT);
        p.galley(Pos2::new(right - sub_g.size().x, rect.bottom() - 9.0 - sub_g.size().y), sub_g, theme::TEXT_SECONDARY);
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, row.selected, row.name));
    resp
}

/// Big number and detail line for a Simple-mode card.
fn row_metric(r: Option<&Option<probe::Probe>>, testing: bool) -> Option<(String, String)> {
    match r {
        Some(Some(r)) => Some(match r.median() {
            Some(ms) => {
                let mut sub = Vec::new();
                if let Some(c) = r.cold_median() {
                    sub.push(format!("{} {c}", tr().metric_cold));
                }
                if let Some(c) = r.cdn {
                    sub.push(format!("{} {c}", tr().metric_sites));
                }
                if let Some(city) = r.location.as_ref().map(|l| l.city.clone()).filter(|c| !c.is_empty()) {
                    sub.push(city);
                }
                (format!("{ms} ms"), sub.join(" · "))
            }
            None => ("–".into(), tr().no_reply.into()),
        }),
        Some(None) if testing => Some(("…".into(), tr().testing_row.into())),
        _ => None,
    }
}

fn save_screenshot(image: &egui::ColorImage, path: &str) {
    let [w, h] = image.size;
    let mut buf = Vec::with_capacity(w * h * 4);
    for px in &image.pixels {
        buf.extend_from_slice(&[px.r(), px.g(), px.b(), px.a()]);
    }
    if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, buf) {
        if let Some(parent) = std::path::Path::new(path).parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = img.save(path);
    }
}

impl App {
    fn start_tray(&mut self, cc: &eframe::CreationContext<'_>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if let Ok(h) = cc.window_handle() {
            if let RawWindowHandle::Win32(w) = h.as_raw() {
                tray::WINDOW.store(w.hwnd.get(), std::sync::atomic::Ordering::Relaxed);
            }
        }
        let ctx = cc.egui_ctx.clone();
        match tray::install(self.tray_adapter.clone(), move || ctx.request_repaint()) {
            Ok(()) => self.tray_ready = true,
            Err(e) => self.set_status(&fill(tr().tray_unavailable, &[&e]), Tone::Err),
        }
    }
}

fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.into_rgba8();
    let (width, height) = img.dimensions();
    Some(egui::IconData { rgba: img.into_raw(), width, height })
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--service") {
        if let Err(e) = service::run() {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return Ok(());
    }
    for (flag, on) in [("--set-autostart", true), ("--clear-autostart", false)] {
        if args.iter().any(|a| a == flag) {
            std::process::exit(if tray::set_autostart(on).is_ok() { 0 } else { 1 });
        }
    }
    let start_hidden = args.iter().any(|a| a == "--tray");
    let mut shot_path = None;
    for i in 0..args.len() {
        if args[i] == "--screenshot" {
            shot_path = args.get(i + 1).cloned();
        }
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1000.0, 720.0])
        .with_min_inner_size([560.0, 500.0])
        .with_title("DNS Switcher");
    if let Some(icon) = window_icon() {
        viewport = viewport.with_icon(icon);
    }

    if start_hidden {
        viewport = viewport.with_visible(false);
    }
    if shot_path.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let options = eframe::NativeOptions { viewport, ..Default::default() };

    let shot = shot_path.clone();
    eframe::run_native(
        "DNS Switcher",
        options,
        Box::new(move |cc| {
            let mut app = App::new(cc, shot.clone());
            app.refresh_current();
            app.sync_tray_adapter();
            if shot.is_none() {
                app.start_tray(cc);
            }
            Ok(Box::new(app))
        }),
    )
}
