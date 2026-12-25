//! About Bastet Studio (macOS app menu): the opening screen again, in place of AppKit's panel.
//!
//! winit builds the app menu and names its items after the executable, which stays `ScreenForge`
//! so installed copies can update; here they get the app's own name.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSObject, NSProcessInfo, NSString};

use crate::splash::{Look, SIZE};

const NAME: &str = "Bastet Studio";

static ASKED: AtomicBool = AtomicBool::new(false);
static CTX: OnceLock<egui::Context> = OnceLock::new();

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "SFAbout"]
    struct AboutTarget;

    impl AboutTarget {
        #[unsafe(method(showAbout:))]
        fn show_about(&self, _sender: Option<&NSObject>) {
            ASKED.store(true, Ordering::Relaxed);
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
        }
    }
);

/// `title` with the executable's name replaced by the app's.
fn renamed(title: &str, process: &str) -> Option<String> {
    (!process.is_empty() && title.contains(process)).then(|| title.replace(process, NAME))
}

/// Name the app menu's items and take over About. Call once the app has launched (winit makes
/// the menu while launching).
pub fn install(ctx: &egui::Context) {
    let _ = CTX.set(ctx.clone());
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Some(menu) = NSApplication::sharedApplication(mtm).mainMenu().and_then(|m| m.itemAtIndex(0)).and_then(|i| i.submenu()) else { return };
    let process = NSProcessInfo::processInfo().processName().to_string();
    for item in menu.itemArray() {
        if let Some(title) = renamed(&item.title().to_string(), &process) {
            item.setTitle(&NSString::from_str(&title));
        }
        if item.action() == Some(sel!(orderFrontStandardAboutPanel:)) {
            let target: objc2::rc::Retained<AboutTarget> = unsafe { msg_send![AboutTarget::alloc(mtm), init] };
            unsafe {
                item.setTarget(Some(&target));
                item.setAction(Some(sel!(showAbout:)));
            }
            // a menu item does not keep its target alive; this one lasts as long as the app
            std::mem::forget(target);
        }
    }
}

#[derive(Default)]
pub struct About {
    look: Look,
    pos: Option<egui::Pos2>,
    /// It has had the keyboard, so losing it means the user went elsewhere.
    focused: bool,
}

/// Show the window while it is open. A click, Escape, ⌘W or going to another window closes it.
pub fn show(about: &mut Option<About>, ctx: &egui::Context) {
    if ASKED.swap(false, Ordering::Relaxed) {
        about.get_or_insert_default();
    }
    let Some(a) = about else { return };
    let pos = *a.pos.get_or_insert_with(|| {
        let mon = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1920.0, 1080.0));
        egui::pos2(((mon.x - SIZE[0]) / 2.0).max(0.0), ((mon.y - SIZE[1]) / 2.0).max(0.0))
    });
    let builder = egui::ViewportBuilder::default().with_title(format!("About {NAME}")).with_decorations(false).with_transparent(true).with_always_on_top().with_resizable(false).with_inner_size(SIZE).with_position(pos).with_active(true);
    let mut close = false;
    ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("about"), builder, |vctx, _| {
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(vctx, |ui| a.look.draw(ui, "© 2026 Smartloop Inc · bastet.studio", 0.0));
        let has_focus = vctx.input(|i| i.viewport().focused).unwrap_or(false);
        close = (a.focused && !has_focus) || vctx.input(|i| i.viewport().close_requested() || i.pointer.any_click() || i.key_pressed(egui::Key::Escape) || (i.modifiers.command && i.key_pressed(egui::Key::W)));
        a.focused |= has_focus;
    });
    if close {
        *about = None;
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_has_the_apps_name() {
        assert_eq!(renamed("About ScreenForge", "ScreenForge").as_deref(), Some("About Bastet Studio"));
        assert_eq!(renamed("Hide Others", "ScreenForge"), None);
        assert_eq!(renamed("Services", ""), None);
    }
}
