//! Build-time Windows executable icon resource.
//!
//! Explorer, pinned-taskbar shortcuts and the notification area take the app
//! icon from the executable's `RT_GROUP_ICON` resource. The running main
//! window and popup windows get their taskbar/title-bar icon at runtime from
//! `shell::window::apply_app_icon` (PNG decoded to RGBA).
//!
//! `icon.rc` references `icon.ico` relative to its own directory
//! (`resources/icons`), which is how RC.EXE resolves paths.

fn main() {
    println!("cargo:rerun-if-changed=../resources/icons/icon.rc");
    println!("cargo:rerun-if-changed=../resources/icons/icon.ico");

    #[cfg(target_os = "windows")]
    {
        // Skip when cross-compiling to a non-Windows target from Windows.
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
            embed_resource::compile("../resources/icons/icon.rc", embed_resource::NONE)
                .manifest_optional()
                .expect("embed resources/icons/icon.ico into pinea.exe");
        }
    }
}
