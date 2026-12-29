use std::path::Path;
use std::process::Command;

#[cfg(windows)]
pub fn open_folder(folder: &Path) -> std::io::Result<()> {
    explore("", folder)
}

#[cfg(windows)]
pub fn show_file(file: &Path) -> std::io::Result<()> {
    explore("/select,", file)
}

#[cfg(windows)]
fn explore(option: &str, path: &Path) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    let mut argument = std::ffi::OsString::from(option);
    argument.push("\"");
    argument.push(path);
    argument.push("\"");
    spawn(Command::new("explorer").raw_arg(argument))
}

#[cfg(target_os = "macos")]
pub fn open_folder(folder: &Path) -> std::io::Result<()> {
    show_file(folder)
}

#[cfg(target_os = "macos")]
pub fn show_file(file: &Path) -> std::io::Result<()> {
    spawn(Command::new("open").arg("-R").arg(file))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn open_folder(folder: &Path) -> std::io::Result<()> {
    spawn(Command::new("xdg-open").arg(folder))
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn show_file(file: &Path) -> std::io::Result<()> {
    open_folder(file.parent().unwrap_or(file))
}

fn spawn(command: &mut Command) -> std::io::Result<()> {
    let mut child = command.spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
