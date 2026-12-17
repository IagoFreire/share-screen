//! Whether this copy was installed (the Electron app's `app.isPackaged`): only an
//! installed copy updates itself and groups its notifications under its own name.

use std::path::PathBuf;

/// Windows' name for the app (`APP_USER_MODEL_ID`): taskbar grouping and notifications.
/// The installer gives its Start menu shortcut this same id.
pub const APP_USER_MODEL_ID: &str = "dev.iagofreire.janja-rs";

/// Inno Setup leaves its uninstaller next to the program it installed.
const UNINSTALLER: &str = "unins000.exe";

fn exe_folder() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(PathBuf::from)
}

pub fn is_installed() -> bool {
    exe_folder().is_some_and(|folder| folder.join(UNINSTALLER).is_file())
}

/// Groups the windows under the app's own taskbar button, as its shortcut does.
pub fn claim_app_id() {
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use windows::core::HSTRING;
    // SAFETY: a plain string argument.
    if let Err(error) =
        unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(APP_USER_MODEL_ID)) }
    {
        eprintln!("Setting the app id failed: {error}");
    }
}
