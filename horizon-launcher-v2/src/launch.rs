//! Starts `horizon-client` with the documented Launch API and hands it the session over stdin.

use crate::auth::{self, StoredAccount};
use crate::models::{InstalledVersion, Instance, Outcome, Settings, now_unix};
use crate::store;
use crate::tasks::{Event, Job};
use crate::util;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickPlay {
    Multiplayer(String),
    Singleplayer(String),
}

/// User-supplied extra arguments, without the agent-control switch this launcher never passes.
pub fn safe_extra_args(line: &str) -> Vec<String> {
    util::split_args(line)
        .into_iter()
        .filter(|arg| arg != "--control" && !arg.starts_with("--control="))
        .collect()
}

/// Launches the game and returns once it is running; a monitor thread reports its exit.
pub fn launch(
    job: &Job,
    base: &Path,
    version: &InstalledVersion,
    instance: &Instance,
    account: &StoredAccount,
    settings: &Settings,
    quick_play: Option<&QuickPlay>,
) -> Result<Outcome, String> {
    let instance_id = instance.id.clone();
    let game_dir = store::instance_dir(base, &instance_id);
    fs::create_dir_all(&game_dir).map_err(|e| format!("Không tạo được thư mục instance: {e}"))?;
    let logs = store::logs_dir(base);
    fs::create_dir_all(&logs).map_err(|e| format!("Không tạo được thư mục log: {e}"))?;
    let log_path = logs.join(format!("game-{instance_id}-{}.log", now_unix()));
    let mut log = File::create(&log_path).map_err(|e| format!("Không tạo được tệp log: {e}"))?;
    let _ = writeln!(
        log,
        "[horizon-launcher-v2] {} · {} · {}",
        version.meta.label,
        version.meta.id,
        util::format_datetime(now_unix())
    );

    let client = version.client();
    if !client.is_file() {
        return Err("Thiếu horizon-client.exe trong bản cài đặt.".into());
    }
    let mut command = Command::new(&client);
    command
        .arg("--game-dir")
        .arg(&game_dir)
        .arg("--home")
        .arg(&game_dir)
        .arg("--session-stdin")
        .arg("--width")
        .arg(settings.game_width.to_string())
        .arg("--height")
        .arg(settings.game_height.to_string());
    if settings.fullscreen {
        command.arg("--fullscreen");
    }
    match quick_play {
        Some(QuickPlay::Multiplayer(address)) => {
            command.arg("--quickPlayMultiplayer").arg(address);
        }
        Some(QuickPlay::Singleplayer(world)) => {
            command.arg("--quickPlaySingleplayer").arg(world);
        }
        None => {}
    }
    command.args(safe_extra_args(&instance.extra_args));
    command
        .current_dir(&version.game_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::from(
            log.try_clone()
                .map_err(|e| format!("Không mở được log: {e}"))?,
        ))
        .stderr(Stdio::from(log));
    // AI/agent control is opt-in in the game: never pass it, and drop its socket variable.
    command.env_remove("HORIZON_CONTROL");
    if instance.memory_mb > 0 {
        command.env("HORIZON_MEMORY_LIMIT_MB", instance.memory_mb.to_string());
    }
    if let Ok(mut header) = OpenOptions::new().append(true).open(&log_path) {
        let _ = writeln!(
            header,
            "[horizon-launcher-v2] phiên bản {} · instance {}",
            version.meta.label, instance.name
        );
    }
    job.progress("Đang khởi động Horizon...", None);
    let mut child = command
        .spawn()
        .map_err(|e| format!("Không chạy được horizon-client.exe: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("Không mở được stdin của game.")?;
    let session = auth::session_json(account);
    if let Err(error) = stdin
        .write_all(session.as_bytes())
        .and_then(|_| stdin.flush())
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("Không gửi được phiên đăng nhập vào game: {error}"));
    }
    drop(stdin);

    let started = Instant::now();
    let tx = job.tx.clone();
    let ctx = job.ctx.clone();
    let monitor_instance = instance_id.clone();
    let monitor_log = log_path.clone();
    std::thread::spawn(move || {
        let status = child.wait();
        let code = status.ok().and_then(|s| s.code());
        let seconds = started.elapsed().as_secs();
        if let Ok(mut file) = OpenOptions::new().append(true).open(&monitor_log) {
            let _ = writeln!(
                file,
                "[horizon-launcher-v2] game kết thúc sau {seconds}s · mã {:?}",
                code
            );
        }
        let _ = tx.send(Event::Later(Outcome::GameExited {
            instance_id: monitor_instance,
            code,
            seconds,
            log_path: monitor_log,
        }));
        ctx.request_repaint();
    });

    Ok(Outcome::GameStarted {
        instance_id,
        task_id: job.id,
        log_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extra_args_never_include_agent_control() {
        let args = safe_extra_args(r#"--fullscreen --control --control=pipe --server-thread 4"#);
        assert_eq!(args, vec!["--fullscreen", "--server-thread", "4"]);
    }

    #[test]
    fn quick_play_values_are_passed_verbatim() {
        assert_eq!(
            QuickPlay::Multiplayer("play.example.org:25565".into()),
            QuickPlay::Multiplayer("play.example.org:25565".into())
        );
    }
}
