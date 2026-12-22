//! Windows notifications under DevRes' own name and logo. A click opens the window on the page concerned.

use crate::collector::State;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};
use windows::core::HSTRING;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

/// A test instance has its own id, so that it never replaces the logo path of the installed app.
fn id() -> (&'static str, &'static str) {
    match std::env::var_os("DEVRES_DATA_DIR") {
        None => ("fr.romainlabed.devres", "Atlas"),
        Some(_) => ("fr.romainlabed.devres.test", "Atlas (test)"),
    }
}

static LOGO: OnceLock<PathBuf> = OnceLock::new();

/// At startup: gives Windows the name and logo to show, without which it refuses the notifications of an app it does not know.
pub fn init(st: &State) {
    clear();
    let register = || -> std::io::Result<PathBuf> {
        let logo = std::path::absolute(st.dir.join("logo.png"))?;
        std::fs::write(&logo, include_bytes!("../icons/128x128.png"))?;
        let (id, name) = id();
        let (key, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(format!(r"Software\Classes\AppUserModelId\{id}"))?;
        key.set_value("DisplayName", &name)?;
        key.set_value("IconUri", &logo.as_os_str())?;
        Ok(logo)
    };
    match register() {
        Ok(l) => _ = LOGO.set(l),
        Err(e) => crate::applog::write("WARN", "notify", &e.to_string()),
    }
}

/// Windows keeps notifications after the app stops, but a click on them then does nothing: none is left behind.
pub fn clear() {
    let _ = ToastNotificationManager::History().and_then(|h| h.ClearWithId(&HSTRING::from(id().0)));
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn xml(title: &str, body: &str, logo: &str) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><image placement="appLogoOverride" src="{}"/><text>{}</text><text>{}</text></binding></visual></toast>"#,
        esc(logo), esc(title), esc(body)
    )
}

/// `target`: page to open on click, or `profile:<id>` for the preview of a profile.
pub fn show(app: &AppHandle, title: &str, body: &str, target: String) {
    // kept alive: Windows may drop the click of a released notification
    static SHOWN: Mutex<Vec<ToastNotification>> = Mutex::new(Vec::new());
    let h = app.clone();
    let send = || -> windows::core::Result<()> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(xml(title, body, &LOGO.get().map(|l| l.display().to_string()).unwrap_or_default())))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        toast.Activated(&TypedEventHandler::new(move |_, _| {
            open(&h, &target);
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(id().0))?.Show(&toast)?;
        let mut shown = SHOWN.lock().unwrap();
        if shown.len() >= 20 {
            shown.remove(0); // Windows keeps 20 per app too
        }
        shown.push(toast);
        Ok(())
    };
    if let Err(e) = send() {
        crate::applog::write("WARN", "notify", &e.to_string());
    }
}

fn open(app: &AppHandle, target: &str) {
    let st = app.state::<State>();
    // kept in the state too: a window built by this click asks for it once loaded
    let event = match target.strip_prefix("profile:") {
        Some(id) => {
            *st.pending_profile.lock().unwrap() = Some(id.into());
            "profile-ask"
        }
        None => {
            *st.pending_page.lock().unwrap() = Some(target.into());
            "open-page"
        }
    };
    let h = app.clone();
    let _ = app.run_on_main_thread(move || crate::show(&h));
    let _ = app.emit(event, ());
}

#[cfg(test)]
mod tests {
    #[test]
    fn any_text_makes_a_valid_notification() {
        let doc = super::XmlDocument::new().unwrap();
        doc.LoadXml(&super::xml("R&D <\"jeu\">", "l'été : 5 > 3", r"C:\Users\a & b\logo.png").into()).unwrap();
        assert_eq!(doc.DocumentElement().unwrap().InnerText().unwrap(), "R&D <\"jeu\">l'été : 5 > 3");
    }
}
