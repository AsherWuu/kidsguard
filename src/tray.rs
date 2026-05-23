use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowMainWindow,
    Quit,
}

pub struct AppTray {
    _tray_icon: TrayIcon,
    show_id: MenuId,
    quit_id: MenuId,
}

impl AppTray {
    pub fn new() -> Result<Self, String> {
        let menu = Menu::new();
        let show_item = MenuItem::new("显示主界面", true, None);
        let quit_item = MenuItem::new("完全退出", true, None);
        menu.append(&show_item).map_err(|error| error.to_string())?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(|error| error.to_string())?;
        menu.append(&quit_item).map_err(|error| error.to_string())?;

        let show_id = show_item.id().clone();
        let quit_id = quit_item.id().clone();

        let tray_icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("RustCopy")
            .with_icon(make_icon()?)
            .build()
            .map_err(|error| error.to_string())?;

        Ok(Self {
            _tray_icon: tray_icon,
            show_id,
            quit_id,
        })
    }

    pub fn poll_action(&self) -> Option<TrayAction> {
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            if event.id == self.show_id {
                return Some(TrayAction::ShowMainWindow);
            }
            if event.id == self.quit_id {
                return Some(TrayAction::Quit);
            }
        }
        None
    }
}

fn make_icon() -> Result<Icon, String> {
    const SIZE: u32 = 32;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);

    for y in 0..SIZE {
        for x in 0..SIZE {
            let border = x < 3 || y < 3 || x >= SIZE - 3 || y >= SIZE - 3;
            let page = x > 8 && x < 24 && y > 6 && y < 26;
            let fold = x > 18 && y > 6 && y < 13;

            let (r, g, b, a) = if border {
                (29, 78, 216, 255)
            } else if fold {
                (191, 219, 254, 255)
            } else if page {
                (255, 255, 255, 255)
            } else {
                (20, 184, 166, 255)
            };
            rgba.extend([r, g, b, a]);
        }
    }

    Icon::from_rgba(rgba, SIZE, SIZE).map_err(|error| error.to_string())
}
