//! "Autostart after login": a desktop entry in `$XDG_CONFIG_HOME/autostart`.
//!
//! The file name is the one the Flutter app used, so an entry created by it
//! is found (and replaced) here.

use std::path::PathBuf;

fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))?;
    Some(base.join("autostart").join("localsend_app.desktop"))
}

/// `Some(hidden)` when autostart is on.
pub fn state() -> Option<bool> {
    let text = std::fs::read_to_string(path()?).ok()?;
    let exec = text.lines().find_map(|line| line.strip_prefix("Exec="))?;
    Some(exec.split_whitespace().any(|arg| arg == "--hidden"))
}

pub fn enable(hidden: bool) -> anyhow::Result<()> {
    let path = path().ok_or_else(|| anyhow::anyhow!("No home directory"))?;
    let exe = std::env::current_exe()?;
    // Quoted per the desktop entry spec, so paths with spaces work.
    let exe = quote_exec(&exe.to_string_lossy());
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=LocalSend\nComment=LocalSend startup script\nIcon={}\nExec={exe}{}\nStartupNotify=false\nTerminal=false\n",
        crate::APP_ID,
        if hidden { " --hidden" } else { "" },
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, entry)?;
    Ok(())
}

/// An `Exec` argument, quoted: inside the quotes `"`, `` ` ``, `$` and `\` are
/// escaped with a backslash, and `%` is doubled because it starts a field code.
fn quote_exec(arg: &str) -> String {
    let mut quoted = String::with_capacity(arg.len() + 2);
    quoted.push('"');
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

pub fn disable() -> anyhow::Result<()> {
    let Some(path) = path() else {
        return Ok(());
    };
    match std::fs::remove_file(&path) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::quote_exec;

    #[test]
    fn exec_arguments_are_quoted() {
        assert_eq!(quote_exec("/usr/bin/localsend"), "\"/usr/bin/localsend\"");
        assert_eq!(
            quote_exec("/opt/my apps/50% \"$x\"/localsend"),
            "\"/opt/my apps/50%% \\\"\\$x\\\"/localsend\""
        );
    }
}
