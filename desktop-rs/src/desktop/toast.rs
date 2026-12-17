//! Windows notifications (`desktop:notify`): "Sua transmissão parou", "Alguém bateu na
//! porta". Clicking one brings the window up.

use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::TypedEventHandler;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::core::{HSTRING, IInspectable};

use super::install::{APP_USER_MODEL_ID, is_installed};

const MAX_TITLE_LENGTH: usize = 100;
const MAX_BODY_LENGTH: usize = 300;

/// Windows only shows notifications from an id a Start menu shortcut carries. A copy run
/// from the build folder has none, so it borrows PowerShell's, which every PC has.
const UNINSTALLED_APP_ID: &str =
    r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe";

fn shortened(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// The toast's XML: a title line and the body under it.
pub fn toast_xml(title: &str, body: &str) -> String {
    format!(
        r#"<toast><visual><binding template="ToastGeneric"><text>{}</text><text>{}</text></binding></visual></toast>"#,
        escaped(&shortened(title, MAX_TITLE_LENGTH)),
        escaped(&shortened(body, MAX_BODY_LENGTH)),
    )
}

/// Shows a notification; `on_click` runs (on some other thread) when it is clicked.
pub fn notify(title: &str, body: &str, on_click: impl Fn() + Send + Sync + 'static) {
    if let Err(error) = show(title, body, on_click) {
        eprintln!("The notification failed: {error}");
    }
}

fn show(
    title: &str,
    body: &str,
    on_click: impl Fn() + Send + Sync + 'static,
) -> windows::core::Result<()> {
    let document = XmlDocument::new()?;
    document.LoadXml(&HSTRING::from(toast_xml(title, body)))?;
    let toast = ToastNotification::CreateToastNotification(&document)?;
    toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
        move |_, _| {
            on_click();
            Ok(())
        },
    ))?;
    let app_id = if is_installed() {
        APP_USER_MODEL_ID
    } else {
        UNINSTALLED_APP_ID
    };
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(app_id))?.Show(&toast)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_shortens_the_text() {
        let xml = toast_xml("A & B", "<x>");
        assert!(xml.contains("<text>A &amp; B</text><text>&lt;x&gt;</text>"));
        let long = toast_xml(&"t".repeat(150), "");
        assert!(long.contains(&format!("<text>{}</text>", "t".repeat(100))));
    }
}
