//! Orion's admin helper. See `orion_platform::win::helper` for what it does
//! and why. `--install` (run elevated, once) puts it in place and adds its
//! sign-in task, then keeps running; with no argument it just serves Orion.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() {
    use orion_platform::win::helper;
    let dir = orion_platform::state::log_dir();
    let _ = std::fs::create_dir_all(&dir);
    let file = tracing_appender::rolling::never(&dir, "helper.log");
    tracing_subscriber::fmt().with_writer(file).with_ansi(false).init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--install") {
        let ok = helper::install_self();
        tracing::info!("helper: install {}", if ok { "done" } else { "FAILED" });
        if ok {
            // the copy in Program Files serves; this one is only the installer
            let _ = helper::start_task();
        }
        return;
    }
    if args.iter().any(|a| a == "--uninstall") {
        helper::uninstall_self();
        return;
    }
    if !orion_platform::win::single_instance("Local\\OrionAdminHelper") {
        return;
    }
    orion_platform::win::init_dpi_awareness();
    tracing::info!("helper: started");
    helper::serve();
    tracing::info!("helper: uninstalled, quitting");
}

#[cfg(not(windows))]
fn main() {}
