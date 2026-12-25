//! Panic-isolated plugin architecture (Phase 9).
//!
//! Plugins receive immutable snapshots of [`AppEvent`]s and cannot mutate or
//! crash core application state: any panic inside a plugin hook is caught via
//! `std::panic::catch_unwind` and the misbehaving plugin is quarantined.

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};

use serde::{Deserialize, Serialize};

use crate::core::AppEvent;

/// Capability flags declared by a rustyOBS plugin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PluginCapability {
    EventObserver,
    AudioFilter,
    VideoFilter,
    OutputHook,
}

/// Descriptive metadata for a registered plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub capabilities: Vec<PluginCapability>,
}

/// Safe trait implemented by in-process rustyOBS plugins.
pub trait RustyObsPlugin: Send + Sync {
    /// Returns immutable plugin metadata.
    fn manifest(&self) -> PluginManifest;

    /// Receives an application event notification.
    fn on_event(&mut self, event: &AppEvent);
}

struct RegisteredPlugin {
    manifest: PluginManifest,
    enabled: bool,
    faulted: bool,
    instance: Box<dyn RustyObsPlugin>,
}

/// Manages registered plugins and enforces panic isolation around all plugin hooks.
#[derive(Default)]
pub struct PluginHost {
    plugins: Vec<RegisteredPlugin>,
}

impl fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PluginHost")
            .field("plugin_count", &self.plugins.len())
            .finish()
    }
}

impl PluginHost {
    /// Creates an empty plugin host.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a plugin instance.
    pub fn register(&mut self, plugin: Box<dyn RustyObsPlugin>) {
        let manifest = plugin.manifest();
        self.plugins.push(RegisteredPlugin {
            manifest,
            enabled: true,
            faulted: false,
            instance: plugin,
        });
    }

    /// Number of registered plugins.
    #[inline]
    #[must_use]
    pub fn len(&self) -> usize {
        self.plugins.len()
    }

    /// Returns `true` if no plugins are registered.
    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Returns status summaries `(id, enabled, faulted)` for all plugins.
    #[must_use]
    pub fn summaries(&self) -> Vec<(String, bool, bool)> {
        self.plugins
            .iter()
            .map(|p| (p.manifest.id.clone(), p.enabled, p.faulted))
            .collect()
    }

    /// Dispatches `event` to all active, non-faulted plugins inside `catch_unwind`.
    /// Any panicking plugin is quarantined so core state remains unaffected.
    pub fn dispatch_event(&mut self, event: &AppEvent) {
        for slot in &mut self.plugins {
            if !slot.enabled || slot.faulted {
                continue;
            }
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                slot.instance.on_event(event);
            }));
            if outcome.is_err() {
                slot.faulted = true;
                slot.enabled = false;
                tracing::error!(
                    plugin_id = %slot.manifest.id,
                    "plugin panicked during event dispatch and was quarantined"
                );
            }
        }
    }
}
