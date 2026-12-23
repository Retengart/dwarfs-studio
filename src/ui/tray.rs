use super::*;
use std::sync::mpsc::{self, SyncSender};

#[test]
fn tray_only_requests_navigation_and_coalesces_repeated_clicks() {
    use ksni::Tray;
    let (send, recv) = mpsc::sync_channel(1);
    let mut icon = MountIcon {
        send,
        label: "Mounts".into(),
    };
    icon.activate(0, 0);
    icon.activate(0, 0);
    assert_eq!(recv.try_iter().count(), 1);
    assert_eq!(icon.menu().len(), 1);
}

struct MountIcon {
    send: SyncSender<()>,
    label: String,
}

impl ksni::Tray for MountIcon {
    fn id(&self) -> String {
        "dwarfs-studio".into()
    }
    fn title(&self) -> String {
        "DwarFS Studio".into()
    }
    fn icon_name(&self) -> String {
        "io.github.Retengart.DwarfsStudio".into()
    }
    fn activate(&mut self, _: i32, _: i32) {
        let _ = self.send.try_send(());
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
            ksni::menu::StandardItem {
                label: self.label.clone(),
                activate: Box::new(|icon: &mut Self| icon.activate(0, 0)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

struct Service(ksni::blocking::Handle<MountIcon>);
impl Drop for Service {
    fn drop(&mut self) {
        drop(self.0.shutdown());
    }
}

impl Gui {
    pub(super) fn set_tray(&mut self, on: bool, w: &mut Window, cx: &mut Context<Self>) {
        use ksni::blocking::TrayMethods;
        self.tray = None;
        if !on {
            cx.notify();
            return;
        }
        let (send, recv) = mpsc::sync_channel(1);
        let icon = MountIcon {
            send,
            label: self.state.language.text(Key::MountedList).into(),
        };
        let executor = cx.background_executor().clone();
        let start = executor.spawn(async move { icon.spawn().map(Service) });
        self.tray = Some(cx.spawn_in(w, async move |weak, cx| {
            let handle = match start.await {
                Ok(h) => h,
                Err(error) => {
                    let _ = weak.update(cx, |g, cx| {
                        g.notice = Some(error.to_string());
                        g.tray = None;
                        cx.notify();
                    });
                    return;
                }
            };
            loop {
                executor.timer(Duration::from_millis(300)).await;
                if handle.0.is_closed() {
                    let _ = weak.update(cx, |g, cx| {
                        g.tray = None;
                        cx.notify();
                    });
                    break;
                }
                if recv.try_recv().is_ok()
                    && weak
                        .update_in(cx, |g, w, cx| {
                            w.activate_window();
                            if !g.locked() && g.confirm.is_none() {
                                if g.photo_fullscreen() {
                                    g.toggle_photo(w, cx);
                                }
                                g.navigate(Page::Mount, w, cx);
                            }
                        })
                        .is_err()
                {
                    break;
                }
            }
        }));
        cx.notify();
    }
}
