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
use dns_switcher::theme::{self, bold, caption, mono, muted};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Rounding, Sense, Stroke, Vec2};
use std::sync::mpsc::{Receiver, Sender};
use std::thread;
use std::time::Instant;
use sys::CurrentDns;

const ANIM: f32 = 0.22;
// More at once floods home routers and shows up as false packet loss.
const PARALLEL_PROBES: usize = 6;
const PAD: f32 = 20.0;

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
    logo: Option<egui::TextureHandle>,
    /// Set when a test finishes, so the winner scrolls into view once.
    reveal_best: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, shot_path: Option<String>) -> Self {
        theme::install(&cc.egui_ctx);
        cc.egui_ctx.style_mut(|s| s.animation_time = ANIM);
        let logo = image::load_from_memory(include_bytes!("../assets/icon.png")).ok().map(|img| {
            let img = img.into_rgba8();
            let size = [img.width() as usize, img.height() as usize];
            let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
            cc.egui_ctx.load_texture("logo", color, egui::TextureOptions::LINEAR)
        });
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
            logo,
            reveal_best: false,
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
        self.status_bar(ctx);
        egui::TopBottomPanel::bottom("actions")
            .frame(egui::Frame::none().fill(theme::BG).inner_margin(egui::Margin::symmetric(PAD, 14.0)))
            .show_separator_line(false)
            .show(ctx, |ui| match self.mode {
                Mode::Simple => self.simple_actions(ui),
                Mode::Advanced => self.advanced_actions(ui),
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(theme::BG).inner_margin(egui::Margin { left: PAD, right: PAD, top: 14.0, bottom: 0.0 }))
            .show(ctx, |ui| {
                if self.mode == Mode::Simple {
                    self.network_card(ui);
                    ui.add_space(14.0);
                }
                let t = (self.mode_since.elapsed().as_secs_f32() / ANIM).clamp(0.0, 1.0);
                let ease = t * t * (3.0 - 2.0 * t);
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
        let frame = egui::Frame::none().fill(theme::BG).inner_margin(egui::Margin::symmetric(PAD, 12.0));
        egui::TopBottomPanel::top("top").frame(frame).show_separator_line(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some(logo) = &self.logo {
                    ui.add(egui::Image::from_texture(egui::load::SizedTexture::new(logo.id(), Vec2::splat(30.0))));
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(bold("DNS Switcher", 16.0));
                    if self.mode == Mode::Simple {
                        ui.label(muted(tr().tagline, 12.0));
                    }
                });
                if self.mode == Mode::Advanced {
                    ui.add_space(12.0);
                    self.network_inline(ui);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    segmented(ui, &mut self.mode, &[(Mode::Advanced, tr().mode_advanced), (Mode::Simple, tr().mode_simple)]);
                });
            });
        });
        // A full-width divider under the header.
        egui::TopBottomPanel::top("top_rule").exact_height(1.0).frame(egui::Frame::none().fill(theme::DIVIDER)).show_separator_line(false).show(ctx, |_| {});
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::none()
            .fill(theme::PANEL)
            .stroke(Stroke::new(1.0_f32, theme::BORDER))
            .inner_margin(egui::Margin::symmetric(PAD, 9.0));
        egui::TopBottomPanel::bottom("status").frame(frame).show_separator_line(false).show(ctx, |ui| {
            ui.horizontal(|ui| {
                if self.busy || self.testing {
                    ui.add(egui::Spinner::new().size(14.0).color(theme::ACCENT));
                } else {
                    status_icon(ui, self.tone);
                }
                let color = if self.tone == Tone::Err { theme::ERROR } else { theme::TEXT };
                ui.add(egui::Label::new(egui::RichText::new(&self.status).size(12.5).color(color)).truncate());
            });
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
        if ui.add(egui::Button::new("⟳").min_size(Vec2::splat(30.0))).on_hover_text(tr().refresh_adapters).clicked() {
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
            None => (theme::FAINT, String::new(), "…".to_string()),
            Some(CurrentDns::Unknown) => (theme::FAINT, String::new(), tr().unknown.to_string()),
            Some(CurrentDns::Auto(v)) => (theme::ACCENT, tr().automatic.to_string(), v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" · ")),
            Some(CurrentDns::Static(v)) => {
                let first = v.first().map(|i| i.to_string()).unwrap_or_default();
                let name = known_name(&first).unwrap_or("").to_string();
                (theme::ACCENT, name, v.iter().map(|i| i.to_string()).collect::<Vec<_>>().join(" · "))
            }
        };
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 4.0, dot);
        if !label.is_empty() {
            ui.label(bold(label, 13.5));
        }
        ui.label(mono(ips, 12.5).color(theme::MUTED));
    }

    fn network_card(&mut self, ui: &mut egui::Ui) {
        card_frame().inner_margin(egui::Margin::symmetric(14.0, 10.0)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.label(caption(tr().network));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        self.adapter_combo(ui, 220.0);
                        self.refresh_button(ui);
                    });
                });
                ui.add_space(8.0);
                ui.add(egui::Separator::default().vertical().spacing(16.0));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 5.0;
                    ui.label(caption(tr().dns_in_use));
                    ui.horizontal(|ui| {
                        ui.set_min_height(30.0);
                        self.current_dns_line(ui);
                    });
                });
            });
        });
    }

    fn network_inline(&mut self, ui: &mut egui::Ui) {
        self.adapter_combo(ui, 150.0);
        ui.add_space(4.0);
        self.current_dns_line(ui);
    }

    fn simple_ui(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(bold(tr().pick_dns, 13.5));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(muted(tr().metrics_legend, 11.5));
            });
        });
        ui.add_space(2.0);

        let shown = self.tested_simple;
        let statics = self.static_servers();
        let custom_current = statics.first().filter(|d| !QUICK.iter().any(|q| q.dns1 == d.as_str())).cloned();
        let mut pending: Option<(String, String)> = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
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
                if dns_card(ui, &row).on_hover_text(tr().provider_hover).clicked() {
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
                if dns_card(ui, &row).clicked() {
                    pending = Some((d1.clone(), d2));
                }
            }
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
                let resp = dns_card(ui, &row);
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
            if ui.add_enabled(!self.busy, primary_button(tr().apply)).clicked() {
                self.apply(true);
            }
            if ui
                .add_enabled(!self.busy, egui::Button::new(bold(tr().use_automatic, 13.5)).min_size(Vec2::new(0.0, 38.0)))
                .on_hover_text(tr().use_automatic_tip)
                .clicked()
            {
                self.restore();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(!self.busy, quiet_button(tr().flush_cache)).clicked() {
                    self.flush();
                }
                if ui.add_enabled(!self.testing, quiet_button(tr().find_fastest).fill(theme::accent_tint(28))).clicked() {
                    self.start_test(true);
                }
            });
        });
    }

    fn advanced_actions(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if ui.add_enabled(!self.busy, primary_button(tr().apply)).clicked() {
                self.apply(true);
            }
            if ui
                .add_enabled(!self.testing, egui::Button::new(bold(tr().find_fastest, 13.5)).min_size(Vec2::new(0.0, 38.0)))
                .clicked()
            {
                self.start_test(false);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add_enabled(!self.busy, quiet_button(tr().restore_default)).on_hover_text(tr().use_automatic_tip).clicked() {
                    self.restore();
                }
                if ui.add_enabled(!self.busy, quiet_button(tr().flush_cache)).clicked() {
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
            ui.add_space(8.0);
            if toggle(ui, &mut self.ipv6, tr().ipv6).changed() {
                self.server_idx = 0;
                self.clear_results();
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.toggle_value(&mut self.use_custom, format!("+  {}", tr().custom_dns));
            });
        });
        if self.use_custom {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(muted(tr().dns1, 12.5));
                ui.add(egui::TextEdit::singleline(&mut self.custom1).font(egui::TextStyle::Monospace).desired_width(170.0));
                ui.add_space(6.0);
                ui.label(muted(tr().dns2, 12.5));
                ui.add(egui::TextEdit::singleline(&mut self.custom2).font(egui::TextStyle::Monospace).desired_width(170.0));
            });
        }
        ui.add_space(10.0);
        self.server_table(ui);
    }

    fn server_table(&mut self, ui: &mut egui::Ui) {
        const ROW_H: f32 = 30.0;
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
        let widths = [34.0, 176.0, 234.0, 62.0, 60.0, 58.0, 52.0, 64.0, 60.0];
        let fixed: f32 = widths.iter().sum();
        // Leave room for the scroll bar, which floats over the content.
        let table_w = (ui.available_width() - 12.0).max(fixed + 140.0);
        let mut cols = Vec::with_capacity(widths.len() + 1);
        let mut x = 10.0;
        for w in widths {
            cols.push((x, w));
            x += w;
        }
        cols.push((x, table_w - x - 10.0));

        let mut pick: Option<usize> = None;
        card_frame().inner_margin(0.0).show(ui, |ui| {
            // Sideways scrolling moves the header with the rows; up and down scrolls only the rows.
            egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // Header
                let (head, _) = ui.allocate_exact_size(Vec2::new(table_w, 34.0), Sense::hover());
                let p = ui.painter();
                p.rect_filled(head, Rounding { nw: theme::RADIUS, ne: theme::RADIUS, sw: 0.0, se: 0.0 }, theme::RAISED);
                p.line_segment([head.left_bottom(), head.right_bottom()], Stroke::new(1.0_f32, theme::BORDER));
                let headers: [(&str, String, bool); 10] = [
                    ("", String::new(), false),
                    (tr().col_server, String::new(), false),
                    (tr().col_addresses, String::new(), false),
                    (tr().col_median, fill(tr().col_median_tip, &[&probe::SAMPLES, &probe::WARM_DOMAIN]), true),
                    ("P95", tr().col_p95_tip.into(), true),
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
                    cell_text(ui, cell, label, FontId::new(10.5, theme::semibold()), theme::MUTED, *right);
                    if !tip.is_empty() {
                        ui.interact(cell, ui.id().with(("head", c)), Sense::hover()).on_hover_text(tip);
                    }
                }

                egui::ScrollArea::vertical().id_source("rows").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (r, row) in rows.iter().enumerate() {
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(table_w, ROW_H), Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    let bg = if row.selected {
                        theme::accent_tint(26)
                    } else if resp.hovered() {
                        theme::RAISED
                    } else if r % 2 == 1 {
                        theme::STRIPE
                    } else {
                        theme::PANEL
                    };
                    let p = ui.painter();
                    p.rect_filled(rect, 0.0, bg);
                    p.line_segment([rect.left_bottom(), rect.right_bottom()], Stroke::new(1.0_f32, theme::DIVIDER));
                    radio_mark(p, col_rect(rect, cols[0]).center(), 7.0, row.selected);

                    let name_cell = col_rect(rect, cols[1]);
                    let name_font = if row.selected { FontId::new(13.0, theme::semibold()) } else { FontId::proportional(13.0) };
                    let name_w = cell_text(ui, name_cell, &row.name, name_font, theme::TEXT, false);
                    let mut bx = name_cell.left() + name_w + 8.0;
                    // Badges that don't fit beside the name are left out; the header line also shows the DNS in use.
                    for (on, text, fg, bg) in [
                        (row.fastest, tr().fastest_badge, theme::ACCENT, theme::accent_tint(38)),
                        (row.in_use, tr().in_use_badge, theme::MUTED, theme::CONTROL),
                    ] {
                        if on && bx + badge_width(ui, text) <= name_cell.right() - 8.0 {
                            bx += badge(ui, Pos2::new(bx, rect.center().y), text, fg, bg) + 4.0;
                        }
                    }
                    cell_text(ui, col_rect(rect, cols[2]), &row.ips, FontId::monospace(12.0), theme::MUTED, false);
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
        let mono_font = FontId::monospace(12.5);
        let Some(r) = r else {
            let mark = if pending { "…" } else { "–" };
            for &col in &cols[3..=8] {
                cell_text(ui, col_rect(rect, col), mark, mono_font.clone(), theme::FAINT, true);
            }
            let loc = col_rect(rect, cols[9]);
            cell_text(ui, Rect::from_min_max(Pos2::new(loc.left() + 14.0, loc.top()), loc.right_bottom()), mark, mono_font, theme::FAINT, false);
            return;
        };
        let ms = |v: Option<u32>, slow: u32| match v {
            Some(v) => (format!("{v} ms"), if v >= slow { theme::WARN } else { theme::TEXT }),
            None => ("–".to_string(), theme::FAINT),
        };
        let loss = r.loss_pct();
        let loss_color = if loss >= 20 {
            theme::ERROR
        } else if loss >= 10 {
            theme::WARN
        } else {
            theme::MUTED
        };
        let cells = [
            ms(r.median(), 100),
            ms(r.p95(), 100),
            (r.jitter().map(|v| format!("{v} ms")).unwrap_or("–".into()), theme::MUTED),
            (format!("{loss}%"), loss_color),
            ms(r.cold_median(), 150),
            ms(r.cdn, 80),
        ];
        for (k, (text, color)) in cells.iter().enumerate() {
            cell_text(ui, col_rect(rect, cols[3 + k]), text, mono_font.clone(), *color, true);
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
            Some(p) => (p, theme::MUTED),
            None => (tr().unknown.to_string(), theme::FAINT),
        };
        cell_text(ui, text_cell, &label, FontId::proportional(12.5), color, false);
        if hover.is_empty() {
            hover.push(tr().unknown_tip.into());
        }
        ui.interact(loc_cell, id.with("loc"), Sense::hover()).on_hover_text(hover.join("\n"));
    }
}

fn card_frame() -> egui::Frame {
    egui::Frame::none().fill(theme::PANEL).stroke(Stroke::new(1.0_f32, theme::BORDER)).rounding(theme::RADIUS)
}

fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(bold(text, 14.0).color(Color32::WHITE))
        .fill(theme::PRIMARY)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(140.0, 38.0))
}

fn quiet_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(egui::RichText::new(text).size(13.5).color(theme::TEXT))
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .min_size(Vec2::new(0.0, 38.0))
}

/// A row of mutually exclusive choices drawn as one pill.
fn segmented<T: PartialEq + Copy>(ui: &mut egui::Ui, value: &mut T, options: &[(T, &str)]) {
    card_frame().inner_margin(3.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        ui.horizontal(|ui| {
            for (v, label) in options {
                let on = *value == *v;
                let text = if on { bold(*label, 13.0) } else { egui::RichText::new(*label).size(13.0).color(theme::MUTED) };
                let b = egui::Button::new(text)
                    .fill(if on { theme::BORDER } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::new(0.0, 28.0));
                let resp = ui.add(b);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, *label));
                if resp.clicked() {
                    *value = *v;
                }
            }
        });
    });
}

/// An on/off switch with a label; returns the response so callers can check `changed()`.
fn toggle(ui: &mut egui::Ui, on: &mut bool, label: &str) -> egui::Response {
    let size = Vec2::new(32.0, 18.0);
    let text = egui::WidgetText::from(egui::RichText::new(label).size(13.5).color(theme::TEXT));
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
    let fill = theme::BORDER.lerp_to_gamma(theme::PRIMARY, t);
    p.rect_filled(track, Rounding::same(size.y / 2.0), fill);
    let knob_x = egui::lerp(track.left() + 9.0..=track.right() - 9.0, t);
    p.circle_filled(Pos2::new(knob_x, track.center().y), 7.0, if *on { Color32::WHITE } else { theme::MUTED });
    p.galley(Pos2::new(track.right() + 8.0, rect.center().y - galley.size().y / 2.0), galley, theme::TEXT);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, *on, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn status_icon(ui: &mut egui::Ui, tone: Tone) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
    let p = ui.painter();
    let c = rect.center();
    match tone {
        Tone::Ok => {
            let s = Stroke::new(2.0_f32, theme::ACCENT);
            p.line_segment([c + Vec2::new(-5.0, 0.0), c + Vec2::new(-1.5, 3.5)], s);
            p.line_segment([c + Vec2::new(-1.5, 3.5), c + Vec2::new(5.0, -4.0)], s);
        }
        Tone::Err => {
            p.circle_stroke(c, 6.0, Stroke::new(1.6_f32, theme::ERROR));
            p.line_segment([c + Vec2::new(0.0, -3.0), c + Vec2::new(0.0, 1.0)], Stroke::new(1.6_f32, theme::ERROR));
            p.circle_filled(c + Vec2::new(0.0, 3.2), 0.9, theme::ERROR);
        }
        Tone::Info => {
            p.circle_filled(c, 3.5, theme::MUTED);
        }
    }
}

fn radio_mark(p: &egui::Painter, c: Pos2, r: f32, on: bool) {
    p.circle_stroke(c, r, Stroke::new(1.5_f32, if on { theme::ACCENT } else { theme::FAINT }));
    if on {
        p.circle_filled(c, r * 0.5, theme::ACCENT);
    }
}

/// Draws a small pill with its left edge at `left`, vertically centered. Returns its width.
fn badge(ui: &egui::Ui, left: Pos2, text: &str, fg: Color32, bg: Color32) -> f32 {
    let g = ui.painter().layout_no_wrap(text.to_string(), FontId::new(10.0, theme::semibold()), fg);
    let rect = Rect::from_min_size(Pos2::new(left.x, left.y - 9.0), Vec2::new(g.size().x + 14.0, 18.0));
    let p = ui.painter();
    p.rect_filled(rect, Rounding::same(9.0), bg);
    p.galley(Pos2::new(rect.left() + 7.0, rect.center().y - g.size().y / 2.0), g, fg);
    rect.width()
}

fn badge_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), FontId::new(10.0, theme::semibold()), theme::TEXT).size().x + 14.0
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

fn dns_card(ui: &mut egui::Ui, row: &CardRow) -> egui::Response {
    // Leave room for the scroll bar, which floats over the content.
    let w = ui.available_width() - 12.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 52.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let p = ui.painter();
    let (bg, stroke) = if row.selected {
        (theme::accent_tint(20), Stroke::new(1.5_f32, theme::ACCENT))
    } else if resp.hovered() {
        (theme::RAISED, Stroke::new(1.0_f32, Color32::from_rgb(0x48, 0x4f, 0x58)))
    } else {
        (theme::PANEL, Stroke::new(1.0_f32, theme::BORDER))
    };
    p.rect_filled(rect, Rounding::same(theme::RADIUS), bg);
    p.rect_stroke(rect.shrink(0.5), Rounding::same(theme::RADIUS), stroke);
    radio_mark(p, Pos2::new(rect.left() + 22.0, rect.center().y), 8.0, row.selected);

    let x = rect.left() + 42.0;
    let name = p.layout_no_wrap(row.name.to_string(), FontId::new(14.0, theme::semibold()), theme::TEXT);
    let name_w = name.size().x;
    let top = rect.top() + 8.0;
    p.galley(Pos2::new(x, top), name, theme::TEXT);
    if !row.tag.is_empty() {
        let tag = p.layout_no_wrap(row.tag.to_string(), FontId::proportional(12.5), theme::MUTED);
        p.galley(Pos2::new(x + name_w + 8.0, top + 1.5), tag, theme::MUTED);
    }
    p.text(Pos2::new(x, rect.bottom() - 9.0), Align2::LEFT_BOTTOM, &row.ips, FontId::monospace(12.0), theme::MUTED);

    let mut right = rect.right() - 14.0;
    if let Some((main, sub)) = &row.metric {
        let main_g = p.layout_no_wrap(main.clone(), FontId::monospace(15.0), theme::TEXT);
        let sub_g = p.layout_no_wrap(sub.clone(), FontId::monospace(11.0), theme::MUTED);
        let block = main_g.size().x.max(sub_g.size().x);
        p.galley(Pos2::new(right - main_g.size().x, rect.top() + 7.0), main_g, theme::TEXT);
        p.galley(Pos2::new(right - sub_g.size().x, rect.bottom() - 8.0 - sub_g.size().y), sub_g, theme::MUTED);
        right -= block + 12.0;
    }
    let mut badges = Vec::new();
    if row.fastest {
        badges.push((tr().fastest_badge, theme::ACCENT, theme::accent_tint(38)));
    }
    if row.in_use {
        badges.push((tr().in_use_badge, theme::MUTED, theme::CONTROL));
    }
    for (text, fg, bg) in badges {
        let g = p.layout_no_wrap(text.to_string(), FontId::new(10.0, theme::semibold()), fg);
        let bw = g.size().x + 14.0;
        let b = Rect::from_min_size(Pos2::new(right - bw, rect.center().y - 9.0), Vec2::new(bw, 18.0));
        p.rect_filled(b, Rounding::same(9.0), bg);
        p.galley(Pos2::new(b.left() + 7.0, b.center().y - g.size().y / 2.0), g, fg);
        right -= bw + 6.0;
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
        .with_inner_size([1000.0, 700.0])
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
