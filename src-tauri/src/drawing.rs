//! How the window is drawn on Linux when there is no graphics card to draw it.
use std::fs::OpenOptions;
use std::path::Path;

/// WebKit's own switch. "0" leaves its usual way on, anything else turns it off.
const SWITCH: &str = "WEBKIT_DISABLE_DMABUF_RENDERER";

/// Without a graphics card, WebKit still draws as if there were one and lets the processor play
/// its part. For this window that costs about twice the memory and several times the work of
/// drawing in the plain way. With a card the usual way is the good one, so it stays.
///
/// Call it before anything else in the program: changing the environment is safe only while there
/// is one thread, and WebKit reads it when the window is made.
pub fn choose() {
    if std::env::var_os(SWITCH).is_none() && !has_card(Path::new("/dev/dri")) {
        // SAFETY: nothing has started a thread yet, so nobody reads the environment meanwhile.
        unsafe { std::env::set_var(SWITCH, "1") }
    }
}

/// Is there a card that this person may draw with? One that cannot be opened is of no use to WebKit
/// either: it is there, but the person is not in the group that may use it.
fn has_card(devices: &Path) -> bool {
    let Ok(devices) = devices.read_dir() else { return false };
    devices.flatten()
        .filter(|d| d.file_name().to_string_lossy().starts_with("renderD"))
        .any(|d| OpenOptions::new().read(true).write(true).open(d.path()).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_a_render_device_that_opens_counts_as_a_card() {
        let dir = std::env::temp_dir().join(format!("sidestone-drawing-{}", std::process::id()));
        assert!(!has_card(&dir), "a computer without the folder");
        fs::create_dir_all(&dir).unwrap();
        assert!(!has_card(&dir), "an empty folder");
        // A screen without a card behind it, as in many virtual machines.
        fs::write(dir.join("card0"), "").unwrap();
        assert!(!has_card(&dir), "a screen alone");
        // Stands for a device that may not be opened: a folder cannot be opened for writing, not even by root.
        fs::create_dir(dir.join("renderD128")).unwrap();
        assert!(!has_card(&dir), "a device that does not open");
        fs::write(dir.join("renderD129"), "").unwrap();
        assert!(has_card(&dir), "a second card that opens");
        fs::remove_dir_all(dir).unwrap();
    }
}
