//! Opens `alquife gui` without a console.
//!
//! Windows gives a console to every program that can run in a terminal, and alquife.exe is one
//! of them. This one cannot, so it is the program for the shortcuts.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::{Command, Stdio};

fn main() {
    let opened = std::env::current_exe().and_then(|this| {
        let alquife = this.with_file_name(format!("alquife{}", std::env::consts::EXE_SUFFIX));
        let mut command = Command::new(alquife);
        command.arg("gui").args(std::env::args_os().skip(1));
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::{System::Threading::CREATE_NO_WINDOW, UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY}};
            // Same name as in main.rs
            command.env("ALQUIFE_NO_CONSOLE", "1").creation_flags(CREATE_NO_WINDOW);
            // The window belongs to another program, which could not come to the front by itself
            unsafe { AllowSetForegroundWindow(ASFW_ANY); }
        }
        command.spawn()
    });
    if let Err(e) = opened {
        fail(&format!("Could not open Alquife: {e}"));
    }
}

#[cfg(windows)]
fn fail(message: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR};
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(message).as_ptr(), wide("Alquife").as_ptr(), MB_ICONERROR); }
}

#[cfg(not(windows))]
fn fail(message: &str) {
    eprintln!("{message}");
}
