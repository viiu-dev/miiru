use std::path::PathBuf;

use ksni::{Icon, MenuItem, Status, ToolTip, Tray, TrayMethods};
use tokio::sync::mpsc::UnboundedSender;

const TRAY_ICON_32: &[u8] = include_bytes!("../assets/tray-icon-32.argb32");
const TRAY_ICON_64: &[u8] = include_bytes!("../assets/tray-icon-64.argb32");

#[derive(Debug)]
pub enum TrayAction {
    Open(Option<String>),
    Restart,
    Quit,
}

pub struct MiiruTray {
    actions: UnboundedSender<TrayAction>,
    status_label: String,
    icon_theme_path: String,
    fallback_pixmaps: Vec<Icon>,
}

impl MiiruTray {
    pub fn new(
        actions: UnboundedSender<TrayAction>,
        url: &str,
        icon_theme_path: Option<PathBuf>,
    ) -> Self {
        Self {
            actions,
            status_label: format!("Running — {url}"),
            icon_theme_path: icon_theme_path
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            fallback_pixmaps: vec![
                Icon {
                    width: 32,
                    height: 32,
                    data: TRAY_ICON_32.to_vec(),
                },
                Icon {
                    width: 64,
                    height: 64,
                    data: TRAY_ICON_64.to_vec(),
                },
            ],
        }
    }

    pub fn set_status_label(&mut self, label: impl Into<String>) {
        self.status_label = label.into();
    }

    pub async fn spawn_tray(self) -> Result<ksni::Handle<Self>, ksni::Error> {
        // assume_sni_available(true) keeps watching StatusNotifierWatcher if the
        // panel/tray starts slightly later or restarts, while still returning
        // Error::Dbus immediately if no D-Bus session bus exists at all.
        self.assume_sni_available(true).spawn().await
    }
}

impl Tray for MiiruTray {
    fn id(&self) -> String {
        "miiru".into()
    }

    fn title(&self) -> String {
        "Miiru".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::ApplicationStatus
    }

    fn status(&self) -> Status {
        // Always report Active so Wayland/X11 trays never hide the icon as Passive.
        Status::Active
    }

    fn icon_name(&self) -> String {
        "miiru".into()
    }

    fn icon_theme_path(&self) -> String {
        self.icon_theme_path.clone()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.fallback_pixmaps.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            icon_name: "miiru".into(),
            icon_pixmap: Vec::new(),
            title: "Miiru".into(),
            description: self.status_label.clone(),
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let token = ksni::current_xdg_activation_token();
        let _ = self.actions.send(TrayAction::Open(token));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "Open Miiru".into(),
                icon_name: "web-browser".into(),
                activate: Box::new(|this: &mut Self| {
                    let token = ksni::current_xdg_activation_token();
                    let _ = this.actions.send(TrayAction::Open(token));
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: self.status_label.clone(),
                enabled: false,
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Restart".into(),
                icon_name: "view-refresh".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.actions.send(TrayAction::Restart);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.actions.send(TrayAction::Quit);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc::unbounded_channel;

    #[test]
    fn tray_reports_active_status_and_expected_menu() {
        let (tx, mut rx) = unbounded_channel();
        let mut tray = MiiruTray::new(tx, "http://127.0.0.1:3000", None);

        assert_eq!(tray.id(), "miiru");
        assert_eq!(tray.title(), "Miiru");
        assert_eq!(tray.status(), Status::Active);
        assert_eq!(tray.icon_name(), "miiru");
        assert_eq!(tray.icon_pixmap().len(), 2);
        assert_eq!(tray.icon_pixmap()[0].data.len(), 32 * 32 * 4);
        assert_eq!(tray.icon_pixmap()[1].data.len(), 64 * 64 * 4);

        let menu = tray.menu();
        assert_eq!(menu.len(), 6);
        match &menu[2] {
            MenuItem::Standard(item) => {
                assert!(!item.enabled);
                assert!(item.label.contains("127.0.0.1:3000"));
            }
            other => panic!("expected disabled status item, got {other:?}"),
        }

        tray.activate(0, 0);
        assert!(matches!(rx.try_recv(), Ok(TrayAction::Open(_))));
    }
}
