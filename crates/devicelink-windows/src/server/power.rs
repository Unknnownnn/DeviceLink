use std::process::Command;

#[cfg(windows)]
fn detach(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn detach(_command: &mut Command) {}

pub fn spawn_detached(program: &str, args: &[&str]) {
    let mut command = Command::new(program);
    command.args(args);
    detach(&mut command);
    if let Err(err) = command.spawn() {
        log::warn!("[Exec] Could not start '{}': {}", program, err);
    }
}

pub fn execute(action: &str) {
    log::info!("[Power] Executing '{}'", action);
    match action {
        "lock" => spawn_detached("rundll32.exe", &["user32.dll,LockWorkStation"]),
        "sleep" => spawn_detached("rundll32.exe", &["powrprof.dll,SetSuspendState", "0,1,0"]),
        "shutdown" => spawn_detached("shutdown", &["/s", "/t", "0"]),
        "restart" => spawn_detached("shutdown", &["/r", "/t", "0"]),
        other => log::warn!("[Power] Unknown action '{}'", other),
    }
}
