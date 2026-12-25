//! Secrets the launcher takes from its environment. They are read once and removed from it
//! before anything else runs, so no child process (game, mods, compilers, tools) inherits them.

use std::collections::HashMap;
use std::sync::OnceLock;

/// Environment variables only the launcher itself may see.
pub const LAUNCHER_ONLY: [&str; 3] = [
    "HORIZON_GITHUB_TOKEN",
    "HORIZON_CURSEFORGE_API_KEY",
    "HORIZON_ELY_CLIENT_SECRET",
];

static TAKEN: OnceLock<HashMap<&'static str, String>> = OnceLock::new();

/// Call first thing in `main`, while the process has one thread.
pub fn take() {
    TAKEN.get_or_init(|| {
        LAUNCHER_ONLY
            .into_iter()
            .filter_map(|name| {
                let value = std::env::var(name).ok();
                std::env::remove_var(name);
                Some((name, value?))
            })
            .collect()
    });
}

/// The value [`take`] kept, else the environment's (a process that never called it: tests).
pub fn get(name: &str) -> Option<String> {
    match TAKEN.get() {
        Some(taken) => taken.get(name).cloned(),
        None => std::env::var(name).ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taken_secrets_leave_the_environment_and_stay_readable() {
        std::env::set_var("HORIZON_GITHUB_TOKEN", "test-token");
        take();
        assert!(std::env::var_os("HORIZON_GITHUB_TOKEN").is_none());
        assert_eq!(get("HORIZON_GITHUB_TOKEN").as_deref(), Some("test-token"));
        assert_eq!(get("HORIZON_CURSEFORGE_API_KEY"), None);
    }
}
