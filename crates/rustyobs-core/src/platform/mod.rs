//! Platform-specific service boundaries and permission guidance.

#[cfg(target_os = "macos")]
pub mod macos {
    //! macOS platform integration (ScreenCaptureKit / Core Audio / Metal).

    /// Human-readable identifier for the active platform backend.
    pub const PLATFORM_NAME: &str = "macOS";

    /// Actionable guidance shown when Screen Recording permission is denied.
    pub const SCREEN_PERMISSION_HELP: &str = "Grant Screen Recording permission in System Settings -> Privacy & Security -> Screen & System Audio Recording, then restart rustyOBS.";
}

#[cfg(target_os = "windows")]
pub mod windows {
    //! Windows platform integration (Windows Graphics Capture / WASAPI / DirectX).

    /// Human-readable identifier for the active platform backend.
    pub const PLATFORM_NAME: &str = "Windows";

    /// Actionable guidance shown when capture permission or access is denied.
    pub const SCREEN_PERMISSION_HELP: &str = "Ensure screen capture access is allowed for desktop apps in Windows Privacy & Security settings.";
}

#[cfg(target_os = "linux")]
pub mod linux {
    //! Linux platform integration (PipeWire / XDG Desktop Portal / Vulkan).

    /// Human-readable identifier for the active platform backend.
    pub const PLATFORM_NAME: &str = "Linux";

    /// Actionable guidance shown when Wayland/XDG portal capture permission is denied.
    pub const SCREEN_PERMISSION_HELP: &str =
        "Allow screen sharing in the XDG Desktop Portal prompt and ensure PipeWire is running.";
}

/// Returns the name of the active compilation platform.
#[inline]
#[must_use]
pub const fn active_platform_name() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        macos::PLATFORM_NAME
    }
    #[cfg(target_os = "windows")]
    {
        windows::PLATFORM_NAME
    }
    #[cfg(target_os = "linux")]
    {
        linux::PLATFORM_NAME
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        "Unknown"
    }
}

/// Returns OS-specific screen capture permission guidance.
#[inline]
#[must_use]
pub const fn screen_permission_guidance() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        macos::SCREEN_PERMISSION_HELP
    }
    #[cfg(target_os = "windows")]
    {
        windows::SCREEN_PERMISSION_HELP
    }
    #[cfg(target_os = "linux")]
    {
        linux::SCREEN_PERMISSION_HELP
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        "Grant screen recording permissions in your operating system settings."
    }
}
