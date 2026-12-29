mod auth;
mod config;
mod core;
mod github;
mod packs;

use config::Config;
use eframe::egui;
use serde_json::Value;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

const GREEN: egui::Color32 = egui::Color32::from_rgb(120, 200, 120);
const GOLD: egui::Color32 = egui::Color32::from_rgb(240, 180, 60);
const RED: egui::Color32 = egui::Color32::from_rgb(240, 100, 100);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Play,
    Addons,
    Packs,
    Servers,
    Build,
    Settings,
}

#[derive(Default)]
struct Shared {
    status: String,
    log: Vec<String>,
    busy: bool,
    catalog: Vec<Value>,
    installed: Vec<core::Addon>,
    packs: Vec<packs::PackRecord>,
    versions: Vec<core::Version>,
    /// The account on disk changed (login or token refresh): pick it up.
    reload: bool,
    /// A freshly installed version to select once `reload` is handled.
    select_version: Option<String>,
    ely_logging_in: bool,
    github_logging_in: bool,
    github_token: Option<String>,
    cancel: Arc<AtomicBool>,
}

struct Launch {
    account: config::Account,
    minecraft: String,
    version: String,
    pack: String,
    level: u8,
    memory_mb: u32,
    server: Option<String>,
}

struct App {
    tab: Tab,
    cfg: Config,
    saved: Config,
    shared: Arc<Mutex<Shared>>,
    addon_search: String,
    addon_kind: &'static str,
    pack_search: String,
    server_name: String,
    server_address: String,
    mods_dir: String,
    save_error: String,
}

impl Default for App {
    fn default() -> Self {
        let cfg = Config::load();
        let shared = Shared {
            status: "Sẵn sàng".into(),
            installed: core::installed().unwrap_or_default(),
            packs: packs::installed(),
            versions: core::versions(),
            ..Default::default()
        };
        App {
            tab: Tab::Play,
            saved: cfg.clone(),
            cfg,
            shared: Arc::new(Mutex::new(shared)),
            addon_search: String::new(),
            addon_kind: "all",
            pack_search: String::new(),
            server_name: String::new(),
            server_address: String::new(),
            mods_dir: String::new(),
            save_error: String::new(),
        }
    }
}

impl App {
    fn run(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce(&dyn Fn(String)) -> core::R<String> + Send + 'static,
    ) {
        let (shared, ctx) = (self.shared.clone(), ctx.clone());
        {
            let mut s = shared.lock().unwrap();
            if s.busy {
                return;
            }
            s.busy = true;
            s.cancel.store(false, Ordering::SeqCst);
            s.status = "Đang xử lý...".into();
        }
        std::thread::spawn(move || {
            let say = |text: String| {
                shared.lock().unwrap().status = text;
                ctx.request_repaint();
            };
            let result = work(&say);
            let line = match result {
                Ok(message) => message,
                Err(error) => format!("Lỗi: {error}"),
            };
            {
                let mut s = shared.lock().unwrap();
                s.busy = false;
                s.status = line.clone();
                s.log.push(line);
                if s.log.len() > 200 {
                    let excess = s.log.len() - 200;
                    s.log.drain(..excess);
                }
            }
            ctx.request_repaint();
        });
    }

    fn load_catalog(&self, ctx: &egui::Context) {
        let shared = self.shared.clone();
        self.run(ctx, move |say| {
            say("Đang tải danh mục mod...".into());
            let found = core::catalog()?;
            let count = found.len();
            shared.lock().unwrap().catalog = found;
            let (installed, packs) = refresh_lists(&shared)?;
            Ok(format!(
                "Danh mục: {count} mục · {installed} add-on đã cài · {packs} modpack"
            ))
        });
    }

    fn launch(&mut self, ctx: &egui::Context, server: Option<String>, pack: String) {
        let Some(account) = self.cfg.account.clone() else {
            self.save_error = "Hãy đăng nhập Ely.by để chơi.".into();
            self.tab = Tab::Play;
            return;
        };
        let job = Launch {
            account,
            minecraft: self.cfg.minecraft_dir.trim().to_owned(),
            version: self.cfg.selected_version.clone(),
            pack,
            level: self.cfg.level,
            memory_mb: self.cfg.memory_mb,
            server,
        };
        let shared = self.shared.clone();
        self.run(ctx, move |say| launch_worker(job, shared, say));
    }

    fn play_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt("tab-play")
            .show(ui, |ui| {
                ui.heading("Chơi");
                ui.group(|ui| {
                    ui.label(egui::RichText::new("Tài khoản Ely.by").strong());
                    if let Some(account) = self.cfg.account.clone() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                egui::RichText::new(format!("Đã đăng nhập: {}", account.name))
                                    .color(GREEN),
                            );
                            ui.label(
                                egui::RichText::new(account.uuid.as_str())
                                    .small()
                                    .weak()
                                    .monospace(),
                            );
                            if ui.button("Đăng xuất").clicked() {
                                self.cfg.account = None;
                            }
                        });
                        ui.label(
                            egui::RichText::new(
                                "Phiên đăng nhập được lưu lại và tự làm mới khi hết hạn. Launcher không lưu mật khẩu Ely.by.",
                            )
                            .small()
                            .weak(),
                        );
                    } else {
                        ui.label("Đăng nhập bằng mã xác nhận trên trang Ely.by (không nhập mật khẩu vào launcher).");
                        let logging_in = self.shared.lock().unwrap().ely_logging_in;
                        if ui.button("Đăng nhập Ely.by").clicked() && !logging_in {
                            let shared = self.shared.clone();
                            shared.lock().unwrap().ely_logging_in = true;
                            self.run(ctx, {
                                let shared = shared.clone();
                                move |say| {
                                    let cancel = shared.lock().unwrap().cancel.clone();
                                    let result = auth::login(say, &|| cancel.load(Ordering::SeqCst));
                                    shared.lock().unwrap().ely_logging_in = false;
                                    let account = result?;
                                    let mut cfg = Config::load();
                                    let name = account.name.clone();
                                    cfg.account = Some(account);
                                    cfg.save()?;
                                    shared.lock().unwrap().reload = true;
                                    Ok(format!("Đã đăng nhập Ely.by: {name}"))
                                }
                            });
                        }
                    }
                });

                ui.add_space(8.0);
                ui.heading("Phiên bản game");
                let versions = self.shared.lock().unwrap().versions.clone();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(
                            self.cfg.selected_version.is_empty(),
                            "Nightly mới nhất (tự kiểm tra & tải khi chơi)",
                        )
                        .clicked()
                    {
                        self.cfg.selected_version.clear();
                    }
                });
                if versions.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Chưa cài phiên bản nào trong thư mục launcher. Chọn Nightly ở trên hoặc build native mod ở tab Build.",
                        )
                        .weak(),
                    );
                }
                for version in &versions {
                    ui.horizontal_wrapped(|ui| {
                        let kind = if version.native { "build mod" } else { "Nightly" };
                        let label = format!("{} · {}", version.label, kind);
                        if ui
                            .selectable_label(self.cfg.selected_version == version.name, label)
                            .clicked()
                        {
                            self.cfg.selected_version = version.name.clone();
                        }
                        if ui.small_button("Xoá").clicked() {
                            let name = version.name.clone();
                            if self.cfg.selected_version == name {
                                self.cfg.selected_version.clear();
                            }
                            let shared = self.shared.clone();
                            self.run(ctx, move |_| {
                                core::remove_version(&name)?;
                                refresh_lists(&shared)?;
                                Ok(format!("Đã xoá phiên bản {name}"))
                            });
                        }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Kiểm tra & cài Nightly mới nhất").clicked() {
                        let shared = self.shared.clone();
                        self.run(ctx, move |say| {
                            let channel = core::channel()?;
                            if core::nightly_installed(&channel.digest) {
                                refresh_lists(&shared)?;
                                return Ok(format!("Đã có bản Nightly mới nhất: {}", channel.name));
                            }
                            say(format!("Đang tải {}...", channel.name));
                            core::install()?;
                            refresh_lists(&shared)?;
                            shared.lock().unwrap().reload = true;
                            Ok(format!("Đã cài Nightly: {}", channel.name))
                        });
                    }
                    if ui
                        .add_enabled(!versions.is_empty(), egui::Button::new("Dọn bản Nightly cũ"))
                        .on_hover_text("Giữ bản Nightly mới nhất và bản đang chọn")
                        .clicked()
                    {
                        let keep = self.cfg.selected_version.clone();
                        let shared = self.shared.clone();
                        self.run(ctx, move |_| {
                            let list = core::versions();
                            let mut nights: Vec<&core::Version> =
                                list.iter().filter(|v| !v.native).collect();
                            nights.sort_by(|a, b| b.label.cmp(&a.label));
                            let mut removed = 0;
                            for (index, version) in nights.iter().enumerate() {
                                if index == 0 || version.name == keep {
                                    continue;
                                }
                                core::remove_version(&version.name)?;
                                removed += 1;
                            }
                            refresh_lists(&shared)?;
                            Ok(format!("Đã xoá {removed} bản Nightly cũ"))
                        });
                    }
                });

                ui.add_space(8.0);
                ui.heading("Hiệu năng");
                ui.horizontal_wrapped(|ui| {
                    ui.label("Chế độ:");
                    for (value, name) in [(0u8, "Giữ nguyên"), (1, "Cân bằng"), (2, "Hiệu năng")] {
                        ui.radio_value(&mut self.cfg.level, value, name);
                    }
                });
                ui.add(
                    egui::Slider::new(&mut self.cfg.memory_mb, 0..=32768)
                        .step_by(512.0)
                        .text("Giới hạn RAM (MB, 0 = tự động)"),
                );

                ui.add_space(8.0);
                ui.heading("Hồ sơ chơi");
                let installed_packs = self.shared.lock().unwrap().packs.clone();
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .selectable_label(
                            self.cfg.selected_pack.is_empty(),
                            "Chính (add-on đã cài ở tab Add-on)",
                        )
                        .clicked()
                    {
                        self.cfg.selected_pack.clear();
                    }
                    for record in &installed_packs {
                        let label = format!("Modpack: {} {}", record.name, record.version);
                        if ui
                            .selectable_label(self.cfg.selected_pack == record.id, label)
                            .clicked()
                        {
                            self.cfg.selected_pack = record.id.clone();
                        }
                    }
                });

                ui.add_space(12.0);
                let can_play = self.cfg.account.is_some();
                let play_button =
                    egui::Button::new(egui::RichText::new("▶  Chơi Horizon").size(20.0));
                if ui.add_enabled(can_play, play_button).clicked() {
                    let pack = self.cfg.selected_pack.clone();
                    self.launch(ctx, None, pack);
                }
                if !can_play {
                    ui.label(egui::RichText::new("Hãy đăng nhập Ely.by để chơi.").weak());
                }
                if !self.save_error.is_empty() {
                    ui.label(egui::RichText::new(self.save_error.as_str()).color(RED));
                }
            });
    }

    fn addons_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt("tab-addons")
            .show(ui, |ui| {
                ui.heading("Add-on");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Tải danh mục").clicked() {
                        self.load_catalog(ctx);
                    }
                    let total = self.shared.lock().unwrap().catalog.len();
                    ui.label(format!("{total} mục trong danh mục"));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Tìm:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.addon_search)
                            .hint_text("tên, mã, mô tả, thẻ...")
                            .desired_width(260.0),
                    );
                    for (kind, label) in [
                        ("all", "Tất cả"),
                        ("mod", "Mod"),
                        ("resourcepack", "Resource pack"),
                        ("shader", "Shader"),
                    ] {
                        if ui.selectable_label(self.addon_kind == kind, label).clicked() {
                            self.addon_kind = kind;
                        }
                    }
                });

                let query = self.addon_search.trim().to_lowercase();
                let kind = self.addon_kind;
                let installed = self.shared.lock().unwrap().installed.clone();
                let projects: Vec<Value> = {
                    let s = self.shared.lock().unwrap();
                    s.catalog
                        .iter()
                        .filter(|p| {
                            let pkind = p["kind"].as_str().unwrap_or_default();
                            pkind != "modpack"
                                && (kind == "all" || pkind == kind)
                                && matches_project(p, &query)
                        })
                        .cloned()
                        .collect()
                };
                ui.label(
                    egui::RichText::new(format!("Danh mục ({})", projects.len()))
                        .strong(),
                );
                if projects.is_empty() {
                    ui.label(
                        egui::RichText::new(
                            "Chưa có dữ liệu phù hợp — bấm “Tải danh mục” hoặc đổi từ khoá.",
                        )
                        .weak(),
                    );
                }
                egui::ScrollArea::vertical()
                    .id_salt("addon-catalog")
                    .max_height(300.0)
                    .show(ui, |ui| {
                        for project in &projects {
                            let pkind = project["kind"].as_str().unwrap_or("?");
                            let id = project["id"].as_str().unwrap_or("?");
                            let name = project["name"].as_str().unwrap_or(id);
                            let latest = core::latest_version(project)
                                .ok()
                                .and_then(|v| v["version"].as_str())
                                .unwrap_or("?");
                            let current = installed
                                .iter()
                                .find(|a| a.kind == pkind && a.id == id);
                            let label = match current {
                                Some(a) if !a.version.is_empty() && a.version != latest => {
                                    format!("Cập nhật {name} · {} → {latest}", a.version)
                                }
                                Some(_) => format!("Cài lại {name} · {latest}"),
                                None => format!("Cài {name} · {latest}"),
                            };
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    egui::RichText::new(kind_badge(pkind)).small().strong(),
                                );
                                if ui.button(label).clicked() {
                                    let project = project.clone();
                                    let shared = self.shared.clone();
                                    self.run(ctx, move |say| {
                                        let title = project["name"]
                                            .as_str()
                                            .unwrap_or("add-on")
                                            .to_owned();
                                        say(format!("Đang tải {title}..."));
                                        let file = core::add_content(&project)?;
                                        refresh_lists(&shared)?;
                                        Ok(format!("Đã cài {file}"))
                                    });
                                }
                                if let Some(summary) =
                                    project["summary"].as_str().filter(|s| !s.is_empty())
                                {
                                    ui.label(egui::RichText::new(short(summary, 100)).weak().small());
                                }
                            });
                        }
                    });

                ui.separator();
                ui.heading(format!("Đã cài ({})", installed.len()));
                if installed.is_empty() {
                    ui.label(egui::RichText::new("Chưa cài add-on nào.").weak());
                }
                for addon in &installed {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(kind_badge(addon.kind)).small().strong());
                        ui.label(egui::RichText::new(addon.name.as_str()).strong());
                        if !addon.version.is_empty() {
                            ui.label(format!("v{}", addon.version));
                        }
                        if addon.kind == "mod" {
                            let mut on = addon.enabled;
                            if ui.checkbox(&mut on, "Bật").changed() {
                                let (id, shared) = (addon.id.clone(), self.shared.clone());
                                self.run(ctx, move |_| {
                                    core::set_mod_enabled(&id, on)?;
                                    refresh_lists(&shared)?;
                                    Ok(format!(
                                        "Đã {} mod {id}",
                                        if on { "bật" } else { "tắt" }
                                    ))
                                });
                            }
                        }
                        let newer = {
                            let s = self.shared.lock().unwrap();
                            s.catalog
                                .iter()
                                .find(|p| {
                                    p["kind"].as_str() == Some(addon.kind)
                                        && p["id"].as_str() == Some(addon.id.as_str())
                                })
                                .and_then(|p| core::latest_version(p).ok())
                                .and_then(|v| v["version"].as_str())
                                .filter(|v| !addon.version.is_empty() && *v != addon.version)
                                .map(str::to_owned)
                        };
                        if let Some(version) = newer {
                            ui.label(
                                egui::RichText::new(format!("có bản {version}")).color(GOLD),
                            );
                        }
                        if ui.small_button("Gỡ").clicked() {
                            let (folder, name, shared) =
                                (addon.folder, addon.name.clone(), self.shared.clone());
                            self.run(ctx, move |_| {
                                core::remove_content(folder, &name)?;
                                refresh_lists(&shared)?;
                                Ok(format!("Đã gỡ {name}"))
                            });
                        }
                    });
                }
            });
    }

    fn packs_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt("tab-packs")
            .show(ui, |ui| {
                ui.heading("Modpack");
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Tải danh mục").clicked() {
                        self.load_catalog(ctx);
                    }
                    ui.label(
                        egui::RichText::new(
                            "Modpack cài vào hồ sơ riêng (horizon-packs/<id>): mod và cấu hình đi kèm được tải theo chỉ mục, không đụng hồ sơ chính.",
                        )
                        .small()
                        .weak(),
                    );
                });
                let (packs, all_projects) = {
                    let s = self.shared.lock().unwrap();
                    let projects: Vec<Value> = s
                        .catalog
                        .iter()
                        .filter(|p| p["kind"].as_str() == Some("modpack"))
                        .cloned()
                        .collect();
                    (s.packs.clone(), projects)
                };
                ui.horizontal_wrapped(|ui| {
                    ui.label("Tìm:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.pack_search)
                            .hint_text("tên modpack...")
                            .desired_width(260.0),
                    );
                });
                let query = self.pack_search.trim().to_lowercase();
                let projects: Vec<Value> = all_projects
                    .into_iter()
                    .filter(|p| matches_project(p, &query))
                    .collect();
                if projects.is_empty() {
                    ui.label(
                        egui::RichText::new("Chưa có modpack trong danh mục — bấm “Tải danh mục”.")
                            .weak(),
                    );
                }
                for project in &projects {
                    let id = project["id"].as_str().unwrap_or("?").to_owned();
                    let name = project["name"].as_str().unwrap_or(&id).to_owned();
                    let latest = core::latest_version(project)
                        .ok()
                        .and_then(|v| v["version"].as_str())
                        .unwrap_or("?")
                        .to_owned();
                    let installed_record = packs.iter().find(|r| r.id == id);
                    let mod_count = core::latest_version(project)
                        .ok()
                        .and_then(|v| v["requires"].as_array().map(Vec::len));
                    ui.group(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(name.as_str()).strong());
                            ui.label(format!("v{latest}"));
                            if let Some(count) = mod_count {
                                ui.label(
                                    egui::RichText::new(format!("{count} mod đi kèm"))
                                        .small()
                                        .weak(),
                                );
                            }
                            if let Some(record) = installed_record {
                                ui.label(
                                    egui::RichText::new(format!("đã cài v{}", record.version))
                                        .color(GREEN),
                                );
                            }
                            let button_label = match installed_record {
                                Some(record) if record.version != latest => {
                                    format!("Cập nhật {name} · {latest}")
                                }
                                Some(_) => format!("Cài lại {name}"),
                                None => format!("Cài {name}"),
                            };
                            if ui.button(button_label).clicked() {
                                let project = project.clone();
                                let shared = self.shared.clone();
                                self.run(ctx, move |say| {
                                    let projects = shared.lock().unwrap().catalog.clone();
                                    let result = packs::install(&project, &projects, say)?;
                                    refresh_lists(&shared)?;
                                    Ok(format!("Đã cài modpack {result}"))
                                });
                            }
                        });
                        if let Some(summary) =
                            project["summary"].as_str().filter(|s| !s.is_empty())
                        {
                            ui.label(egui::RichText::new(short(summary, 180)).weak().small());
                        }
                    });
                }

                ui.separator();
                ui.heading(format!("Modpack đã cài ({})", packs.len()));
                if packs.is_empty() {
                    ui.label(egui::RichText::new("Chưa cài modpack nào.").weak());
                }
                for record in &packs {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("{} v{}", record.name, record.version))
                                .strong(),
                        );
                        ui.label(
                            egui::RichText::new(format!("{} mod", record.mods.len()))
                                .small()
                                .weak(),
                        );
                        let selected = self.cfg.selected_pack == record.id;
                        if ui.selectable_label(selected, "Đang chọn").clicked() {
                            self.cfg.selected_pack = if selected {
                                String::new()
                            } else {
                                record.id.clone()
                            };
                        }
                        let can_play = self.cfg.account.is_some();
                        if ui
                            .add_enabled(can_play, egui::Button::new(format!("Chơi {}", record.name)))
                            .on_disabled_hover_text("Cần đăng nhập Ely.by")
                            .clicked()
                        {
                            self.cfg.selected_pack = record.id.clone();
                            self.launch(ctx, None, record.id.clone());
                        }
                        if ui.small_button("Gỡ").clicked() {
                            let id = record.id.clone();
                            if self.cfg.selected_pack == id {
                                self.cfg.selected_pack.clear();
                            }
                            let shared = self.shared.clone();
                            self.run(ctx, move |_| {
                                packs::remove(&id)?;
                                refresh_lists(&shared)?;
                                Ok(format!("Đã gỡ modpack {id}"))
                            });
                        }
                    });
                }
            });
    }

    fn servers_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt("tab-servers")
            .show(ui, |ui| {
                ui.heading("Server");
                ui.label(
                    egui::RichText::new(
                        "Danh sách server riêng của launcher. Khi chơi, game vào thẳng server bằng --quickPlayMultiplayer; danh sách server trong game không bị thay đổi.",
                    )
                    .small()
                    .weak(),
                );
                ui.group(|ui| {
                    ui.label(egui::RichText::new("Thêm server").strong());
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Tên:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.server_name)
                                .hint_text("Bạn bè")
                                .desired_width(160.0),
                        );
                        ui.label("Địa chỉ:");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.server_address)
                                .hint_text("play.example.com:25565")
                                .desired_width(220.0),
                        );
                        if ui.button("Thêm").clicked() {
                            match self.cfg.add_server(&self.server_name, &self.server_address) {
                                Ok(()) => {
                                    self.server_name.clear();
                                    self.server_address.clear();
                                    self.save_error.clear();
                                }
                                Err(error) => self.save_error = error,
                            }
                        }
                    });
                    if !self.save_error.is_empty() {
                        ui.label(egui::RichText::new(self.save_error.as_str()).color(RED));
                    }
                });
                ui.separator();
                let servers = self.cfg.servers.clone();
                if servers.is_empty() {
                    ui.label(
                        egui::RichText::new("Chưa có server nào. Thêm server ở trên để chơi nhanh.")
                            .weak(),
                    );
                }
                let can_play = self.cfg.account.is_some();
                for (index, server) in servers.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(server.name.as_str()).strong());
                        ui.label(egui::RichText::new(server.address.as_str()).monospace().weak());
                        if ui
                            .add_enabled(can_play, egui::Button::new("Chơi ngay"))
                            .on_hover_text("Mở game và vào thẳng server này")
                            .on_disabled_hover_text("Cần đăng nhập Ely.by")
                            .clicked()
                        {
                            let pack = self.cfg.selected_pack.clone();
                            self.launch(ctx, Some(server.address.clone()), pack);
                        }
                        if ui.small_button("Xoá").clicked() {
                            self.cfg.servers.remove(index);
                        }
                    });
                }
                if !can_play && !servers.is_empty() {
                    ui.label(egui::RichText::new("Đăng nhập Ely.by ở tab Chơi để vào server.").weak());
                }
            });
    }

    fn build_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt("tab-build")
            .show(ui, |ui| {
                ui.heading("Build native mod");
                ui.label(
                    "Gom các file .hmod thành một phiên bản game riêng (native-*) rồi cài vào danh sách phiên bản để chơi. Cần file .hmod là đầu vào build; .hnmod chỉ để kiểm tra/lưu trữ.",
                );
                ui.group(|ui| {
                    ui.label(egui::RichText::new("GitHub Actions").strong());
                    let (has_token, logging_in) = {
                        let s = self.shared.lock().unwrap();
                        (s.github_token.is_some(), s.github_logging_in)
                    };
                    ui.horizontal_wrapped(|ui| {
                        if has_token {
                            ui.label(egui::RichText::new("Đã đăng nhập GitHub").color(GREEN));
                            if ui.button("Đăng xuất GitHub").clicked() {
                                self.shared.lock().unwrap().github_token = None;
                            }
                        } else if ui
                            .add_enabled(!logging_in, egui::Button::new("Đăng nhập GitHub"))
                            .clicked()
                        {
                            let shared = self.shared.clone();
                            shared.lock().unwrap().github_logging_in = true;
                            self.run(ctx, {
                                let shared = shared.clone();
                                move |say| {
                                    say("Đang xin mã đăng nhập GitHub...".into());
                                    let result = github::login(|line| say(line));
                                    shared.lock().unwrap().github_logging_in = false;
                                    let token = result?;
                                    shared.lock().unwrap().github_token = Some(token);
                                    Ok("Đã đăng nhập GitHub".into())
                                }
                            });
                        }
                        ui.label(
                            egui::RichText::new("Cần đặt HORIZON_GITHUB_CLIENT_ID (GitHub OAuth App) khi chạy launcher.")
                                .small()
                                .weak(),
                        );
                    });
                    ui.label("Thư mục chứa các file .hmod:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.mods_dir)
                            .hint_text("D:\\mods")
                            .desired_width(f32::INFINITY),
                    );
                    let token = self.shared.lock().unwrap().github_token.clone();
                    if ui
                        .add_enabled(token.is_some(), egui::Button::new("Build trên GitHub, theo dõi & tự cài"))
                        .on_disabled_hover_text("Cần đăng nhập GitHub")
                        .clicked()
                    {
                        let (Some(token), mods, shared) =
                            (token, self.mods_dir.clone(), self.shared.clone())
                        else {
                            return;
                        };
                        self.run(ctx, {
                            let shared = shared.clone();
                            move |say| {
                                let cancel = shared.lock().unwrap().cancel.clone();
                                let is_cancelled = || cancel.load(Ordering::SeqCst);
                                let name = github::build_and_install(
                                    &token, &mods, say, &is_cancelled,
                                )?;
                                refresh_lists(&shared)?;
                                {
                                    let mut s = shared.lock().unwrap();
                                    s.select_version = Some(name.clone());
                                    s.reload = true;
                                }
                                Ok(format!(
                                    "Đã build và cài phiên bản {name}. Chọn ở tab Chơi để chơi."
                                ))
                            }
                        });
                    }
                });

                ui.add_space(8.0);
                ui.group(|ui| {
                    ui.label(egui::RichText::new("Build cục bộ").strong());
                    ui.label(
                        egui::RichText::new(
                            "Cần horizon-launcher.exe (bản cũ) có lệnh native-build, cùng Rust toolchain và trình biên dịch C++ trên máy.",
                        )
                        .small()
                        .weak(),
                    );
                    ui.label("Đường dẫn horizon-launcher.exe:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.cfg.launcher_cli)
                            .hint_text("C:\\...\\horizon-launcher.exe")
                            .desired_width(f32::INFINITY),
                    );
                    if ui
                        .add_enabled(
                            !self.cfg.launcher_cli.trim().is_empty(),
                            egui::Button::new("Build trên máy này"),
                        )
                        .clicked()
                    {
                        let (mods, cli) = (self.mods_dir.clone(), self.cfg.launcher_cli.clone());
                        self.run(ctx, move |_| {
                            core::build_local(&mods, &cli)?;
                            Ok("Build local xong (xem cửa sổ dòng lệnh)".into())
                        });
                    }
                });
            });
    }

    fn settings_tab(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context) {
        egui::ScrollArea::vertical()
            .id_salt("tab-settings")
            .show(ui, |ui| {
                ui.heading("Cài đặt");
                ui.label("Thư mục .minecraft (trống = mặc định):");
                ui.add(
                    egui::TextEdit::singleline(&mut self.cfg.minecraft_dir)
                        .hint_text("C:\\Users\\...\\AppData\\Roaming\\.minecraft")
                        .desired_width(f32::INFINITY),
                );
                ui.label("Thư mục dữ liệu của Horizon Next:");
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(core::root().display().to_string()).monospace());
                    if ui.button("Mở thư mục").clicked() {
                        let _ = std::fs::create_dir_all(core::root());
                        let _ = std::process::Command::new("explorer").arg(core::root()).spawn();
                    }
                });
                if !self.save_error.is_empty() {
                    ui.label(egui::RichText::new(self.save_error.as_str()).color(RED));
                }

                ui.separator();
                ui.label(egui::RichText::new("Ghi chú").strong());
                ui.label("• Đăng nhập Ely.by dùng OAuth2 Device Code, không lưu mật khẩu; refresh token lưu trong config.json của launcher.");
                ui.label("• Launch API: game nhận phiên qua stdin (--session-stdin), không ghi access token ra đĩa.");
                ui.label("• Launcher không dùng tính năng AI/agent của game, không truyền --control và tự bỏ biến HORIZON_CONTROL.");
                ui.label("• Build native mod trên GitHub cần HORIZON_GITHUB_CLIENT_ID và repo template Horizon-Native-Instance-Builder nhánh experiment/launcher-mods.");
                ui.label("• Bản Nightly được xác minh bằng chữ ký Ed25519 của SHA256SUMS trước khi cài.");

                ui.separator();
                ui.heading("Nhật ký");
                let log = self.shared.lock().unwrap().log.clone();
                if log.is_empty() {
                    ui.label(egui::RichText::new("Chưa có hoạt động.").weak());
                }
                for line in log.iter().rev().take(80) {
                    let color = if line.starts_with("Lỗi") { RED } else { ui.visuals().text_color() };
                    ui.label(egui::RichText::new(line).monospace().small().color(color));
                }
            });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let (reload, select_version) = {
            let mut s = self.shared.lock().unwrap();
            (std::mem::take(&mut s.reload), s.select_version.take())
        };
        if reload {
            let disk = Config::load();
            self.cfg.account = disk.account;
        }
        if let Some(version) = select_version {
            self.cfg.selected_version = version;
        }

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.heading("Horizon Next");
                ui.label(egui::RichText::new("Ely.by Nightly · launcher mới").weak().small());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let who = self
                        .cfg
                        .account
                        .as_ref()
                        .map(|a| format!("Ely.by: {}", a.name))
                        .unwrap_or_else(|| "Chưa đăng nhập".into());
                    ui.label(who);
                    let busy = self.shared.lock().unwrap().busy;
                    if busy {
                        if ui.button("Huỷ").clicked() {
                            self.shared.lock().unwrap().cancel.store(true, Ordering::SeqCst);
                        }
                        ui.spinner();
                    }
                });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (tab, label) in [
                    (Tab::Play, "Chơi"),
                    (Tab::Addons, "Add-on"),
                    (Tab::Packs, "Modpack"),
                    (Tab::Servers, "Server"),
                    (Tab::Build, "Build"),
                    (Tab::Settings, "Cài đặt"),
                ] {
                    if ui.selectable_label(self.tab == tab, label).clicked() {
                        self.tab = tab;
                    }
                }
            });
            ui.add_space(4.0);
        });

        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.add_space(4.0);
            let (busy, status) = {
                let s = self.shared.lock().unwrap();
                (s.busy, s.status.clone())
            };
            ui.horizontal_wrapped(|ui| {
                if busy {
                    ui.spinner();
                }
                let color = if status.starts_with("Lỗi") { RED } else { ui.visuals().text_color() };
                ui.label(egui::RichText::new(status.as_str()).color(color));
                if busy {
                    if let Some(url) = first_url(&status) {
                        if ui.button("Mở trang").clicked() {
                            ctx.open_url(egui::OpenUrl::new_tab(url.to_owned()));
                        }
                    }
                }
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            let idle = !self.shared.lock().unwrap().busy;
            ui.add_enabled_ui(idle, |ui| match self.tab {
                Tab::Play => self.play_tab(ui, ctx),
                Tab::Addons => self.addons_tab(ui, ctx),
                Tab::Packs => self.packs_tab(ui, ctx),
                Tab::Servers => self.servers_tab(ui, ctx),
                Tab::Build => self.build_tab(ui, ctx),
                Tab::Settings => self.settings_tab(ui, ctx),
            });
        });

        if self.cfg != self.saved {
            match self.cfg.save() {
                Ok(()) => {
                    self.saved = self.cfg.clone();
                    self.save_error.clear();
                }
                Err(error) => self.save_error = format!("Không lưu được cấu hình: {error}"),
            }
        }
    }
}

fn launch_worker(job: Launch, shared: Arc<Mutex<Shared>>, say: &dyn Fn(String)) -> core::R<String> {
    let mut account = job.account;
    let needs_refresh =
        account.access_token.is_empty() || account.expires_at <= config::now() + 60;
    if needs_refresh {
        if account.refresh_token.is_empty() {
            return Err("Phiên Ely.by đã hết hạn. Hãy đăng xuất rồi đăng nhập lại.".into());
        }
        say("Đang làm mới phiên đăng nhập Ely.by...".into());
        match auth::refresh(&account) {
            auth::Refresh::Renewed(fresh) => {
                account = fresh.clone();
                let mut cfg = Config::load();
                cfg.account = Some(fresh);
                cfg.save()?;
                shared.lock().unwrap().reload = true;
            }
            auth::Refresh::Rejected(reason) => {
                return Err(format!(
                    "Ely.by từ chối phiên đăng nhập ({reason}). Hãy đăng xuất rồi đăng nhập lại."
                )
                .into());
            }
            auth::Refresh::Offline(reason) => {
                return Err(format!("Không làm mới được phiên Ely.by: {reason}").into());
            }
        }
    }
    say("Đang kiểm tra phiên bản game...".into());
    let game = core::resolve_game(&job.version)?;
    say("Đang chuẩn bị tài nguyên game (lần đầu có thể lâu)...".into());
    core::prepare(&game, &job.minecraft)?;
    let (profile, home) = if job.pack.is_empty() {
        (core::game_dir(), None)
    } else {
        let (profile, home) = packs::profile(&job.pack)?;
        (profile, Some(home))
    };
    let session = auth::session(&account);
    let opening = if job.server.is_some() {
        "Đang mở game và vào server..."
    } else {
        "Đang mở game..."
    };
    say(opening.to_owned());
    core::play(
        &game,
        &profile,
        home.as_deref(),
        &session,
        job.level,
        job.memory_mb,
        job.server.as_deref(),
    )?;
    Ok("Đã mở game".into())
}

/// Re-reads installed add-ons, modpacks and versions from disk into the shared state.
fn refresh_lists(shared: &Arc<Mutex<Shared>>) -> core::R<(usize, usize)> {
    let installed = core::installed()?;
    let packs = packs::installed();
    let versions = core::versions();
    let counts = (installed.len(), packs.len());
    let mut s = shared.lock().unwrap();
    s.installed = installed;
    s.packs = packs;
    s.versions = versions;
    Ok(counts)
}

fn kind_badge(kind: &str) -> &'static str {
    match kind {
        "mod" => "MOD",
        "resourcepack" => "PACK",
        "shader" => "SHADER",
        "modpack" => "MODPACK",
        _ => "KHÁC",
    }
}

fn short(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max).collect();
    out.push('…');
    out
}

fn matches_project(project: &Value, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    let text_hit = |key: &str| {
        project[key]
            .as_str()
            .is_some_and(|s| s.to_lowercase().contains(query))
    };
    if text_hit("id") || text_hit("name") || text_hit("summary") || text_hit("description") {
        return true;
    }
    ["tags", "categories", "authors"].iter().any(|key| {
        project[*key]
            .as_array()
            .is_some_and(|list| {
                list.iter()
                    .filter_map(|v| v.as_str())
                    .any(|s| s.to_lowercase().contains(query))
            })
    })
}

fn first_url(text: &str) -> Option<&str> {
    let start = text.find("https://")?;
    let rest = &text[start..];
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    Some(&rest[..end])
}

fn main() -> eframe::Result {
    eframe::run_native(
        "Horizon Next",
        Default::default(),
        Box::new(|_| Ok(Box::<App>::default())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn login_links_are_extracted_from_status_text() {
        assert_eq!(
            first_url("Mở https://account.ely.by/device và nhập mã ABCD-EFGH"),
            Some("https://account.ely.by/device")
        );
        assert_eq!(
            first_url("Mở https://github.com/login/device và nhập mã 1234"),
            Some("https://github.com/login/device")
        );
        assert_eq!(first_url("Không có liên kết"), None);
    }

    #[test]
    fn catalog_search_matches_names_ids_and_tags() {
        let project = json!({
            "id": "coords_hud", "name": "Coords HUD", "summary": "Toạ độ trên màn hình",
            "tags": ["hud", "utility"], "authors": ["Alex"]
        });
        assert!(matches_project(&project, ""));
        assert!(matches_project(&project, "coords"));
        assert!(matches_project(&project, "toạ độ"));
        assert!(matches_project(&project, "hud"));
        assert!(matches_project(&project, "alex"));
        assert!(!matches_project(&project, "shader"));
    }
}
