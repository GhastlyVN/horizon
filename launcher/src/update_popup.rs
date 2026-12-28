//! Asks once about each new version. "Later" is remembered for that version; the version lists
//! still download it by hand.

use super::*;

#[derive(Debug, PartialEq)]
enum Offer {
    Game(String),
    Launcher(String),
}

/// What to ask about. `launcher` is a downloaded launcher update; `game` a newer game build that
/// this launcher could download now (`None` on a first start or while one is downloading).
fn choose(launcher: Option<&str>, game: Option<&str>, dismissed: &[String]) -> Option<Offer> {
    let new = |tag: &&str| !dismissed.iter().any(|d| d == tag);
    launcher
        .filter(new)
        .map(|tag| Offer::Launcher(tag.to_owned()))
        .or_else(|| game.filter(new).map(|tag| Offer::Game(tag.to_owned())))
}

/// The popup's keyboard focus: kept inside it while it is open.
pub(crate) struct Focus {
    popup: FocusHandle,
    later: FocusHandle,
    now: FocusHandle,
}

impl Focus {
    pub(crate) fn new(cx: &mut Context<Launcher>) -> Self {
        Self {
            popup: cx.focus_handle(),
            later: cx.focus_handle().tab_stop(true),
            now: cx.focus_handle().tab_stop(true),
        }
    }
}

impl Launcher {
    fn update_offer(&self) -> Option<Offer> {
        let launcher = matches!(self.self_update, SelfUpdate::Ready(_))
            .then(|| self.updates.launcher.as_ref().map(|r| r.tag.as_str()))
            .flatten();
        // Not on a first start (nothing installed yet), nor while a download is under way, nor
        // when the player asked for new versions to install by themselves.
        let quiet = self.settings.auto_install()
            || self.installed.is_empty()
            || self.installing.is_some()
            || !self.install_queue.is_empty();
        let game = (!quiet)
            .then(|| self.updates.horizon.as_ref().map(|r| r.tag.as_str()))
            .flatten();
        choose(launcher, game, &self.settings.dismissed_updates)
    }

    fn dismiss_update(&mut self, tag: &str) {
        let tags = &mut self.settings.dismissed_updates;
        tags.push(tag.to_owned());
        // Only the latest ones can be offered again.
        let old = tags.len().saturating_sub(20);
        tags.drain(..old);
        self.save_settings();
    }

    pub(crate) fn update_popup(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let t = self.theme;
        let offer = self.update_offer()?;
        if !self.update_focus.popup.contains_focused(window, cx) {
            window.focus(&self.update_focus.popup, cx);
        }
        let (tag, what, launcher) = match offer {
            Offer::Game(tag) => (tag.clone(), tag, false),
            Offer::Launcher(tag) => (tag.clone(), tag, true),
        };
        let (later, escaped) = (tag.clone(), tag);
        Some(
            div()
                .track_focus(&self.update_focus.popup)
                .tab_group()
                .tab_stop(false)
                .absolute()
                .inset_0()
                .occlude()
                .capture_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                    match ev.keystroke.key.as_str() {
                        "escape" => this.dismiss_update(&escaped),
                        "tab" => {
                            KEYBOARD.store(true, Ordering::Relaxed);
                            let focus = &this.update_focus;
                            // Two buttons: Tab and Shift+Tab both go to the other one.
                            let next = if focus.later.is_focused(window) {
                                focus.now.clone()
                            } else {
                                focus.later.clone()
                            };
                            window.focus(&next, cx);
                        }
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                }))
                .flex()
                .items_center()
                .justify_center()
                .p(px(24.))
                .bg(crate::glass_ui::scrim())
                .child(
                    plate(&t)
                        .bg(t.surface)
                        .w(px(440.))
                        .max_w_full()
                        .p(px(24.))
                        .flex()
                        .flex_col()
                        .gap(px(14.))
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::BOLD)
                                .child(tr("A new version is available")),
                        )
                        .child(div().text_size(px(15.)).child(what))
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap(px(8.))
                                .child(
                                    button("update-popup-later", tr("Later"), Kind::Ghost, &t)
                                        .track_focus(&self.update_focus.later)
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _, cx| {
                                                this.dismiss_update(&later);
                                                cx.notify();
                                            },
                                        )),
                                )
                                .child(
                                    button("update-popup-now", tr("Update now"), Kind::Primary, &t)
                                        .track_focus(&self.update_focus.now)
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _, cx| {
                                                if launcher {
                                                    this.apply_launcher_update(cx);
                                                } else {
                                                    // The popup hides while it downloads, and
                                                    // asks again if the download fails.
                                                    this.install_update();
                                                }
                                                cx.notify();
                                            },
                                        )),
                                ),
                        ),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{choose, Offer};

    #[test]
    fn a_version_put_off_is_not_asked_about_again() {
        let off = vec!["v1".to_owned()];
        assert_eq!(choose(None, Some("v1"), &off), None);
        assert_eq!(
            choose(None, Some("v2"), &off),
            Some(Offer::Game("v2".into()))
        );
        assert_eq!(
            choose(Some("launcher@0.3.1"), Some("v2"), &off),
            Some(Offer::Launcher("launcher@0.3.1".into()))
        );
        // A put-off launcher update leaves the game's to be asked about.
        let off = vec!["launcher@0.3.1".to_owned()];
        assert_eq!(
            choose(Some("launcher@0.3.1"), Some("v2"), &off),
            Some(Offer::Game("v2".into()))
        );
    }
}
