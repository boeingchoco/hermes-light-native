use super::*;
use gpui_kit::component::{WindowExt as _, notification::Notification};
use hermes_client::screen::Pin;
use hermes_plugin_host::Declaration;
use std::time::Duration;

fn inspect(code: String) -> Option<Declaration> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let _worker = Worker::launch(&std::env::current_exe().ok()?, code, json!({"inspect":true}), move |frame| {
        let _ = tx.try_send(frame.declaration);
        false
    })
    .ok()?;
    rx.recv_timeout(Duration::from_secs(11)).ok()?
}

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
                let info = rt.spawn_blocking(move || inspect(copy)).await.ok()??;
                Some((pin, body, info))
            }
            .await;
            let _ = this.update_in(cx, |_, window, cx| {
                let Some((pin, body, info)) = result else {
                    window.push_notification(Notification::error(t("screen.download_failed")), cx);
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
                let enabled = info.enabled && info.id.as_deref() == Some(&pin.name);
                let detail = format!(
                    "{}\n{}\n{}\n{}\n{}\n{}",
                    pin.repo,
                    pin.sha,
                    pin.subdir,
                    ta("screen.bytes", body.len()),
                    ta("screen.declared", declared),
                    if enabled { t("screen.auto") } else { t("screen.off") }
                );
                let this = this.clone();
                dialogs::plugin_question(
                    ta("screen.review", &pin.name),
                    detail,
                    t("screen.install"),
                    window,
                    cx,
                    move |accepted, window, cx| {
                        if !accepted {
                            return;
                        }
                        let _ = this.update(cx, |s, cx| {
                            if source::install(&Env::get(cx).dir, &pin, &body, enabled).is_ok() {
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
