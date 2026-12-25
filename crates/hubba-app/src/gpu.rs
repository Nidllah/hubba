//! Which graphics API draws the window (T-74).
//!
//! The window is drawn with wgpu, which on Windows can use Vulkan, Direct3D 12 or
//! OpenGL, and picked Vulkan on its own. Measured on a Windows 11 PC (private memory
//! 30 s after start, 2026-12-08): Vulkan 373 MB, Direct3D 12 360 MB, OpenGL 161 MB.
//! hubba's flat UI needs nothing the bigger APIs add, so on Windows the window uses
//! OpenGL when the computer has a driver for it, and wgpu's usual choice otherwise (e.g.
//! over Remote Desktop, where Direct3D still works). Setting `WGPU_BACKEND` (`dx12`, `gl`)
//! still picks one by hand. Other systems keep wgpu's choice.
//!
//! The APIs in the program are picked in Cargo.toml: OpenGL and Direct3D 12 on Windows
//! (every Windows 10 and 11 has the latter, so Vulkan was 1 MB that never ran), OpenGL and
//! Vulkan on Linux, Metal on macOS.

use eframe::egui_wgpu;

/// The graphics settings for a hubba window.
pub fn options() -> egui_wgpu::WgpuConfiguration {
    #[allow(unused_mut)]
    let mut config = egui_wgpu::WgpuConfiguration::default();
    #[cfg(windows)]
    {
        if std::env::var_os("WGPU_BACKEND").is_none() && windows::has_opengl() {
            if let egui_wgpu::WgpuSetup::CreateNew(new) = &mut config.wgpu_setup {
                new.instance_descriptor.backends = egui_wgpu::wgpu::Backends::GL;
            }
        }
    }
    config
}

#[cfg(windows)]
mod windows {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};

    use eframe::egui_wgpu::wgpu;

    /// Whether wgpu finds an OpenGL driver it can draw with (OpenGL 3.3 or newer).
    /// Asked once at startup; what it loads is let go again before the window opens.
    pub fn has_opengl() -> bool {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
        });
        ready(instance.enumerate_adapters(wgpu::Backends::GL))
            .is_some_and(|adapters| !adapters.is_empty())
    }

    /// The result of a future that is done at once (wgpu's are, outside the web).
    fn ready<T>(f: impl Future<Output = T>) -> Option<T> {
        let mut f = std::pin::pin!(f);
        match f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(v) => Some(v),
            Poll::Pending => None,
        }
    }
}
