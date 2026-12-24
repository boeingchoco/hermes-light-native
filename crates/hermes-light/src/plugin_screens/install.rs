use super::*;
use gpui_kit::component::{WindowExt as _, notification::Notification};
use hermes_client::screen::Pin;
use hermes_plugin_host::inspect;

impl Screens {
    pub(crate) fn lookup(&self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        let client = self.server.read(cx).client.clone();
        cx.spawn_in(window, async move |this, cx| {
            let entry = client.find_plugin(&name).await;
            let _ = this.update_in(cx, |s, w, cx| {
                if let Ok(hermes_client::plugins::Lookup::Found(entry)) = entry
                    && entry.name == name
                {
                    s.review(crate::plugins::desktop::pin(&entry), w, cx);
                } else {
                    w.push_notification(Notification::error(t("screen.download_failed")), cx);
                }
            });
        })
        .detach()
    }

    /// Pin comes from the catalogue, never from the worker.
    pub fn review(&mut self, pin: Pin, window: &mut Window, cx: &mut Context<Self>) {
        let rt = Env::get(cx).rt.clone();
        let request = rt.spawn(async move {
            let body = pin.download().await.ok()?;
            Some((pin, body))
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = async {
                let (pin, body) = request.await.ok()??;
                let copy = body.clone();
                let info = rt.spawn_blocking(move || inspect(&std::env::current_exe().ok()?, copy)).await.ok()??;
                let name = local::name_for(&pin, info.id.as_deref());
                let app = this.read_with(cx, |_, cx| Env::get(cx).dir.clone()).ok()?;
                let free = move |name: &String| !local::is_taken(&app, desktop_home().as_deref(), name);
                let name = rt.spawn_blocking(move || name.filter(free)).await.ok()?;
                Some((pin, body, info, name))
            }
            .await;
            let _ = this.update_in(cx, |_, window, cx| {
                let Some((pin, body, info, name)) = result else {
                    window.push_notification(Notification::error(t("screen.download_failed")), cx);
                    return;
                };
                let Some(name) = name else {
                    let plain = |id: &String| id.len() <= 96 && id.bytes().all(|b| b.is_ascii_graphic());
                    let id = info.id.filter(plain).unwrap_or(pin.name);
                    window.push_notification(
                        Notification::error(ta("screen.name_refused", visible_line(&id))).autohide(false),
                        cx,
                    );
                    return;
                };
                let declared = match info.capabilities {
                    Some(list) if list.is_empty() => t("screen.none").to_owned(),
                    Some(list)
                        if list.len() <= 32
                            && list.iter().all(|v| v.len() <= 96 && v.bytes().all(|b| b.is_ascii_graphic())) =>
                    {
                        list.join(", ")
                    }
                    Some(_) => t("screen.unknown").to_owned(),
                    None => t("screen.unknown").to_owned(),
                };
                // Without a readable id it is unknown whether it starts under this name.
                let enabled = info.enabled && info.id.is_some();
                let renamed = if name == pin.name { String::new() } else { ta("screen.renamed", &name) + "\n" };
                let detail = format!(
                    "{}\n{}\n{}\n{}\n{}\n{renamed}{}",
                    pin.repo,
                    pin.sha,
                    pin.subdir,
                    ta("screen.bytes", body.len()),
                    ta("screen.declared", declared),
                    if enabled { t("screen.auto") } else { t("screen.off") }
                );
                let this = this.clone();
                dialogs::plugin_question(
                    ta("screen.review", visible_line(&pin.name)),
                    detail,
                    None,
                    t("screen.install"),
                    window,
                    cx,
                    move |accepted, window, cx| {
                        if !accepted {
                            return;
                        }
                        let _ = this.update(cx, |s, cx| {
                            if local::install(&Env::get(cx).dir, &pin, &name, &body, enabled).is_ok() {
                                s.reload(cx)
                            } else {
                                window.push_notification(Notification::error(t("screen.failed")), cx);
                            }
                        });
                    },
                );
            });
        })
        .detach();
    }
}
