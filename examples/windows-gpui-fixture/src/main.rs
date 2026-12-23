// SPDX-License-Identifier: MIT OR Apache-2.0
// Independently authored for Bown; no editor or updater implementation is used.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::{borrow::Cow, path::PathBuf, process::ExitCode};

use anyhow::{Context as _, Result, bail};
use gpui::{
    App, Application, AssetSource, Bounds, Context, SharedString, TitlebarOptions, Window,
    WindowBounds, WindowOptions, div, prelude::*, px, rgb, size, svg,
};

const RESOURCE: &str = "runtime-marker.svg";

// GPUI 0.2.2's Windows backend does not honor WindowOptions::focus. Keep this
// read-only qualification window from activating while a person uses the desktop.
#[cfg(target_os = "windows")]
mod no_activate {
    use std::ffi::c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn SetWindowsHookExW(
            kind: i32,
            callback: unsafe extern "system" fn(i32, usize, isize) -> isize,
            module: *mut c_void,
            thread: u32,
        ) -> *mut c_void;
        fn CallNextHookEx(hook: *mut c_void, code: i32, w: usize, l: isize) -> isize;
        fn UnhookWindowsHookEx(hook: *mut c_void) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentThreadId() -> u32;
    }

    pub struct Guard(*mut c_void);

    impl Guard {
        pub fn install() -> Self {
            // WH_CBT=5, restricted to this UI thread; no injection/global hook.
            let hook = unsafe {
                SetWindowsHookExW(5, callback, std::ptr::null_mut(), GetCurrentThreadId())
            };
            assert!(!hook.is_null(), "cannot prevent fixture window activation");
            Self(hook)
        }
    }

    unsafe extern "system" fn callback(code: i32, w: usize, l: isize) -> isize {
        if code == 5 {
            // HCBT_ACTIVATE: returning nonzero cancels activation only.
            1
        } else {
            unsafe { CallNextHookEx(std::ptr::null_mut(), code, w, l) }
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe { UnhookWindowsHookEx(self.0) };
        }
    }
}

struct Marker(Vec<u8>);

impl AssetSource for Marker {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok((path == RESOURCE).then(|| Cow::Owned(self.0.clone())))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(vec![RESOURCE.into()])
    }
}

struct Fixture;

impl Render for Fixture {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap_4()
            .bg(rgb(0x152333))
            .text_color(rgb(0xf6f8fb))
            .text_xl()
            .child("Bown GPUI release fixture")
            .child(
                svg()
                    .path(RESOURCE)
                    .size(px(128.0))
                    .text_color(rgb(0x6ce4b0)),
            )
            .child("External resource: runtime-marker.svg")
    }
}

fn resource_path() -> Result<PathBuf> {
    let executable = std::env::current_exe().context("cannot locate fixture executable")?;
    let directory = executable.parent().context("executable has no parent")?;
    Ok(directory.join("resources").join(RESOURCE))
}

fn run() -> Result<()> {
    if !cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        bail!("this fixture qualifies only x86_64-pc-windows-msvc");
    }

    // Load before opening a window: a missing sidecar is an observable failure.
    // There is deliberately no checkout, current-directory or embedded fallback.
    let path = resource_path()?;
    let marker = std::fs::read(&path)
        .with_context(|| format!("required external resource unavailable: {}", path.display()))?;
    if marker.is_empty() {
        bail!("required external resource is empty: {}", path.display());
    }

    #[cfg(target_os = "windows")]
    let _no_activate = no_activate::Guard::install();
    Application::new()
        .with_assets(Marker(marker))
        .run(|cx: &mut App| {
            cx.on_window_closed(|cx| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(700.0), px(400.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Bown GPUI release fixture".into()),
                        ..Default::default()
                    }),
                    // Qualification automation must not steal desktop input.
                    focus: false,
                    ..Default::default()
                },
                |_, cx| cx.new(|_| Fixture),
            )
            .expect("cannot create native GPUI window");
        });
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("bown-gpui-fixture: {error:#}");
            ExitCode::from(2)
        }
    }
}
