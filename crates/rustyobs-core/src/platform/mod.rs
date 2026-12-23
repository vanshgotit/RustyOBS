//! Platform-specific service boundaries.

#[cfg(target_os = "macos")]
pub mod macos {
    //! macOS platform integration placeholder (ScreenCaptureKit / Core Audio / Metal).

    /// Human-readable identifier for the active platform backend.
    pub const PLATFORM_NAME: &str = "macOS";
}

#[cfg(target_os = "windows")]
pub mod windows {
    //! Windows platform integration placeholder.

    /// Human-readable identifier for the active platform backend.
    pub const PLATFORM_NAME: &str = "Windows";
}

#[cfg(target_os = "linux")]
pub mod linux {
    //! Linux platform integration placeholder.

    /// Human-readable identifier for the active platform backend.
    pub const PLATFORM_NAME: &str = "Linux";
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
