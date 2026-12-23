//! Optional paste of a finished dictation into the window that was active at Stop.
//! Windows only: macOS needs an Accessibility grant that x-talk does not request.
use std::sync::atomic::{AtomicIsize, Ordering};

/// The window that was in front when recording stopped; zero when there is none to paste into.
#[derive(Default)]
pub struct Target(AtomicIsize);
impl Target {
    pub fn clear(&self) {
        self.0.store(0, Ordering::Release);
    }
    /// Remember the window in front, unless it belongs to x-talk itself.
    pub fn remember(&self) {
        self.0.store(native::foreground(), Ordering::Release);
    }
    /// Paste only if that same window is still in front, so text never lands somewhere the
    /// user moved to while it was processing.
    pub async fn paste(&self) {
        let target = self.0.swap(0, Ordering::AcqRel);
        let outcome = native::paste(target).await;
        tracing::info!(outcome, "cursor_paste_finished");
    }
}

#[cfg(windows)]
mod native {
    use windows_sys::Win32::{
        System::Threading::GetCurrentProcessId,
        UI::{
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
        },
    };
    const RELEASE_WAIT: std::time::Duration = std::time::Duration::from_millis(1500);

    pub fn foreground() -> isize {
        // SAFETY: both calls accept any window handle, including null, and only read state.
        unsafe {
            let window = GetForegroundWindow();
            let mut process = 0;
            GetWindowThreadProcessId(window, &mut process);
            if window.is_null() || process == GetCurrentProcessId() {
                0
            } else {
                window as isize
            }
        }
    }
    #[cfg(test)]
    pub fn belongs_to(window: isize, id: u32) -> bool {
        let mut process = 0;
        // SAFETY: accepts any window handle and only writes the process id.
        unsafe { GetWindowThreadProcessId(window as _, &mut process) };
        process == id
    }
    fn modifier_held() -> bool {
        [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
            .into_iter()
            // SAFETY: reads the asynchronous state of a valid virtual key.
            .any(|key| unsafe { GetAsyncKeyState(key.into()) } < 0)
    }
    pub async fn paste(target: isize) -> &'static str {
        if target == 0 {
            return "no_target";
        }
        // The Stop shortcut may still be held; its modifiers would change the paste keystroke.
        let started = std::time::Instant::now();
        while modifier_held() {
            if started.elapsed() > RELEASE_WAIT {
                return "keys_held";
            }
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
        if foreground() != target {
            return "window_changed";
        }
        let key = |code: VIRTUAL_KEY, flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: code,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let keys = [
            key(VK_CONTROL, 0),
            key(VK_V, 0),
            key(VK_V, KEYEVENTF_KEYUP),
            key(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        // SAFETY: the pointer and count describe `keys`, and the size is that of INPUT.
        let sent = unsafe {
            SendInput(
                keys.len() as u32,
                keys.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent == keys.len() as u32 {
            "sent"
        } else {
            "blocked"
        }
    }
}
#[cfg(not(windows))]
mod native {
    pub fn foreground() -> isize {
        0
    }
    pub async fn paste(_: isize) -> &'static str {
        "unsupported"
    }
}

#[tokio::test]
async fn a_target_is_used_once_and_never_without_a_remembered_window() {
    let target = Target::default();
    assert_eq!(
        native::paste(0).await,
        if cfg!(windows) {
            "no_target"
        } else {
            "unsupported"
        }
    );
    target.0.store(7, Ordering::Release);
    target.clear();
    assert_eq!(target.0.load(Ordering::Acquire), 0);
}

/// Opens its own text window, pastes into it, and then checks that a changed window is refused.
#[cfg(windows)]
#[tokio::test]
#[ignore = "takes focus and replaces the clipboard on an unlocked Windows desktop"]
async fn pastes_into_the_remembered_window_only() {
    let result = std::env::temp_dir().join(format!("x-talk-paste-{}.txt", std::process::id()));
    let script = format!(
        r#"Add-Type -AssemblyName System.Windows.Forms
$form = New-Object Windows.Forms.Form -Property @{{Text='x-talk paste check';TopMost=$true}}
$box = New-Object Windows.Forms.TextBox
$form.Controls.Add($box)
[Windows.Forms.Clipboard]::SetText('Synthetic pasted words')
$form.Add_Shown({{$form.Activate(); $box.Focus()}})
$timer = New-Object Windows.Forms.Timer -Property @{{Interval=8000}}
$timer.Add_Tick({{[IO.File]::WriteAllText('{}', $box.Text); $form.Close()}})
$timer.Start()
[void]$form.ShowDialog()"#,
        result.display()
    );
    let before = native::foreground();
    let mut window = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-STA", "-Command", &script])
        .spawn()
        .unwrap();
    let target = Target::default();
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        target.remember();
        if native::belongs_to(target.0.load(Ordering::Acquire), window.id()) {
            break;
        }
    }
    let form = target.0.load(Ordering::Acquire);
    let found = native::belongs_to(form, window.id());
    if found {
        assert_eq!(native::paste(before).await, "window_changed");
        target.paste().await;
    }
    window.wait().unwrap();
    let text = std::fs::read_to_string(&result).unwrap_or_default();
    let _ = std::fs::remove_file(result);
    assert!(found, "The test window did not come to the front");
    assert_eq!(text, "Synthetic pasted words");
}
