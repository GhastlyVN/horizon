//! Application state, background job orchestration and modal dialogs.

use crate::launch::{self, QuickPlay};
use crate::models::{
    Account, InstalledContent, InstalledVersion, Instance, Outcome, Project, ReleaseInfo, Revoked,
    ServerEntry, Settings, WorldInfo, now_unix,
};
use crate::store;
use crate::tasks::{self, Event, Job};
use crate::theme::{self, Palette};
use crate::util;
use crate::{auth, catalog, net, prepare, versions, worlds};
use eframe::egui::{self, Color32, CornerRadius, FontFamily, Margin, RichText, Stroke};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Home,
    Content,
    Versions,
    Servers,
    Worlds,
    Tasks,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContentTab {
    Discover,
    Installed,
}

pub struct TaskRow {
    pub id: u64,
    pub title: String,
    pub status: String,
    pub frac: Option<f32>,
    pub running: bool,
    pub failed: bool,
    pub cancel: Arc<AtomicBool>,
}

pub struct LoginView {
    pub task_id: u64,
    pub user_code: String,
    pub verification_uri: String,
    pub error: Option<String>,
}

pub enum Modal {
    None,
    InstanceForm {
        editing: Option<String>,
        draft: Instance,
        error: String,
    },
    ConfirmDeleteInstance(String),
    ConfirmRemoveVersion(String),
}

pub const COLOR_PRESETS: [&str; 6] = ["7C5CFF", "22C55E", "F59E0B", "EC4899", "38BDF8", "F43F5E"];

pub struct App {
    pub base: PathBuf,
    pub settings: Settings,
    pub saved_settings: Settings,
    pub settings_error: Option<String>,
    pub instances: Vec<Instance>,
    pub active_instance: String,
    pub servers: Vec<ServerEntry>,
    pub versions: Vec<InstalledVersion>,
    pub account: Option<Account>,
    pub catalog: Vec<Project>,
    pub catalog_loaded: bool,
    pub catalog_from_cache: bool,
    pub revoked: Vec<Revoked>,
    pub installed_content: Vec<InstalledContent>,
    pub worlds: Vec<WorldInfo>,
    pub page: Page,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    pub next_task: u64,
    pub tasks: Vec<TaskRow>,
    pub activity: Vec<String>,
    booted: bool,
    applied_theme: (String, String),
    pub palette: Palette,
    pub content_tab: ContentTab,
    pub search: String,
    pub kind_filter: String,
    pub server_name: String,
    pub server_address: String,
    pub release_list: Option<Vec<ReleaseInfo>>,
    pub release_loading: bool,
    pub release_attempted: bool,
    release_task: Option<u64>,
    pub modal: Modal,
    pub login: Option<LoginView>,
    pub running_instance: Option<String>,
    pub notice: Option<(String, bool)>,
}

fn outcome_note(outcome: &Outcome) -> String {
    match outcome {
        Outcome::DeviceCode { .. } => "Đang chờ xác nhận đăng nhập...".into(),
        Outcome::Releases(list) => format!("Đã tải {} bản phát hành.", list.len()),
        Outcome::VersionInstalled { label, .. } => format!("Đã cài {label}."),
        Outcome::VersionRemoved { version_id } => format!("Đã xóa phiên bản {version_id}."),
        Outcome::SignedIn(account) => format!("Đã đăng nhập Ely.by: {}.", account.name),
        Outcome::Refreshed(account) => format!("Phiên Ely.by đã làm mới: {}.", account.name),
        Outcome::SignedOut => "Đã đăng xuất.".into(),
        Outcome::Prepared { version_id } => format!("Đã chuẩn bị {version_id}."),
        Outcome::GameStarted { .. } => "Game đang chạy.".into(),
        Outcome::GameExited { .. } => "Game đã thoát.".into(),
        Outcome::CatalogLoaded { total, .. } => format!("Danh mục có {total} mục."),
        Outcome::ContentInstalled { title, .. } => format!("Đã cài {title}."),
        Outcome::WorldBackedUp { path } => format!("Đã sao lưu: {}", path.display()),
    }
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let base = store::data_dir();
        let _ = store::ensure_layout(&base);
        let settings = store::load_settings(&base);
        let instances = store::load_instances(&base);
        let active_instance = instances
            .first()
            .map(|i| i.id.clone())
            .unwrap_or_else(|| "default".into());
        let servers = store::load_servers(&base);
        let versions = versions::installed_versions(&base);
        let account = auth::load_summary(&base);
        let (tx, rx) = mpsc::channel();
        theme::install_fonts(&cc.egui_ctx);
        let palette = theme::palette(&settings);
        let mut app = Self {
            base,
            saved_settings: settings.clone(),
            settings,
            settings_error: None,
            instances,
            active_instance,
            servers,
            versions,
            account,
            catalog: Vec::new(),
            catalog_loaded: false,
            catalog_from_cache: false,
            revoked: Vec::new(),
            installed_content: Vec::new(),
            worlds: Vec::new(),
            page: Page::Home,
            tx,
            rx,
            next_task: 1,
            tasks: Vec::new(),
            activity: Vec::new(),
            booted: false,
            applied_theme: (String::new(), String::new()),
            palette,
            content_tab: ContentTab::Discover,
            search: String::new(),
            kind_filter: String::new(),
            server_name: String::new(),
            server_address: String::new(),
            release_list: None,
            release_loading: false,
            release_attempted: false,
            release_task: None,
            modal: Modal::None,
            login: None,
            running_instance: None,
            notice: None,
        };
        app.refresh_instance_lists();
        app
    }

    pub fn current_instance(&self) -> Option<&Instance> {
        self.instances.iter().find(|i| i.id == self.active_instance)
    }

    pub fn refresh_instance_lists(&mut self) {
        self.installed_content = catalog::installed_content(&self.base, &self.active_instance);
        self.worlds = worlds::list_worlds(&self.base, &self.active_instance);
    }

    pub fn refresh_versions(&mut self) {
        self.versions = versions::installed_versions(&self.base);
    }

    pub fn push_activity(&mut self, line: impl Into<String>, error: bool) {
        let mut text = line.into();
        if error && !text.starts_with("Lỗi") {
            text = format!("Lỗi: {text}");
        }
        self.activity.push(text);
        if self.activity.len() > 300 {
            let excess = self.activity.len() - 300;
            self.activity.drain(..excess);
        }
    }

    pub fn set_notice(&mut self, message: impl Into<String>, error: bool) {
        self.notice = Some((message.into(), error));
    }

    pub fn select_instance(&mut self, id: String) {
        if self.active_instance != id {
            self.active_instance = id;
            self.refresh_instance_lists();
        }
    }

    pub fn save_instances_now(&mut self) {
        if let Err(error) = store::save_instances(&self.base, &self.instances) {
            self.set_notice(format!("Không lưu được instance: {error}"), true);
        }
    }

    pub fn save_servers_now(&mut self) {
        if let Err(error) = store::save_servers(&self.base, &self.servers) {
            self.set_notice(format!("Không lưu được máy chủ: {error}"), true);
        }
    }

    pub fn start_job<F>(&mut self, ctx: &egui::Context, title: impl Into<String>, work: F)
    where
        F: FnOnce(&Job) -> Result<Outcome, String> + Send + 'static,
    {
        let id = self.next_task;
        self.next_task += 1;
        let cancel = Arc::new(AtomicBool::new(false));
        self.tasks.insert(
            0,
            TaskRow {
                id,
                title: title.into(),
                status: "Đang chờ...".into(),
                frac: None,
                running: true,
                failed: false,
                cancel: cancel.clone(),
            },
        );
        if self.tasks.len() > 60 {
            self.tasks.truncate(60);
        }
        tasks::spawn(ctx, self.tx.clone(), id, cancel, work);
    }

    pub fn cancel_task(&mut self, id: u64) {
        if let Some(task) = self.tasks.iter_mut().find(|t| t.id == id && t.running) {
            task.cancel.store(true, Ordering::SeqCst);
            task.status = "Đang hủy...".into();
        }
    }

    pub fn load_catalog_job(&mut self, ctx: &egui::Context) {
        let base = self.base.clone();
        let proxy = self.settings.proxy.clone();
        self.start_job(ctx, "Tải danh mục nội dung", move |job| {
            let agent = net::agent(&proxy)?;
            job.progress("Đang tải danh mục từ horizon-rust.github.io...", None);
            let (projects, revoked, from_cache) = catalog::load_catalog(&agent, &base)?;
            let total = projects.len();
            Ok(Outcome::CatalogLoaded {
                projects,
                revoked,
                total,
                from_cache,
            })
        });
    }

    pub fn load_releases_job(&mut self, ctx: &egui::Context) {
        if self.release_loading {
            return;
        }
        self.release_loading = true;
        self.release_attempted = true;
        let id = self.next_task;
        self.release_task = Some(id);
        let base = self.base.clone();
        let proxy = self.settings.proxy.clone();
        self.start_job(ctx, "Tải danh sách Nightly", move |job| {
            let agent = net::agent(&proxy)?;
            job.progress("Đang hỏi GitHub Releases...", None);
            let (list, cached) = versions::list_releases(&agent, &base)?;
            if cached {
                job.progress("Đang dùng danh sách đã lưu (ngoại tuyến).", Some(1.0));
            }
            Ok(Outcome::Releases(list))
        });
    }

    pub fn install_nightly_job(&mut self, ctx: &egui::Context) {
        let base = self.base.clone();
        let proxy = self.settings.proxy.clone();
        self.start_job(ctx, "Cài Nightly mới nhất", move |job| {
            let agent = net::agent(&proxy)?;
            let meta = versions::install_tag(
                job,
                &agent,
                &base,
                versions::ROLLING_TAG,
                "Nightly mới nhất",
            )?;
            Ok(Outcome::VersionInstalled {
                version_id: meta.id,
                label: meta.label,
            })
        });
    }

    pub fn install_release_job(&mut self, ctx: &egui::Context, release: ReleaseInfo) {
        let base = self.base.clone();
        let proxy = self.settings.proxy.clone();
        let title = format!("Cài {}", release.label);
        self.start_job(ctx, title, move |job| {
            let agent = net::agent(&proxy)?;
            let meta = versions::install_tag(job, &agent, &base, &release.tag, &release.label)?;
            Ok(Outcome::VersionInstalled {
                version_id: meta.id,
                label: meta.label,
            })
        });
    }

    pub fn remove_version_job(&mut self, ctx: &egui::Context, id: String) {
        let base = self.base.clone();
        let target = id.clone();
        self.start_job(ctx, format!("Xóa phiên bản {id}"), move |job| {
            job.progress("Đang xóa phiên bản...", None);
            versions::remove_version(&base, &target)?;
            Ok(Outcome::VersionRemoved { version_id: target })
        });
    }

    pub fn login_job(&mut self, ctx: &egui::Context) {
        self.login = None;
        let base = self.base.clone();
        let proxy = self.settings.proxy.clone();
        self.start_job(ctx, "Đăng nhập Ely.by", move |job| {
            let agent = net::agent(&proxy)?;
            let client_id = auth::client_id().ok_or("Bản launcher thiếu Ely.by client ID.")?;
            job.progress("Đang xin mã đăng nhập Ely.by...", None);
            let code = auth::request_device_code(&agent, &client_id)?;
            job.later(Outcome::DeviceCode {
                task_id: job.id,
                user_code: code.user_code.clone(),
                verification_uri: code.verification_uri.clone(),
            });
            job.progress("Đang chờ bạn xác nhận trên Ely.by...", None);
            let account =
                auth::wait_for_device_code(&agent, &client_id, &code, &|| job.cancelled())?;
            auth::save_account(&base, &account)?;
            Ok(Outcome::SignedIn(account.summary()))
        });
    }

    pub fn logout(&mut self) {
        match auth::clear_account(&self.base) {
            Ok(()) => {
                self.account = None;
                self.login = None;
                self.push_activity("Đã đăng xuất Ely.by.", false);
                self.set_notice("Đã đăng xuất.", false);
            }
            Err(error) => self.set_notice(error, true),
        }
    }

    pub fn launch_game(&mut self, ctx: &egui::Context, quick_play: Option<QuickPlay>) {
        if self.running_instance.is_some() {
            self.set_notice("Một game đang chạy. Hãy đóng game trước khi mở thêm.", true);
            return;
        }
        if self.account.is_none() {
            self.page = Page::Home;
            self.set_notice("Hãy đăng nhập Ely.by trước khi chơi.", true);
            return;
        }
        let Some(instance) = self.current_instance().cloned() else {
            self.set_notice("Chưa có instance nào.", true);
            return;
        };
        if let Some(QuickPlay::Multiplayer(address)) = &quick_play {
            if !util::valid_server_address(address) {
                self.set_notice("Địa chỉ server không hợp lệ.", true);
                return;
            }
        }
        if let Some(QuickPlay::Singleplayer(world)) = &quick_play {
            if !worlds::playable_folder(world) {
                self.set_notice("Tên thư mục thế giới không hợp lệ.", true);
                return;
            }
        }
        let version_id = instance
            .version
            .clone()
            .filter(|v| !v.is_empty())
            .or_else(|| self.versions.first().map(|v| v.meta.id.clone()))
            .unwrap_or_else(|| "nightly".into());
        if version_id != "nightly" && !self.versions.iter().any(|v| v.meta.id == version_id) {
            self.set_notice(
                format!("Phiên bản {version_id} chưa được cài. Hãy cài lại trong mục Phiên bản."),
                true,
            );
            return;
        }
        let base = self.base.clone();
        let settings = self.settings.clone();
        let proxy = settings.proxy.clone();
        let title = match &quick_play {
            Some(QuickPlay::Multiplayer(address)) => format!("Vào server {address}"),
            Some(QuickPlay::Singleplayer(world)) => format!("Chơi thế giới {world}"),
            None => format!("Chơi {}", instance.name),
        };
        self.start_job(ctx, title, move |job| {
            let agent = net::agent(&proxy)?;
            job.progress("Đang kiểm tra phiên Ely.by...", None);
            let before = auth::load_stored(&base).map(|a| a.expires_at).unwrap_or(0);
            let stored = auth::ensure_fresh(&base, &agent)?;
            if stored.expires_at != before {
                job.later(Outcome::Refreshed(stored.summary()));
            }
            job.progress("Đang chuẩn bị Horizon Nightly...", None);
            let version = if let Some(found) = versions::find_installed(&base, &version_id) {
                found
            } else if version_id == "nightly" {
                let meta = versions::install_tag(
                    job,
                    &agent,
                    &base,
                    versions::ROLLING_TAG,
                    "Nightly mới nhất",
                )?;
                job.later(Outcome::VersionInstalled {
                    version_id: meta.id.clone(),
                    label: meta.label.clone(),
                });
                versions::find_installed(&base, &meta.id)
                    .ok_or("Không tìm thấy bản Nightly vừa cài.")?
            } else {
                return Err(format!(
                    "Phiên bản {version_id} chưa được cài. Hãy cài trong mục Phiên bản."
                ));
            };
            let minecraft = store::resolve_minecraft_dir(&settings.minecraft_dir);
            prepare::prepare_version(job, &agent, &version, minecraft.as_deref())?;
            job.progress("Đang mở Horizon...", None);
            launch::launch(
                job,
                &base,
                &version,
                &instance,
                &stored,
                &settings,
                quick_play.as_ref(),
            )
        });
    }

    pub fn install_project_job(&mut self, ctx: &egui::Context, project: Project) {
        let active = self.active_instance.clone();
        let title = format!("Cài {}", project.name);
        let base = self.base.clone();
        let proxy = self.settings.proxy.clone();
        let revoked = self.revoked.clone();
        self.start_job(ctx, title, move |job| {
            let agent = net::agent(&proxy)?;
            catalog::install_content(job, &agent, &base, &active, &project, &revoked)
        });
    }

    pub fn backup_world_job(&mut self, ctx: &egui::Context, folder: String) {
        let base = self.base.clone();
        let active = self.active_instance.clone();
        let title = format!("Sao lưu thế giới {folder}");
        self.start_job(ctx, title, move |job| {
            job.progress("Đang nén thế giới thành ZIP...", None);
            let path = worlds::backup_world(&base, &active, &folder)?;
            Ok(Outcome::WorldBackedUp { path })
        });
    }

    pub fn commit_instance_form(&mut self, editing: Option<String>, mut draft: Instance) {
        draft.name = draft.name.trim().to_owned();
        if draft.name.is_empty() {
            return;
        }
        draft.group = draft.group.trim().to_owned();
        if draft.group.is_empty() {
            draft.group = "Cá nhân".into();
        }
        if !crate::models::is_hex_color(&draft.color) {
            draft.color = COLOR_PRESETS[0].into();
        }
        draft.color = draft.color.to_ascii_uppercase();
        draft.extra_args = draft.extra_args.trim().to_owned();
        if let Some(id) = editing {
            if let Some(slot) = self.instances.iter_mut().find(|i| i.id == id) {
                draft.id = id.clone();
                draft.created_at = slot.created_at;
                draft.last_played = slot.last_played;
                draft.play_seconds = slot.play_seconds;
                draft.version = slot.version.clone();
                *slot = draft;
            }
            self.push_activity(format!("Đã cập nhật instance {id}."), false);
        } else {
            let taken: Vec<String> = self.instances.iter().map(|i| i.id.clone()).collect();
            draft.id = util::unique_instance_id(&draft.name, &taken);
            draft.created_at = now_unix();
            draft.last_played = 0;
            draft.play_seconds = 0;
            draft.version = self.versions.first().map(|v| v.meta.id.clone());
            let id = draft.id.clone();
            self.instances.push(draft);
            self.active_instance = id.clone();
            self.push_activity(format!("Đã tạo instance {id}."), false);
        }
        self.save_instances_now();
        self.refresh_instance_lists();
    }

    pub fn delete_instance(&mut self, id: String) {
        if self.instances.len() <= 1 {
            self.set_notice("Không thể xóa instance duy nhất.", true);
            return;
        }
        let dir = store::instance_dir(&self.base, &id);
        if let Err(error) = fs::remove_dir_all(&dir) {
            if error.kind() != std::io::ErrorKind::NotFound {
                self.set_notice(
                    format!("Không xóa được thư mục instance (game đang chạy?): {error}"),
                    true,
                );
                return;
            }
        }
        self.instances.retain(|i| i.id != id);
        if self.active_instance == id {
            self.active_instance = self
                .instances
                .first()
                .map(|i| i.id.clone())
                .unwrap_or_else(|| "default".into());
        }
        self.save_instances_now();
        self.refresh_instance_lists();
        self.push_activity(format!("Đã xóa instance {id}."), false);
    }

    pub fn add_server(&mut self) {
        let name = self.server_name.trim().to_owned();
        let address = self.server_address.trim().to_owned();
        if name.is_empty() {
            self.set_notice("Hãy nhập tên server.", true);
            return;
        }
        if !util::valid_server_address(&address) {
            self.set_notice(
                "Địa chỉ server không hợp lệ. Dùng dạng host hoặc host:port.",
                true,
            );
            return;
        }
        if self
            .servers
            .iter()
            .any(|s| s.address.eq_ignore_ascii_case(&address))
        {
            self.set_notice("Server này đã có trong danh sách.", true);
            return;
        }
        let mut id = format!("srv-{}", now_unix());
        while self.servers.iter().any(|s| s.id == id) {
            id.push('x');
        }
        self.servers.push(ServerEntry {
            id,
            name,
            address,
            note: String::new(),
            favorite: false,
            last_played: 0,
        });
        self.server_name.clear();
        self.server_address.clear();
        self.save_servers_now();
    }

    fn drain_events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Progress { task, text, frac } => {
                    if let Some(row) = self.tasks.iter_mut().find(|t| t.id == task) {
                        row.status = text;
                        row.frac = frac;
                    }
                }
                Event::Later(outcome) => self.apply_outcome(outcome),
                Event::Failed { task, message } => {
                    if let Some(row) = self.tasks.iter_mut().find(|t| t.id == task) {
                        row.running = false;
                        row.failed = true;
                        row.status = format!("Lỗi: {message}");
                    }
                    if self.release_task == Some(task) {
                        self.release_task = None;
                        self.release_loading = false;
                    }
                    let cancelled = message == net::CANCELLED;
                    let login_matches = self.login.as_ref().is_some_and(|l| l.task_id == task);
                    if login_matches {
                        if cancelled {
                            self.login = None;
                        } else if let Some(login) = self.login.as_mut() {
                            login.error = Some(message.clone());
                        }
                    }
                    if cancelled {
                        self.push_activity("Đã hủy tác vụ.", false);
                        self.set_notice("Đã hủy.", false);
                    } else {
                        self.push_activity(format!("Lỗi: {message}"), true);
                        self.set_notice(format!("Lỗi: {message}"), true);
                    }
                }
                Event::Done { task, outcome } => {
                    let note = outcome_note(&outcome);
                    let title = self
                        .tasks
                        .iter()
                        .find(|t| t.id == task)
                        .map(|t| t.title.clone())
                        .unwrap_or_else(|| "Tác vụ".into());
                    if let Some(row) = self.tasks.iter_mut().find(|t| t.id == task) {
                        row.running = false;
                        row.failed = false;
                        row.status = note.clone();
                        if row.frac.is_some() {
                            row.frac = Some(1.0);
                        }
                    }
                    if self.release_task == Some(task) {
                        self.release_task = None;
                        self.release_loading = false;
                    }
                    if self.login.as_ref().is_some_and(|l| l.task_id == task)
                        && matches!(outcome, Outcome::SignedIn(_))
                    {
                        self.login = None;
                    }
                    self.apply_outcome(outcome);
                    self.push_activity(format!("{title}: {note}"), false);
                }
            }
        }
    }

    fn apply_outcome(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::DeviceCode {
                task_id,
                user_code,
                verification_uri,
            } => {
                self.login = Some(LoginView {
                    task_id,
                    user_code,
                    verification_uri,
                    error: None,
                });
            }
            Outcome::Releases(list) => {
                self.release_loading = false;
                self.release_list = Some(list);
            }
            Outcome::VersionInstalled { version_id, label } => {
                self.refresh_versions();
                let active = self.active_instance.clone();
                let mut changed = false;
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == active) {
                    if instance.version.is_none() {
                        instance.version = Some(version_id);
                        changed = true;
                    }
                }
                if changed {
                    self.save_instances_now();
                }
                self.set_notice(format!("Đã cài {label}."), false);
            }
            Outcome::VersionRemoved { version_id } => {
                self.refresh_versions();
                let active = self.active_instance.clone();
                let fallback = self.versions.first().map(|v| v.meta.id.clone());
                let mut changed = false;
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == active) {
                    if instance.version.as_deref() == Some(version_id.as_str()) {
                        instance.version = fallback;
                        changed = true;
                    }
                }
                if changed {
                    self.save_instances_now();
                }
            }
            Outcome::SignedIn(account) => {
                self.account = Some(account);
                self.login = None;
            }
            Outcome::Refreshed(account) => {
                self.account = Some(account);
            }
            Outcome::SignedOut => {
                self.account = None;
            }
            Outcome::Prepared { .. } => {}
            Outcome::GameStarted {
                instance_id,
                log_path,
                ..
            } => {
                self.running_instance = Some(instance_id);
                self.push_activity(
                    format!("Game đã khởi động · log: {}", log_path.display()),
                    false,
                );
            }
            Outcome::GameExited {
                instance_id,
                code,
                seconds,
                log_path,
            } => {
                self.running_instance = None;
                if let Some(instance) = self.instances.iter_mut().find(|i| i.id == instance_id) {
                    instance.last_played = now_unix();
                    instance.play_seconds = instance.play_seconds.saturating_add(seconds);
                }
                self.save_instances_now();
                let line = match code {
                    Some(0) => format!("Game đã thoát sau {}.", util::format_duration(seconds)),
                    Some(c) => format!(
                        "Game thoát với mã {c} sau {} (log: {}).",
                        util::format_duration(seconds),
                        log_path.display()
                    ),
                    None => format!(
                        "Game đã bị dừng sau {} (log: {}).",
                        util::format_duration(seconds),
                        log_path.display()
                    ),
                };
                let error = !matches!(code, Some(0));
                self.push_activity(line.clone(), error);
                self.set_notice(line, error);
            }
            Outcome::CatalogLoaded {
                projects,
                revoked,
                total: _,
                from_cache,
            } => {
                self.catalog = projects;
                self.revoked = revoked;
                self.catalog_loaded = true;
                self.catalog_from_cache = from_cache;
                let ids: Vec<String> = self.instances.iter().map(|i| i.id.clone()).collect();
                let mut messages = Vec::new();
                for id in ids {
                    messages.extend(catalog::apply_revocations(&self.base, &id, &self.revoked));
                }
                for message in messages {
                    self.push_activity(message.clone(), true);
                    self.set_notice(message, true);
                }
                self.refresh_instance_lists();
                if from_cache {
                    self.push_activity("Đang dùng danh mục đã lưu (ngoại tuyến).", false);
                }
            }
            Outcome::ContentInstalled {
                instance_id, title, ..
            } => {
                if instance_id == self.active_instance {
                    self.refresh_instance_lists();
                }
                self.set_notice(format!("Đã cài {title}."), false);
            }
            Outcome::WorldBackedUp { path } => {
                self.set_notice(format!("Đã sao lưu thế giới: {}", path.display()), false);
            }
        }
    }

    fn show_modals(&mut self, ctx: &egui::Context) {
        let p = self.palette;
        if let Some(mut login) = self.login.take() {
            let mut close = false;
            let mut retry = false;
            let resp = egui::Modal::new(egui::Id::new("modal-login")).show(ctx, |ui| {
                ui.set_width(430.0);
                ui.label(
                    RichText::new("Đăng nhập Ely.by")
                        .family(FontFamily::Name("Bold".into()))
                        .size(20.0),
                );
                ui.add_space(8.0);
                if let Some(error) = &login.error {
                    ui.label(
                        RichText::new(format!("Không thể đăng nhập: {error}")).color(p.danger),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::accent_button(&p, "Thử lại")).clicked() {
                            retry = true;
                            close = true;
                        }
                        if ui.button("Đóng").clicked() {
                            close = true;
                        }
                    });
                } else {
                    ui.label(
                        RichText::new(
                            "Mở trang Ely.by, đăng nhập rồi nhập mã bên dưới để cấp quyền cho launcher. Launcher không nhận mật khẩu của bạn.",
                        )
                        .color(p.muted),
                    );
                    ui.add_space(12.0);
                    egui::Frame::new()
                        .fill(p.input_bg)
                        .stroke(Stroke::new(1.0, p.border))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&login.user_code)
                                        .monospace()
                                        .size(30.0)
                                        .color(p.accent)
                                        .strong(),
                                );
                                if ui.button("Sao chép mã").clicked() {
                                    ui.ctx().copy_text(login.user_code.clone());
                                }
                            });
                            ui.label(
                                RichText::new(format!(
                                    "Trang xác nhận: {}",
                                    login.verification_uri
                                ))
                                .small()
                                .color(p.muted),
                            );
                        });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.hyperlink_to("Mở trang Ely.by", &login.verification_uri);
                        ui.spinner();
                        ui.label(RichText::new("Đang chờ bạn xác nhận...").color(p.muted));
                    });
                    ui.add_space(10.0);
                    if ui.button("Hủy").clicked() {
                        close = true;
                    }
                }
            });
            if resp.should_close() {
                close = true;
            }
            if close && !retry {
                self.cancel_task(login.task_id);
            }
            if !close {
                self.login = Some(login);
            } else if retry {
                self.login_job(ctx);
            }
        }

        let modal = std::mem::replace(&mut self.modal, Modal::None);
        match modal {
            Modal::None => {}
            Modal::InstanceForm {
                editing,
                mut draft,
                mut error,
            } => {
                let mut open = true;
                let mut submit = false;
                let title = if editing.is_some() {
                    "Sửa instance"
                } else {
                    "Instance mới"
                };
                let resp = egui::Modal::new(egui::Id::new("modal-instance")).show(ctx, |ui| {
                    ui.set_width(460.0);
                    ui.label(
                        RichText::new(title)
                            .family(FontFamily::Name("Bold".into()))
                            .size(20.0),
                    );
                    ui.add_space(10.0);
                    egui::Grid::new("instance-fields")
                        .num_columns(2)
                        .spacing([14.0, 10.0])
                        .show(ui, |ui| {
                            ui.label("Tên");
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.name)
                                    .hint_text("Ví dụ: Sinh tồn Ely.by")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Nhóm");
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.group)
                                    .hint_text("Cá nhân")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Giới hạn RAM (MB)");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut draft.memory_mb)
                                        .range(0..=65536)
                                        .speed(64),
                                );
                                ui.label(
                                    RichText::new("0 = không đặt giới hạn")
                                        .small()
                                        .color(p.muted),
                                );
                            });
                            ui.end_row();
                            ui.label("Tham số thêm");
                            ui.add(
                                egui::TextEdit::singleline(&mut draft.extra_args)
                                    .hint_text("--fullscreen --... (tùy chọn)")
                                    .desired_width(320.0),
                            );
                            ui.end_row();
                            ui.label("Màu");
                            ui.horizontal(|ui| {
                                for hex in COLOR_PRESETS {
                                    let color = theme::parse_hex_color(hex);
                                    let selected = draft.color.eq_ignore_ascii_case(hex);
                                    let button = egui::Button::new("")
                                        .fill(color)
                                        .min_size(egui::vec2(28.0, 28.0))
                                        .corner_radius(CornerRadius::same(14))
                                        .stroke(Stroke::new(
                                            if selected { 2.5 } else { 1.0 },
                                            if selected { p.text } else { p.border },
                                        ));
                                    if ui.add(button).clicked() {
                                        draft.color = hex.into();
                                    }
                                }
                            });
                            ui.end_row();
                        });
                    if !error.is_empty() {
                        ui.add_space(6.0);
                        ui.label(RichText::new(&error).color(p.danger));
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if ui.add(theme::accent_button(&p, "Lưu")).clicked() {
                            if draft.name.trim().is_empty() {
                                error = "Tên instance không được để trống.".into();
                            } else {
                                error.clear();
                                submit = true;
                            }
                        }
                        if ui.button("Hủy").clicked() {
                            open = false;
                        }
                    });
                });
                if resp.should_close() {
                    open = false;
                }
                if submit && error.is_empty() {
                    self.commit_instance_form(editing.clone(), draft.clone());
                    open = false;
                }
                if open {
                    self.modal = Modal::InstanceForm {
                        editing,
                        draft,
                        error,
                    };
                }
            }
            Modal::ConfirmDeleteInstance(id) => {
                let name = self
                    .instances
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| i.name.clone())
                    .unwrap_or_else(|| id.clone());
                let mut open = true;
                let mut confirm = false;
                let resp =
                    egui::Modal::new(egui::Id::new("modal-delete-instance")).show(ctx, |ui| {
                        ui.set_width(400.0);
                        ui.label(
                            RichText::new("Xóa instance?")
                                .family(FontFamily::Name("Bold".into()))
                                .size(20.0),
                        );
                        ui.add_space(8.0);
                        ui.label(format!(
                            "“{name}” cùng toàn bộ thế giới, nội dung và cài đặt bên trong sẽ bị xóa khỏi ổ đĩa. Không thể hoàn tác."
                        ));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(theme::danger_button(&p, "Xóa vĩnh viễn"))
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("Hủy").clicked() {
                                open = false;
                            }
                        });
                    });
                if resp.should_close() {
                    open = false;
                }
                if confirm {
                    self.delete_instance(id.clone());
                    open = false;
                }
                if open {
                    self.modal = Modal::ConfirmDeleteInstance(id);
                }
            }
            Modal::ConfirmRemoveVersion(id) => {
                let mut open = true;
                let mut confirm = false;
                let resp =
                    egui::Modal::new(egui::Id::new("modal-remove-version")).show(ctx, |ui| {
                        ui.set_width(400.0);
                        ui.label(
                            RichText::new("Xóa phiên bản?")
                                .family(FontFamily::Name("Bold".into()))
                                .size(20.0),
                        );
                        ui.add_space(8.0);
                        ui.label(format!(
                            "Bản “{id}” sẽ bị xóa khỏi máy. Instance và dữ liệu chơi không bị ảnh hưởng."
                        ));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if ui
                                .add(theme::danger_button(&p, "Xóa phiên bản"))
                                .clicked()
                            {
                                confirm = true;
                            }
                            if ui.button("Hủy").clicked() {
                                open = false;
                            }
                        });
                    });
                if resp.should_close() {
                    open = false;
                }
                if confirm {
                    self.remove_version_job(ctx, id.clone());
                    open = false;
                }
                if open {
                    self.modal = Modal::ConfirmRemoveVersion(id);
                }
            }
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();
        let p = theme::palette(&self.settings);
        self.palette = p;
        let theme_key = (self.settings.theme.clone(), self.settings.accent.clone());
        if self.applied_theme != theme_key {
            theme::apply_style(ctx, &p);
            self.applied_theme = theme_key;
        }
        if !self.booted {
            self.booted = true;
            self.load_catalog_job(ctx);
        }

        egui::SidePanel::left("nav")
            .resizable(false)
            .exact_width(214.0)
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::same(14)),
            )
            .show(ctx, |ui| self.sidebar(ui, ctx, &p));

        egui::TopBottomPanel::bottom("statusbar")
            .frame(
                egui::Frame::new()
                    .fill(p.panel)
                    .inner_margin(Margin::symmetric(16, 8)),
            )
            .show(ctx, |ui| self.status_bar(ui, &p));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.bg)
                    .inner_margin(Margin::symmetric(22, 16)),
            )
            .show(ctx, |ui| {
                if let Some((text, is_error)) = self.notice.clone() {
                    let color = if is_error { p.danger } else { p.success };
                    let mut dismiss = false;
                    egui::Frame::new()
                        .fill(color.gamma_multiply(0.14))
                        .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(text).color(color));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.small_button("Bỏ qua").clicked() {
                                            dismiss = true;
                                        }
                                    },
                                );
                            });
                        });
                    if dismiss {
                        self.notice = None;
                    }
                    ui.add_space(6.0);
                }
                match self.page {
                    Page::Home => self.home_page(ui, ctx, &p),
                    Page::Content => self.content_page(ui, ctx, &p),
                    Page::Versions => self.versions_page(ui, ctx, &p),
                    Page::Servers => self.servers_page(ui, ctx, &p),
                    Page::Worlds => self.worlds_page(ui, ctx, &p),
                    Page::Tasks => self.tasks_page(ui, ctx, &p),
                    Page::Settings => self.settings_page(ui, ctx, &p),
                }
            });

        self.show_modals(ctx);

        if self.settings != self.saved_settings {
            let clean = self.settings.clone().sanitized();
            if clean != self.saved_settings {
                match store::save_settings(&self.base, &clean) {
                    Ok(()) => {
                        self.saved_settings = clean;
                        self.settings_error = None;
                    }
                    Err(error) => self.settings_error = Some(error),
                }
            }
        }
    }
}

/// A dot used as a small status marker in the sidebar and status bar.
pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
}
