mod core;
mod github;

use eframe::egui;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct App {
    user: String,
    password: String,
    minecraft: String,
    mods: String,
    cli: String,
    level: u8,
    memory: u32,
    status: Arc<Mutex<String>>,
    catalog: Arc<Mutex<Vec<serde_json::Value>>>,
    installed: Arc<Mutex<Vec<core::Addon>>>,
    busy: Arc<Mutex<bool>>,
}

impl App {
    fn run(
        &self,
        ctx: &egui::Context,
        work: impl FnOnce(&dyn Fn(String)) -> core::R<String> + Send + 'static,
    ) {
        let (status, busy, ctx) = (self.status.clone(), self.busy.clone(), ctx.clone());
        *busy.lock().unwrap() = true;
        std::thread::spawn(move || {
            let say = |text: String| {
                *status.lock().unwrap() = text;
                ctx.request_repaint();
            };
            say("Đang xử lý...".into());
            let result = work(&say);
            *busy.lock().unwrap() = false;
            say(result.unwrap_or_else(|e| format!("Lỗi: {e}")));
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let idle = !*self.busy.lock().unwrap();
                ui.label(self.status.lock().unwrap().as_str());
                ui.add_enabled_ui(idle, |ui| {
                    ui.heading("Chơi (Ely.by Nightly)");
                    field(ui, "Tài khoản Ely.by", &mut self.user, false);
                    field(ui, "Mật khẩu (2FA: mậtkhẩu:mã)", &mut self.password, true);
                    field(
                        ui,
                        "Thư mục .minecraft (trống = mặc định)",
                        &mut self.minecraft,
                        false,
                    );
                    ui.horizontal(|ui| {
                        for (value, name) in [(0, "Giữ nguyên"), (1, "Cân bằng"), (2, "Hiệu năng")]
                        {
                            ui.radio_value(&mut self.level, value, name);
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut self.memory, 0..=16384)
                            .step_by(512.0)
                            .text("Giới hạn RAM MB (0 = tự động)"),
                    );
                    if ui.button("Chơi").clicked() {
                        let (user, password, mc) = (
                            self.user.clone(),
                            std::mem::take(&mut self.password),
                            self.minecraft.clone(),
                        );
                        let (level, memory) = (self.level, self.memory);
                        self.run(ctx, move |say| {
                            let session = core::ely_login(&user, &password)?;
                            say("Đang tải và chuẩn bị game...".into());
                            let game = core::install()?;
                            core::prepare(&game, &mc)?;
                            core::play(&game, &session, level, memory)?;
                            Ok("Đã mở game".into())
                        });
                    }
                    ui.separator();
                    ui.heading("Build native mod");
                    field(ui, "Thư mục chứa file .hmod", &mut self.mods, false);
                    field(
                        ui,
                        "Đường dẫn horizon-launcher.exe (build local)",
                        &mut self.cli,
                        false,
                    );
                    ui.horizontal(|ui| {
                        if ui.button("Build trên máy này").clicked() {
                            let (mods, cli) = (self.mods.clone(), self.cli.clone());
                            self.run(ctx, move |_| {
                                core::build_local(&mods, &cli).map(|()| "Build local xong".into())
                            });
                        }
                        if ui.button("Build trên GitHub").clicked() {
                            let mods = self.mods.clone();
                            self.run(ctx, move |say| {
                                let token = github::login(say)?;
                                Ok(format!(
                                    "Đã bắt đầu build: {}",
                                    github::build(&token, &mods)?
                                ))
                            });
                        }
                    });
                    ui.separator();
                    ui.heading("Mod, shader, resource pack");
                    if ui.button("Tải danh sách").clicked() {
                        let target = self.catalog.clone();
                        let installed = self.installed.clone();
                        self.run(ctx, move |_| {
                            let found = core::catalog()?;
                            let n = found.len();
                            *target.lock().unwrap() = found;
                            *installed.lock().unwrap() = core::installed()?;
                            Ok(format!("{n} mục"))
                        });
                    }
                    let projects = self.catalog.lock().unwrap().clone();
                    for project in projects {
                        let label = format!(
                            "Cài/Cập nhật [{}] {}",
                            project["kind"].as_str().unwrap_or("?"),
                            project["name"].as_str().unwrap_or("?")
                        );
                        if ui.button(label).clicked() {
                            let installed = self.installed.clone();
                            self.run(ctx, move |_| {
                                let name = core::add_content(&project)?;
                                *installed.lock().unwrap() = core::installed()?;
                                Ok(format!("Đã cài {name}"))
                            });
                        }
                    }
                    ui.separator();
                    ui.heading("Đã cài");
                    let addons = self.installed.lock().unwrap().clone();
                    for addon in addons {
                        ui.horizontal(|ui| {
                            ui.label(format!("[{}] {}", addon.kind, addon.name));
                            if ui.small_button("Gỡ").clicked() {
                                let installed = self.installed.clone();
                                let (folder, name) = (addon.folder, addon.name.clone());
                                self.run(ctx, move |_| {
                                    core::remove_content(folder, &name)?;
                                    *installed.lock().unwrap() = core::installed()?;
                                    Ok(format!("Đã gỡ {name}"))
                                });
                            }
                        });
                    }
                });
            })
        });
    }
}

fn field(ui: &mut egui::Ui, label: &str, value: &mut String, secret: bool) {
    ui.label(label);
    ui.add(
        egui::TextEdit::singleline(value)
            .password(secret)
            .desired_width(f32::INFINITY),
    );
}

fn main() -> eframe::Result {
    eframe::run_native(
        "Horizon Next (thử nghiệm)",
        Default::default(),
        Box::new(|_| Ok(Box::<App>::default())),
    )
}
