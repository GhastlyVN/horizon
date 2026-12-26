//! Asks once about each new version. "Later" is remembered for that version; the version lists
//! still download it by hand.

use super::*;

enum Offer {
    Game(String),
    Launcher(String),
}

impl Launcher {
    fn update_offer(&self) -> Option<Offer> {
        let new = |tag: &String| !self.settings.dismissed_updates.contains(tag);
        if matches!(self.self_update, SelfUpdate::Ready(_)) {
            if let Some(release) = self.updates.launcher.as_ref().filter(|r| new(&r.tag)) {
                return Some(Offer::Launcher(release.tag.clone()));
            }
        }
        // Not on a first start (nothing installed yet), nor while a download is under way, nor
        // when the player asked for new versions to install by themselves.
        if self.settings.auto_install()
            || self.installed.is_empty()
            || self.installing.is_some()
            || !self.install_queue.is_empty()
        {
            return None;
        }
        let release = self.updates.horizon.as_ref().filter(|r| new(&r.tag))?;
        Some(Offer::Game(release.tag.clone()))
    }

    fn dismiss_update(&mut self, tag: &str) {
        let tags = &mut self.settings.dismissed_updates;
        tags.push(tag.to_owned());
        // Only the latest ones can be offered again.
        let old = tags.len().saturating_sub(20);
        tags.drain(..old);
        self.save_settings();
    }

    pub(crate) fn update_popup(&mut self, cx: &mut Context<Self>) -> Option<Div> {
        let t = self.theme;
        let offer = self.update_offer()?;
        let (tag, what, launcher) = match offer {
            Offer::Game(tag) => (tag.clone(), tag, false),
            Offer::Launcher(tag) => (tag.clone(), tag, true),
        };
        let (later, now) = (tag.clone(), tag);
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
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
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _, cx| {
                                                this.dismiss_update(&later);
                                                cx.notify();
                                            },
                                        )),
                                )
                                .child(
                                    button("update-popup-now", tr("Update now"), Kind::Primary, &t)
                                        .on_click(cx.listener(
                                            move |this, _: &ClickEvent, _, cx| {
                                                if launcher {
                                                    this.apply_launcher_update(cx);
                                                } else {
                                                    // A failure shows where installs show theirs.
                                                    this.install_update();
                                                    this.settings
                                                        .dismissed_updates
                                                        .push(now.clone());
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
