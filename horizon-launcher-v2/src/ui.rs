//! Pages and chrome of Horizon Launcher. All visible text is Vietnamese.

use crate::app::{App, COLOR_PRESETS, ContentTab, Modal, Page};
use crate::catalog;
use crate::launch::QuickPlay;
use crate::models::{
    ContentKind, InstalledContent, InstalledVersion, Instance, Project, ReleaseInfo, WorldInfo,
    now_unix,
};
use crate::theme::{self, Palette};
use crate::{models, prepare, store, util, worlds};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, Margin, RichText, Stroke};

const NAV_ITEMS: [(Page, &str, &str); 7] = [
    (Page::Home, "Trang chủ", "Chơi và quản lý instance"),
    (Page::Content, "Nội dung", "Mod, resource pack, shader"),
    (Page::Versions, "Phiên bản", "Nightly và các bản phát hành"),
    (Page::Servers, "Máy chủ", "Vào server nhanh"),
    (Page::Worlds, "Thế giới", "Thế giới đã lưu và sao lưu"),
    (Page::Tasks, "Tác vụ", "Tiến trình và nhật ký"),
    (Page::Settings, "Cài đặt", "Giao diện và trò chơi"),
];

fn nav_button(ui: &mut egui::Ui, pal: &Palette, label: &str, active: bool) -> bool {
    let (fill, color, stroke, family) = if active {
        (
            pal.accent_soft(),
            pal.accent,
            Stroke::new(1.0, pal.accent.gamma_multiply(0.55)),
            "SemiBold",
        )
    } else {
        (Color32::TRANSPARENT, pal.text, Stroke::NONE, "Regular")
    };
    let text = if active {
        RichText::new(label)
            .family(FontFamily::Name(family.into()))
            .color(color)
    } else {
        RichText::new(label).color(color)
    };
    let width = ui.available_width();
    ui.add_sized(
        [width, 36.0],
        egui::Button::new(text)
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(10)),
    )
    .clicked()
}

fn chip(ui: &mut egui::Ui, pal: &Palette, text: &str) {
    egui::Frame::new()
        .fill(pal.card)
        .stroke(Stroke::new(1.0, pal.border))
        .corner_radius(CornerRadius::same(255))
        .inner_margin(Margin::symmetric(9, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).color(pal.muted));
        });
}

fn empty_state(ui: &mut egui::Ui, pal: &Palette, title: &str, detail: &str) {
    theme::card(pal).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space(14.0);
            ui.label(
                RichText::new(title)
                    .family(FontFamily::Name("SemiBold".into()))
                    .size(16.0),
            );
            ui.label(RichText::new(detail).size(13.0).color(pal.muted));
            ui.add_space(14.0);
        });
    });
}

fn instance_version_label(app: &App, instance: &Instance) -> String {
    match &instance.version {
        Some(id) => app
            .versions
            .iter()
            .find(|v| &v.meta.id == id)
            .map(|v| v.meta.label.clone())
            .unwrap_or_else(|| format!("{id} (chưa cài)")),
        None => app
            .versions
            .first()
            .map(|v| format!("{} · mới nhất", v.meta.label))
            .unwrap_or_else(|| "Nightly (chưa cài)".into()),
    }
}

impl App {
    // ------------------------------------------------------------------ chrome

    pub fn sidebar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::hover());
            ui.painter().circle_filled(rect.center(), 17.0, pal.accent);
            ui.painter()
                .circle_stroke(rect.center(), 10.0, Stroke::new(2.5, pal.on_accent));
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(
                    RichText::new("HORIZON")
                        .family(FontFamily::Name("Bold".into()))
                        .size(17.0),
                );
                ui.label(RichText::new("LAUNCHER · V2").size(10.0).color(pal.muted));
            });
        });
        ui.add_space(14.0);

        for (page, label, _) in NAV_ITEMS {
            if nav_button(ui, pal, label, self.page == page) {
                self.page = page;
            }
            ui.add_space(3.0);
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.add_space(2.0);
            ui.label(
                RichText::new(format!("v{}", models::APP_VERSION))
                    .size(11.0)
                    .color(pal.muted),
            );
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    if let Some(account) = self.account.clone() {
                        ui.horizontal(|ui| {
                            theme::avatar(ui, pal.accent, &account.name, 34.0);
                            ui.vertical(|ui| {
                                ui.label(theme::semibold(util::short(&account.name, 14)));
                                ui.label(
                                    RichText::new("Ely.by · đã kết nối")
                                        .size(11.0)
                                        .color(pal.success),
                                );
                            });
                        });
                        ui.add_space(4.0);
                        if ui
                            .add_sized([ui.available_width(), 28.0], egui::Button::new("Đăng xuất"))
                            .clicked()
                        {
                            self.logout();
                        }
                    } else if self.login.is_some() {
                        ui.label(RichText::new("Đang đăng nhập...").color(pal.muted));
                    } else {
                        ui.label(
                            RichText::new("Chưa kết nối Ely.by")
                                .size(12.0)
                                .color(pal.muted),
                        );
                        ui.add_space(4.0);
                        if ui
                            .add_sized(
                                [ui.available_width(), 30.0],
                                theme::accent_button(pal, "Đăng nhập Ely.by"),
                            )
                            .clicked()
                        {
                            self.login_job(ctx);
                        }
                    }
                });
        });
    }

    pub fn status_bar(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        ui.horizontal(|ui| {
            let running = self
                .tasks
                .iter()
                .find(|t| t.running)
                .map(|t| format!("{} — {}", t.title, t.status));
            match running {
                Some(text) => {
                    ui.spinner();
                    ui.label(
                        RichText::new(util::short(&text, 90))
                            .size(12.0)
                            .color(pal.muted),
                    );
                }
                None => {
                    if self.running_instance.is_some() {
                        crate::app::status_dot(ui, pal.success);
                        ui.label(
                            RichText::new("Game đang chạy")
                                .size(12.0)
                                .color(pal.success),
                        );
                    } else {
                        crate::app::status_dot(ui, pal.muted);
                        ui.label(RichText::new("Sẵn sàng").size(12.0).color(pal.muted));
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let active = self
                    .current_instance()
                    .map(|i| i.name.clone())
                    .unwrap_or_default();
                ui.label(
                    RichText::new(format!("Instance: {active}"))
                        .size(12.0)
                        .color(pal.muted),
                );
                ui.separator();
                let version = self
                    .versions
                    .first()
                    .map(|v| v.meta.label.clone())
                    .unwrap_or_else(|| "Chưa cài Nightly".into());
                ui.label(RichText::new(version).size(12.0).color(pal.muted));
            });
        });
    }

    // -------------------------------------------------------------------- home

    pub fn home_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let greeting = match &self.account {
            Some(account) => format!("Chào {}, sẵn sàng vào game chưa?", account.name),
            None => "Chào bạn, kết nối Ely.by để bắt đầu".into(),
        };
        theme::page_header(
            ui,
            pal,
            &greeting,
            "Horizon bản Nightly dành cho Ely.by · mọi thứ trong một cửa sổ.",
        );

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                self.home_hero(ui, ctx, pal);
                ui.add_space(8.0);
                self.home_instances(ui, ctx, pal);
                ui.add_space(8.0);
                self.home_account(ui, ctx, pal);
                ui.add_space(12.0);
            });
    }

    fn home_hero(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let active = self.active_instance.clone();
        let current = self.current_instance().cloned();
        let running = self.running_instance.is_some();
        let mut chosen: Option<String> = None;
        let mut play = false;
        let mut go_versions = false;

        theme::soft_card(pal).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("INSTANCE ĐANG CHỌN")
                            .size(11.0)
                            .family(FontFamily::Name("SemiBold".into()))
                            .color(pal.muted),
                    );
                    ui.add_space(2.0);
                    egui::ComboBox::from_id_salt("hero-instance")
                        .selected_text(
                            current
                                .as_ref()
                                .map(|i| i.name.clone())
                                .unwrap_or_else(|| "Chưa có instance".into()),
                        )
                        .width(280.0)
                        .show_ui(ui, |ui| {
                            for inst in &self.instances {
                                if ui
                                    .selectable_label(inst.id == active, &inst.name)
                                    .clicked()
                                {
                                    chosen = Some(inst.id.clone());
                                }
                            }
                        });
                    ui.add_space(6.0);
                    if let Some(inst) = &current {
                        ui.horizontal_wrapped(|ui| {
                            chip(ui, pal, &instance_version_label(self, inst));
                            if inst.memory_mb > 0 {
                                chip(ui, pal, &format!("RAM {} MB", inst.memory_mb));
                            }
                            if inst.last_played > 0 {
                                chip(ui, pal, &format!("Chơi lần cuối {}", util::format_date(inst.last_played)));
                            } else {
                                chip(ui, pal, "Chưa chơi lần nào");
                            }
                            if self.account.is_none() {
                                chip(ui, pal, "Chưa đăng nhập Ely.by");
                            }
                        });
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(!running, |ui| {
                            ui.add_sized(
                                [200.0, 48.0],
                                theme::accent_button(
                                    pal,
                                    if running { "Đang chơi..." } else { "Chơi ngay" },
                                ),
                            )
                        })
                        .inner
                        .clicked()
                    {
                        play = true;
                    }
                });
            });

            let version_ready = !self.versions.is_empty();
            if !version_ready {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Chưa có Horizon Nightly trên máy. Launcher sẽ tự tải và xác minh chữ ký khi bạn bấm Chơi, hoặc cài trước trong mục Phiên bản.")
                            .size(12.5)
                            .color(pal.muted),
                    );
                    if ui.button("Mở Phiên bản").clicked() {
                        go_versions = true;
                    }
                });
            }
        });

        if let Some(id) = chosen {
            self.select_instance(id);
        }
        if go_versions {
            self.page = Page::Versions;
        }
        if play {
            self.launch_game(ctx, None);
        }
    }

    fn home_instances(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("INSTANCE ({})", self.instances.len()))
                    .family(FontFamily::Name("SemiBold".into()))
                    .size(11.5)
                    .color(pal.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("+ Instance mới").clicked() {
                    self.modal = Modal::InstanceForm {
                        editing: None,
                        draft: Instance {
                            id: String::new(),
                            name: String::new(),
                            group: "Cá nhân".into(),
                            color: COLOR_PRESETS[self.instances.len() % COLOR_PRESETS.len()].into(),
                            version: None,
                            memory_mb: 0,
                            extra_args: String::new(),
                            created_at: 0,
                            last_played: 0,
                            play_seconds: 0,
                        },
                        error: String::new(),
                    };
                }
            });
        });
        ui.add_space(4.0);

        let mut pick: Option<String> = None;
        let mut play: Option<String> = None;
        let mut edit: Option<Instance> = None;
        let mut delete: Option<String> = None;
        for inst in self.instances.clone() {
            let is_active = inst.id == self.active_instance;
            egui::Frame::new()
                .fill(if is_active { pal.card_hover } else { pal.card })
                .stroke(Stroke::new(
                    if is_active { 1.5 } else { 1.0 },
                    if is_active { pal.accent } else { pal.border },
                ))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        theme::avatar(ui, theme::parse_hex_color(&inst.color), &inst.name, 40.0);
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&inst.name)
                                        .family(FontFamily::Name("SemiBold".into()))
                                        .size(15.0),
                                );
                                if is_active {
                                    theme::pill(ui, pal, "Đang chọn", pal.accent);
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} · {} · {}",
                                    inst.group,
                                    instance_version_label(self, &inst),
                                    if inst.play_seconds > 0 {
                                        format!(
                                            "đã chơi {}",
                                            util::format_duration(inst.play_seconds)
                                        )
                                    } else {
                                        "chưa chơi".into()
                                    }
                                ))
                                .size(12.0)
                                .color(pal.muted),
                            );
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(theme::danger_button(pal, "Xóa")).clicked() {
                                delete = Some(inst.id.clone());
                            }
                            if ui.button("Sửa").clicked() {
                                edit = Some(inst.clone());
                            }
                            if ui.button("Chơi").clicked() {
                                pick = Some(inst.id.clone());
                                play = Some(inst.id.clone());
                            }
                            if !is_active && ui.button("Chọn").clicked() {
                                pick = Some(inst.id.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        if let Some(id) = pick {
            self.select_instance(id);
        }
        if let Some(inst) = edit {
            self.modal = Modal::InstanceForm {
                editing: Some(inst.id.clone()),
                draft: inst,
                error: String::new(),
            };
        }
        if let Some(id) = delete {
            self.modal = Modal::ConfirmDeleteInstance(id);
        }
        if play.is_some() {
            self.launch_game(ctx, None);
        }
    }

    fn home_account(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        theme::section_label(ui, pal, "Tài khoản Ely.by");
        let mut login = false;
        let mut logout = false;
        theme::card(pal).show(ui, |ui| {
            ui.set_width(ui.available_width());
            match &self.account {
                Some(account) => {
                    let account = account.clone();
                    ui.horizontal(|ui| {
                        theme::avatar(ui, pal.accent, &account.name, 46.0);
                        ui.add_space(4.0);
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(&account.name)
                                    .family(FontFamily::Name("Bold".into()))
                                    .size(17.0),
                            );
                            ui.label(
                                RichText::new(format!("UUID {}", util::short(&account.uuid, 20)))
                                    .size(12.0)
                                    .color(pal.muted),
                            );
                            let left = account.expires_at.saturating_sub(now_unix());
                            let expiry = if left > 0 {
                                format!("Phiên còn hạn khoảng {} giờ", left / 3600)
                            } else {
                                "Phiên sẽ được làm mới khi vào game".into()
                            };
                            ui.label(RichText::new(expiry).size(12.0).color(pal.muted));
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(theme::danger_button(pal, "Đăng xuất")).clicked() {
                                logout = true;
                            }
                        });
                    });
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new("Đăng nhập bằng mã thiết bị, không cần nhập mật khẩu vào launcher.")
                                    .size(13.0)
                                    .color(pal.muted),
                            );
                            ui.label(
                                RichText::new("Tài khoản Ely.by dùng cho cả trò chơi và multiplayer.")
                                    .size(12.0)
                                    .color(pal.muted),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let busy = self.login.is_some();
                            if ui
                                .add_enabled(
                                    !busy,
                                    theme::accent_button(
                                        pal,
                                        if busy { "Đang đăng nhập..." } else { "Đăng nhập Ely.by" },
                                    ),
                                )
                                .clicked()
                            {
                                login = true;
                            }
                        });
                    });
                }
            }
        });
        if login {
            self.login_job(ctx);
        }
        if logout {
            self.logout();
        }
    }

    // ----------------------------------------------------------------- content

    pub fn content_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        theme::page_header(
            ui,
            pal,
            "Nội dung",
            "Mod, resource pack và shader được xác minh SHA-256 và chữ ký từ danh mục Horizon.",
        );

        let mut reload = false;
        ui.horizontal(|ui| {
            let discover = self.content_tab == ContentTab::Discover;
            if ui.selectable_label(discover, "Khám phá").clicked() {
                self.content_tab = ContentTab::Discover;
            }
            if ui
                .selectable_label(
                    self.content_tab == ContentTab::Installed,
                    format!("Đã cài ({})", self.installed_content.len()),
                )
                .clicked()
            {
                self.content_tab = ContentTab::Installed;
            }
            ui.separator();
            ui.label(
                RichText::new(format!(
                    "Instance: {}",
                    self.current_instance()
                        .map(|i| i.name.clone())
                        .unwrap_or_else(|| "—".into())
                ))
                .size(12.0)
                .color(pal.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Tải lại danh mục").clicked() {
                    reload = true;
                }
                if self.catalog_loaded {
                    if self.catalog_from_cache {
                        theme::pill(ui, pal, "Bản lưu ngoại tuyến", pal.warning);
                    } else {
                        theme::pill(ui, pal, &format!("{} mục", self.catalog.len()), pal.success);
                    }
                }
            });
        });
        if reload {
            self.load_catalog_job(ctx);
        }
        ui.add_space(8.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| match self.content_tab {
                ContentTab::Discover => self.content_discover(ui, ctx, pal),
                ContentTab::Installed => self.content_installed(ui, pal),
            });
    }

    fn content_discover(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.search)
                    .hint_text("Tìm theo tên, mô tả, tác giả...")
                    .desired_width(320.0),
            );
            egui::ComboBox::from_id_salt("kind-filter")
                .selected_text(match self.kind_filter.as_str() {
                    "mod" => "Mod",
                    "resourcepack" => "Resource pack",
                    "shader" => "Shader",
                    _ => "Tất cả loại",
                })
                .width(150.0)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.kind_filter, String::new(), "Tất cả loại");
                    ui.selectable_value(&mut self.kind_filter, "mod".into(), "Mod");
                    ui.selectable_value(
                        &mut self.kind_filter,
                        "resourcepack".into(),
                        "Resource pack",
                    );
                    ui.selectable_value(&mut self.kind_filter, "shader".into(), "Shader");
                });
            if !self.search.is_empty() && ui.button("Xóa tìm kiếm").clicked() {
                self.search.clear();
            }
        });
        ui.add_space(8.0);

        let loading_catalog = !self.catalog_loaded
            && self
                .tasks
                .iter()
                .any(|t| t.running && t.title == "Tải danh mục nội dung");
        if !self.catalog_loaded && loading_catalog {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Đang tải danh mục nội dung...").color(pal.muted));
            });
            return;
        }
        if !self.catalog_loaded {
            empty_state(
                ui,
                pal,
                "Chưa có danh mục",
                "Kiểm tra kết nối mạng rồi bấm “Tải lại danh mục”.",
            );
            return;
        }

        let needle = self.search.trim().to_lowercase();
        let kind = self.kind_filter.clone();
        let matches: Vec<&Project> = self
            .catalog
            .iter()
            .filter(|project| {
                if !kind.is_empty()
                    && catalog::content_kind(&project.kind).map(catalog::kind_key)
                        != Some(kind.as_str())
                {
                    return false;
                }
                if needle.is_empty() {
                    return true;
                }
                project.name.to_lowercase().contains(&needle)
                    || project.summary.to_lowercase().contains(&needle)
                    || project.id.to_lowercase().contains(&needle)
                    || project.description.to_lowercase().contains(&needle)
                    || project
                        .authors
                        .iter()
                        .any(|a| a.to_lowercase().contains(&needle))
            })
            .collect();
        let total = matches.len();
        let shown = total.min(100);
        ui.label(
            RichText::new(if total > shown {
                format!(
                    "Hiển thị {shown} / {total} mục phù hợp. Hãy thu hẹp bằng tìm kiếm hoặc bộ lọc."
                )
            } else {
                format!("{total} mục phù hợp.")
            })
            .size(12.0)
            .color(pal.muted),
        );
        ui.add_space(4.0);

        let mut install: Option<Project> = None;
        for project in matches.into_iter().take(100) {
            let Some(content_kind) = catalog::content_kind(&project.kind) else {
                continue;
            };
            let Some(version) = catalog::latest_version(project) else {
                continue;
            };
            let sha = version.file.sha256.trim().to_ascii_lowercase();
            let revoked = catalog::revoked_reason(&self.revoked, &project.id, &sha);
            let installed = self.installed_content.iter().any(|c| {
                c.id == project.id
                    || (c.kind == content_kind
                        && c.file.eq_ignore_ascii_case(version.file.name.trim()))
            });
            let signed = project
                .key
                .as_deref()
                .map(str::trim)
                .is_some_and(|k| !k.is_empty());

            egui::Frame::new()
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(14))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(util::short(&project.name, 48))
                                        .family(FontFamily::Name("SemiBold".into()))
                                        .size(15.0),
                                );
                                theme::pill(ui, pal, content_kind.label(), pal.accent);
                                if signed {
                                    theme::pill(ui, pal, "Có chữ ký", pal.success);
                                }
                                if installed {
                                    theme::pill(ui, pal, "Đã cài", pal.success);
                                }
                                if revoked.is_some() {
                                    theme::pill(ui, pal, "Đã thu hồi", pal.danger);
                                }
                            });
                            if !project.summary.trim().is_empty() {
                                ui.label(
                                    RichText::new(util::short(project.summary.trim(), 150))
                                        .size(12.5)
                                        .color(pal.muted),
                                );
                            }
                            let authors = if project.authors.is_empty() {
                                "ẩn danh".to_string()
                            } else {
                                util::short(&project.authors.join(", "), 40)
                            };
                            ui.label(
                                RichText::new(format!(
                                    "{} · bản {} · {} · {} lượt tải{}",
                                    authors,
                                    version.version,
                                    util::format_size(version.file.size),
                                    project.downloads,
                                    if version.game.trim().is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · game {}", version.game.trim())
                                    }
                                ))
                                .size(11.5)
                                .color(pal.muted),
                            );
                            if let Some(reason) = &revoked {
                                ui.label(
                                    RichText::new(format!("Thu hồi: {reason}"))
                                        .size(12.0)
                                        .color(pal.danger),
                                );
                            }
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(reason) = &revoked {
                                ui.add_enabled(false, egui::Button::new("Không thể cài"))
                                    .on_disabled_hover_text(reason.as_str());
                            } else if ui
                                .add(if installed {
                                    egui::Button::new("Cài lại")
                                } else {
                                    theme::accent_button(pal, "Cài đặt")
                                })
                                .clicked()
                            {
                                install = Some(project.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        if let Some(project) = install {
            self.install_project_job(ctx, project);
        }
    }

    fn content_installed(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        if self.installed_content.is_empty() {
            empty_state(
                ui,
                pal,
                "Chưa cài nội dung nào",
                "Chuyển sang tab “Khám phá” để thêm mod, resource pack hoặc shader vào instance này.",
            );
            return;
        }
        ui.label(
            RichText::new(format!(
                "{} mục trong instance {}",
                self.installed_content.len(),
                self.current_instance()
                    .map(|i| i.name.clone())
                    .unwrap_or_default()
            ))
            .size(12.0)
            .color(pal.muted),
        );
        ui.add_space(4.0);

        let mut toggle: Option<InstalledContent> = None;
        let mut remove: Option<InstalledContent> = None;
        for entry in self.installed_content.clone() {
            egui::Frame::new()
                .fill(pal.card)
                .stroke(Stroke::new(1.0, pal.border))
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let dot = if entry.enabled {
                            pal.success
                        } else {
                            pal.muted
                        };
                        crate::app::status_dot(ui, dot);
                        ui.vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(util::short(&entry.title, 46))
                                        .family(FontFamily::Name("SemiBold".into()))
                                        .size(14.5),
                                );
                                theme::pill(ui, pal, entry.kind.label(), pal.accent);
                                if entry.enabled {
                                    theme::pill(ui, pal, "Đang bật", pal.success);
                                } else {
                                    theme::pill(ui, pal, "Đang tắt", pal.muted);
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}{}",
                                    entry.file,
                                    util::format_size(entry.size),
                                    entry
                                        .version
                                        .as_deref()
                                        .map(|v| format!(" · bản {v}"))
                                        .unwrap_or_default()
                                ))
                                .size(11.5)
                                .color(pal.muted),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add(theme::danger_button(pal, "Xóa")).clicked() {
                                remove = Some(entry.clone());
                            }
                            let toggle_label = match (entry.kind, entry.enabled) {
                                (ContentKind::Mod, true) => "Tắt",
                                (ContentKind::Mod, false) => "Bật",
                                (_, true) => "Bỏ chọn",
                                (_, false) => "Chọn dùng",
                            };
                            if ui.button(toggle_label).clicked() {
                                toggle = Some(entry.clone());
                            }
                        });
                    });
                });
            ui.add_space(6.0);
        }

        if let Some(entry) = toggle {
            match catalog::set_enabled(&self.base, &self.active_instance, &entry, !entry.enabled) {
                Ok(()) => {
                    self.push_activity(
                        format!(
                            "Đã {} {}.",
                            if entry.enabled { "tắt" } else { "bật" },
                            entry.title
                        ),
                        false,
                    );
                    self.refresh_instance_lists();
                }
                Err(error) => self.set_notice(error, true),
            }
        }
        if let Some(entry) = remove {
            match catalog::remove_content(&self.base, &self.active_instance, &entry) {
                Ok(()) => {
                    self.push_activity(format!("Đã xóa {}.", entry.title), false);
                    self.refresh_instance_lists();
                }
                Err(error) => self.set_notice(error, true),
            }
        }
    }

    // ---------------------------------------------------------------- versions

    pub fn versions_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        theme::page_header(
            ui,
            pal,
            "Phiên bản",
            "Nightly cuộn từ GhastlyVN/horizon (bản Ely.by) và các bản phát hành theo ngày. Mọi bản tải về đều được xác minh chữ ký Ed25519.",
        );
        if !self.release_attempted {
            self.load_releases_job(ctx);
        }

        let mut install_nightly = false;
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(theme::accent_button(pal, "Cài / cập nhật Nightly mới nhất"))
                .clicked()
            {
                install_nightly = true;
            }
            if ui.button("Tải lại danh sách bản phát hành").clicked() {
                reload = true;
            }
            if self.release_loading {
                ui.spinner();
                ui.label(RichText::new("Đang tải...").size(12.0).color(pal.muted));
            }
        });
        if install_nightly {
            self.install_nightly_job(ctx);
        }
        if reload {
            self.load_releases_job(ctx);
        }
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                theme::section_label(ui, pal, &format!("Đã cài ({})", self.versions.len()));
                if self.versions.is_empty() {
                    empty_state(
                        ui,
                        pal,
                        "Chưa cài phiên bản nào",
                        "Bấm “Cài / cập nhật Nightly mới nhất” để tải bản dựng Ely.by mới nhất.",
                    );
                }
                let mut remove: Option<String> = None;
                for version in self.versions.clone() {
                    self.version_card(ui, pal, &version, &mut remove);
                }
                if let Some(id) = remove {
                    self.modal = Modal::ConfirmRemoveVersion(id);
                }

                ui.add_space(10.0);
                theme::section_label(ui, pal, "Bản phát hành có sẵn");
                let releases = self.release_list.clone();
                match &releases {
                    None => {
                        if self.release_loading {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new("Đang hỏi GitHub Releases...").color(pal.muted),
                                );
                            });
                        } else {
                            empty_state(
                                ui,
                                pal,
                                "Chưa tải được danh sách",
                                "Kiểm tra mạng hoặc proxy trong Cài đặt, rồi bấm “Tải lại danh sách bản phát hành”.",
                            );
                        }
                    }
                    Some(list) => {
                        let installed_ids: Vec<String> =
                            self.versions.iter().map(|v| v.meta.id.clone()).collect();
                        let mut install: Option<ReleaseInfo> = None;
                        for release in list.iter().take(20) {
                            let is_installed = installed_ids.iter().any(|id| id == &release.id);
                            egui::Frame::new()
                                .fill(pal.card)
                                .stroke(Stroke::new(1.0, pal.border))
                                .corner_radius(CornerRadius::same(12))
                                .inner_margin(Margin::same(12))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.horizontal_wrapped(|ui| {
                                                let title = if release.title.trim().is_empty() {
                                                    release.label.clone()
                                                } else {
                                                    release.title.clone()
                                                };
                                                ui.label(
                                                    RichText::new(util::short(&title, 46))
                                                        .family(FontFamily::Name("SemiBold".into()))
                                                        .size(14.0),
                                                );
                                                if release.tag == crate::versions::ROLLING_TAG {
                                                    theme::pill(ui, pal, "Nightly cuộn", pal.accent);
                                                }
                                                if is_installed {
                                                    theme::pill(ui, pal, "Đã cài", pal.success);
                                                }
                                            });
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} · {} · {}",
                                                    release.id,
                                                    release.date,
                                                    util::format_size(release.size)
                                                ))
                                                .size(11.5)
                                                .color(pal.muted),
                                            );
                                            if !release.notes.trim().is_empty() {
                                                ui.label(
                                                    RichText::new(util::short(
                                                        release.notes.trim(),
                                                        140,
                                                    ))
                                                    .size(12.0)
                                                    .color(pal.muted),
                                                );
                                            }
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if ui
                                                    .add_enabled(
                                                        !is_installed,
                                                        if is_installed {
                                                            egui::Button::new("Đã cài")
                                                        } else {
                                                            theme::accent_button(pal, "Cài")
                                                        },
                                                    )
                                                    .clicked()
                                                {
                                                    install = Some(release.clone());
                                                }
                                            },
                                        );
                                    });
                                });
                            ui.add_space(6.0);
                        }
                        if let Some(release) = install {
                            self.install_release_job(ctx, release);
                        }
                    }
                }
                ui.add_space(12.0);
            });
    }

    fn version_card(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        version: &InstalledVersion,
        remove: &mut Option<String>,
    ) {
        let meta = &version.meta;
        let prepared = prepare::is_prepared(version);
        let latest_nightly = self.versions.first().map(|v| v.meta.id.clone());
        let active_ids: Vec<String> = self
            .instances
            .iter()
            .filter_map(|i| i.version.clone())
            .collect();
        let pinned = active_ids.iter().any(|id| id == &meta.id)
            || (self.versions.len() == 1 && latest_nightly.as_deref() == Some(meta.id.as_str()));
        egui::Frame::new()
            .fill(pal.card)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(&meta.label)
                                    .family(FontFamily::Name("SemiBold".into()))
                                    .size(15.0),
                            );
                            if pinned {
                                theme::pill(ui, pal, "Đang dùng", pal.accent);
                            }
                            if meta.tag == crate::versions::ROLLING_TAG {
                                theme::pill(ui, pal, "Nightly cuộn", pal.accent);
                            }
                            if prepared {
                                theme::pill(ui, pal, "Đã chuẩn bị", pal.success);
                            } else {
                                theme::pill(ui, pal, "Chưa chuẩn bị", pal.warning);
                            }
                        });
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {} · {}",
                                meta.tag,
                                util::format_size(meta.size_bytes),
                                if meta.installed_at > 0 {
                                    format!("cài lúc {}", util::format_datetime(meta.installed_at))
                                } else {
                                    meta.date.clone()
                                },
                                util::short(&meta.sha256, 16)
                            ))
                            .size(11.5)
                            .color(pal.muted),
                        );
                        if !prepared {
                            ui.label(
                                RichText::new(
                                    "Lần chơi tới cần Minecraft Java gốc trên máy (hoặc thư mục .minecraft trong Cài đặt) để chuẩn bị tài nguyên.",
                                )
                                .size(12.0)
                                .color(pal.muted),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add(theme::danger_button(pal, "Xóa")).clicked() {
                            *remove = Some(meta.id.clone());
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }

    // ----------------------------------------------------------------- servers

    pub fn servers_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        theme::page_header(
            ui,
            pal,
            "Máy chủ",
            "Lưu server quen thuộc rồi vào thẳng bằng Quick Play (cần đăng nhập Ely.by).",
        );

        theme::card(pal).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.server_name)
                        .hint_text("Tên server")
                        .desired_width(200.0),
                );
                ui.add(
                    egui::TextEdit::singleline(&mut self.server_address)
                        .hint_text("play.example.org hoặc host:port")
                        .desired_width(280.0),
                );
                if ui.add(theme::accent_button(pal, "Thêm server")).clicked() {
                    self.add_server();
                }
            });
            ui.label(
                RichText::new("Chỉ chấp nhận địa chỉ host hoặc host:port (không có dấu cách, không có dấu /).")
                    .size(11.5)
                    .color(pal.muted),
            );
        });
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                theme::section_label(ui, pal, &format!("Đã lưu ({})", self.servers.len()));
                if self.servers.is_empty() {
                    empty_state(
                        ui,
                        pal,
                        "Chưa có server nào",
                        "Thêm server ở phía trên để vào nhanh mà không cần mở menu multiplayer.",
                    );
                    return;
                }
                let mut play: Option<String> = None;
                let mut toggle_fav: Option<String> = None;
                let mut remove: Option<String> = None;
                for server in self.servers.clone() {
                    egui::Frame::new()
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new(&server.name)
                                                .family(FontFamily::Name("SemiBold".into()))
                                                .size(15.0),
                                        );
                                        if server.favorite {
                                            theme::pill(ui, pal, "Yêu thích", pal.warning);
                                        }
                                    });
                                    ui.label(
                                        RichText::new(format!(
                                            "{}{}",
                                            server.address,
                                            if server.note.trim().is_empty() {
                                                String::new()
                                            } else {
                                                format!(" · {}", util::short(&server.note, 60))
                                            }
                                        ))
                                        .size(12.0)
                                        .color(pal.muted),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.add(theme::danger_button(pal, "Xóa")).clicked() {
                                            remove = Some(server.id.clone());
                                        }
                                        if ui.add(theme::accent_button(pal, "Chơi")).clicked() {
                                            play = Some(server.address.clone());
                                        }
                                        if ui
                                            .button(if server.favorite {
                                                "Bỏ thích"
                                            } else {
                                                "Yêu thích"
                                            })
                                            .clicked()
                                        {
                                            toggle_fav = Some(server.id.clone());
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(6.0);
                }
                if let Some(id) = toggle_fav {
                    if let Some(server) = self.servers.iter_mut().find(|s| s.id == id) {
                        server.favorite = !server.favorite;
                    }
                    self.save_servers_now();
                }
                if let Some(id) = remove {
                    self.servers.retain(|s| s.id != id);
                    self.save_servers_now();
                }
                if let Some(address) = play {
                    self.launch_game(ctx, Some(QuickPlay::Multiplayer(address)));
                }
            });
    }

    // ------------------------------------------------------------------ worlds

    pub fn worlds_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, pal: &Palette) {
        let instance_name = self
            .current_instance()
            .map(|i| i.name.clone())
            .unwrap_or_else(|| "—".into());
        theme::page_header(
            ui,
            pal,
            "Thế giới",
            &format!(
                "Thế giới đã lưu của instance {instance_name}. Sao lưu tạo tệp ZIP trong thư mục dữ liệu."
            ),
        );

        let saves = worlds::saves_dir(&self.base, &self.active_instance);
        let mut open_saves = false;
        let mut refresh = false;
        let mut play: Option<String> = None;
        let mut backup: Option<String> = None;

        ui.horizontal_wrapped(|ui| {
            if ui.button("Làm mới danh sách").clicked() {
                refresh = true;
            }
            if ui.button("Mở thư mục saves").clicked() {
                open_saves = true;
            }
            if ui.button("Mở thư mục sao lưu").clicked() {
                store::open_folder(&store::backups_dir(&self.base));
            }
            ui.label(
                RichText::new(if self.account.is_some() {
                    format!(
                        "Chơi trực tiếp bằng Quick Play · {} thế giới",
                        self.worlds.len()
                    )
                } else {
                    "Cần đăng nhập Ely.by để chơi thế giới".into()
                })
                .size(12.0)
                .color(pal.muted),
            );
        });
        ui.add_space(8.0);
        if open_saves {
            store::open_folder(&saves);
        }
        if refresh {
            self.refresh_instance_lists();
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if self.worlds.is_empty() {
                    empty_state(
                        ui,
                        pal,
                        "Chưa có thế giới nào",
                        "Vào game, tạo thế giới mới rồi quay lại đây để chơi nhanh hoặc sao lưu ZIP.",
                    );
                    return;
                }
                for world in self.worlds.clone() {
                    self.world_card(ui, pal, &world, &mut play, &mut backup);
                }
                if let Some(folder) = play {
                    self.launch_game(ctx, Some(QuickPlay::Singleplayer(folder)));
                }
                if let Some(folder) = backup {
                    self.backup_world_job(ctx, folder);
                }
            });
    }

    fn world_card(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        world: &WorldInfo,
        play: &mut Option<String>,
        backup: &mut Option<String>,
    ) {
        egui::Frame::new()
            .fill(pal.card)
            .stroke(Stroke::new(1.0, pal.border))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(Margin::same(14))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(util::short(&world.name, 60))
                                .family(FontFamily::Name("SemiBold".into()))
                                .size(15.0),
                        );
                        ui.label(
                            RichText::new(format!(
                                "{} · sửa lần cuối {}{}",
                                util::format_size(world.size_bytes),
                                if world.modified > 0 {
                                    util::format_datetime(world.modified)
                                } else {
                                    "không rõ".into()
                                },
                                world
                                    .version
                                    .as_deref()
                                    .map(|v| format!(" · {v}"))
                                    .unwrap_or_default()
                            ))
                            .size(11.5)
                            .color(pal.muted),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Sao lưu ZIP").clicked() {
                            *backup = Some(world.folder.clone());
                        }
                        if ui
                            .add_enabled(
                                worlds::playable_folder(&world.folder),
                                theme::accent_button(pal, "Chơi"),
                            )
                            .clicked()
                        {
                            *play = Some(world.folder.clone());
                        }
                    });
                });
            });
        ui.add_space(6.0);
    }

    // ------------------------------------------------------------------- tasks

    pub fn tasks_page(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, pal: &Palette) {
        theme::page_header(
            ui,
            pal,
            "Tác vụ",
            "Tiến trình tải, kiểm tra chữ ký, chuẩn bị tài nguyên và nhật ký hoạt động.",
        );
        let running_count = self.tasks.iter().filter(|t| t.running).count();
        let mut cancel: Option<u64> = None;
        let mut clear = false;
        let mut copy_log = false;
        ui.horizontal(|ui| {
            theme::pill(
                ui,
                pal,
                &format!("{} đang chạy", running_count),
                if running_count > 0 {
                    pal.accent
                } else {
                    pal.muted
                },
            );
            theme::pill(ui, pal, &format!("{} tác vụ", self.tasks.len()), pal.muted);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add_enabled(
                        self.tasks.iter().any(|t| !t.running),
                        egui::Button::new("Xóa tác vụ đã xong"),
                    )
                    .clicked()
                {
                    clear = true;
                }
            });
        });

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if self.tasks.is_empty() {
                    empty_state(
                        ui,
                        pal,
                        "Chưa có tác vụ nào",
                        "Các thao tác tải phiên bản, cài nội dung hay vào game sẽ hiện ở đây.",
                    );
                }
                for task in &self.tasks {
                    egui::Frame::new()
                        .fill(pal.card)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                if task.running {
                                    ui.spinner();
                                } else if task.failed {
                                    crate::app::status_dot(ui, pal.danger);
                                } else {
                                    crate::app::status_dot(ui, pal.success);
                                }
                                ui.vertical(|ui| {
                                    ui.label(theme::semibold(&task.title));
                                    ui.label(
                                        RichText::new(util::short(&task.status, 160))
                                            .size(12.0)
                                            .color(if task.failed {
                                                pal.danger
                                            } else {
                                                pal.muted
                                            }),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if task.running && ui.small_button("Hủy").clicked() {
                                            cancel = Some(task.id);
                                        }
                                    },
                                );
                            });
                            if let Some(frac) = task.frac {
                                ui.add(
                                    egui::ProgressBar::new(frac.clamp(0.0, 1.0))
                                        .desired_width(ui.available_width())
                                        .fill(pal.accent)
                                        .animate(task.running),
                                );
                            }
                        });
                    ui.add_space(6.0);
                }

                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    theme::section_label(ui, pal, "Nhật ký hoạt động");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !self.activity.is_empty()
                            && ui.small_button("Sao chép nhật ký").clicked()
                        {
                            copy_log = true;
                        }
                    });
                });
                if self.activity.is_empty() {
                    ui.label(
                        RichText::new("Chưa có hoạt động nào.")
                            .size(12.0)
                            .color(pal.muted),
                    );
                } else {
                    egui::Frame::new()
                        .fill(pal.input_bg)
                        .stroke(Stroke::new(1.0, pal.border))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for line in &self.activity {
                                ui.label(
                                    RichText::new(line).monospace().size(12.0).color(pal.muted),
                                );
                            }
                        });
                }
                ui.add_space(12.0);
            });

        if let Some(id) = cancel {
            self.cancel_task(id);
        }
        if clear {
            self.tasks.retain(|t| t.running);
        }
        if copy_log {
            _ctx.copy_text(self.activity.join("\n"));
        }
    }

    // ---------------------------------------------------------------- settings

    pub fn settings_page(&mut self, ui: &mut egui::Ui, _ctx: &egui::Context, pal: &Palette) {
        theme::page_header(
            ui,
            pal,
            "Cài đặt",
            "Thay đổi được lưu ngay. Giao diện dùng font Be Vietnam Pro đi kèm để hiển thị tiếng Việt chuẩn.",
        );
        let mut open_data = false;
        let mut open_logs = false;
        let mut open_instance = false;

        egui::ScrollArea::vertical()
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                if let Some(error) = &self.settings_error {
                    ui.label(
                        RichText::new(format!("Không lưu được cài đặt: {error}")).color(pal.danger),
                    );
                    ui.add_space(6.0);
                }

                theme::section_label(ui, pal, "Giao diện");
                theme::card(pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label("Chủ đề");
                        let dark = self.settings.theme != "light";
                        if ui.selectable_label(dark, "Tối").clicked() {
                            self.settings.theme = "dark".into();
                        }
                        if ui.selectable_label(!dark, "Sáng").clicked() {
                            self.settings.theme = "light".into();
                        }
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Màu nhấn");
                        for hex in COLOR_PRESETS {
                            let color = theme::parse_hex_color(hex);
                            let selected = self.settings.accent.eq_ignore_ascii_case(hex);
                            let button = egui::Button::new("")
                                .fill(color)
                                .min_size(egui::vec2(28.0, 28.0))
                                .corner_radius(CornerRadius::same(14))
                                .stroke(Stroke::new(
                                    if selected { 2.5 } else { 1.0 },
                                    if selected { pal.text } else { pal.border },
                                ));
                            if ui.add(button).clicked() {
                                self.settings.accent = hex.into();
                            }
                        }
                        ui.add_space(6.0);
                        ui.label("Hex #");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.accent)
                                .char_limit(6)
                                .desired_width(74.0),
                        );
                        if models::is_hex_color(&self.settings.accent) {
                            let (rect, _) = ui.allocate_exact_size(
                                egui::vec2(22.0, 22.0),
                                egui::Sense::hover(),
                            );
                            ui.painter().rect_filled(
                                rect,
                                CornerRadius::same(6),
                                theme::parse_hex_color(&self.settings.accent),
                            );
                        } else {
                            ui.label(
                                RichText::new("Cần đúng 6 ký tự hex (0-9, A-F)").size(11.5).color(pal.danger),
                            );
                        }
                    });
                    ui.label(
                        RichText::new("Màu chữ trên nút được chọn tự động theo độ sáng của màu nhấn.")
                            .size(11.5)
                            .color(pal.muted),
                    );
                });
                ui.add_space(10.0);

                theme::section_label(ui, pal, "Cửa sổ trò chơi");
                theme::card(pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Chiều rộng");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.game_width)
                                .range(640..=7680)
                                .speed(16),
                        );
                        ui.label("Chiều cao");
                        ui.add(
                            egui::DragValue::new(&mut self.settings.game_height)
                                .range(480..=4320)
                                .speed(16),
                        );
                        ui.checkbox(&mut self.settings.fullscreen, "Toàn màn hình");
                    });
                    ui.label(
                        RichText::new("Kích thước cửa sổ game được truyền qua Launch API ở lần chơi kế tiếp.")
                            .size(11.5)
                            .color(pal.muted),
                    );
                });
                ui.add_space(10.0);

                theme::section_label(ui, pal, "Minecraft & chuẩn bị tài nguyên");
                theme::card(pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.minecraft_dir)
                                .hint_text("Tự động: %APPDATA%\\.minecraft")
                                .desired_width(440.0),
                        );
                        if ui.button("Chọn theo mặc định").clicked() {
                            if let Some(dir) = store::default_minecraft_dir() {
                                self.settings.minecraft_dir = dir.to_string_lossy().into_owned();
                            } else {
                                self.settings.minecraft_dir.clear();
                            }
                        }
                        if ui.button("Để trống = tự động").clicked() {
                            self.settings.minecraft_dir.clear();
                        }
                    });
                    let resolved = store::resolve_minecraft_dir(&self.settings.minecraft_dir);
                    match &resolved {
                        Some(dir) => {
                            ui.label(
                                RichText::new(format!("Sẽ dùng: {}", dir.display()))
                                    .size(12.0)
                                    .color(pal.success),
                            );
                            let has_versions = dir.join("versions").is_dir();
                            if !has_versions {
                                ui.label(
                                    RichText::new("Thư mục này chưa có versions/ — horizon-prepare cần bản cài Minecraft Java gốc.")
                                        .size(11.5)
                                        .color(pal.warning),
                                );
                            }
                        }
                        None => {
                            ui.label(
                                RichText::new("Không tìm thấy thư mục Minecraft hợp lệ. Hãy cài Minecraft Java gốc hoặc nhập đúng đường dẫn.")
                                    .size(12.0)
                                    .color(pal.warning),
                            );
                        }
                    }
                    ui.label(
                        RichText::new("Launcher chỉ đọc và dùng công cụ horizon-prepare để tạo tài nguyên; không tải game jar từ nguồn lạ.")
                            .size(11.5)
                            .color(pal.muted),
                    );
                });
                ui.add_space(10.0);

                theme::section_label(ui, pal, "Mạng");
                theme::card(pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Proxy HTTP(S)");
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.proxy)
                                .hint_text("Để trống = không dùng, ví dụ http://127.0.0.1:7890")
                                .desired_width(440.0),
                        );
                    });
                    ui.label(
                        RichText::new("Áp dụng cho lần tải danh mục, phiên bản, nội dung và đăng nhập kế tiếp. Không truyền cho game.")
                            .size(11.5)
                            .color(pal.muted),
                    );
                });
                ui.add_space(10.0);

                theme::section_label(ui, pal, "Thư mục");
                theme::card(pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("Dữ liệu launcher: {}", self.base.display()))
                            .size(12.0)
                            .color(pal.muted),
                    );
                    ui.label(
                        RichText::new(format!(
                            "Instance đang chọn: {}",
                            store::instance_dir(&self.base, &self.active_instance).display()
                        ))
                        .size(12.0)
                        .color(pal.muted),
                    );
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Mở thư mục dữ liệu").clicked() {
                            open_data = true;
                        }
                        if ui.button("Mở logs").clicked() {
                            open_logs = true;
                        }
                        if ui.button("Mở thư mục instance").clicked() {
                            open_instance = true;
                        }
                    });
                });
                ui.add_space(10.0);

                theme::section_label(ui, pal, "Giới thiệu");
                theme::card(pal).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(
                        RichText::new(format!("{} v{} · giấy phép MIT", models::APP_NAME, models::APP_VERSION))
                            .family(FontFamily::Name("SemiBold".into())),
                    );
                    ui.label(
                        RichText::new("Launcher viết mới bằng Rust + egui, tham khảo các bản Ely.by của GhastlyVN và Horizon upstream.")
                            .size(12.5)
                            .color(pal.muted),
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.hyperlink_to(
                            "GhastlyVN/horizon",
                            "https://github.com/GhastlyVN/horizon",
                        );
                        ui.separator();
                        ui.hyperlink_to(
                            "horizon-rust/horizon",
                            "https://github.com/horizon-rust/horizon",
                        );
                        ui.separator();
                        ui.hyperlink_to(
                            "Danh mục nội dung",
                            "https://horizon-rust.github.io/horizon-mods/index.json",
                        );
                    });
                });
                ui.add_space(12.0);
            });

        if open_data {
            store::open_folder(&self.base);
        }
        if open_logs {
            store::open_folder(&store::logs_dir(&self.base));
        }
        if open_instance {
            store::open_folder(&store::instance_dir(&self.base, &self.active_instance));
        }
    }
}
