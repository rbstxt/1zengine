// SPDX-License-Identifier: GPL-3.0-only
//! Shared Web (`wasm32-unknown-unknown`) and Native host orchestration core for RustWarp.
//!
//! This crate consolidates host-side logic previously duplicated across `web/*.js` and native
//! shells behind thin platform traits ([`platform::PlatformIo`]):
//!
//! - [`platform`] — Thin platform I/O trait (`PlatformIo`) and in-memory reference implementation.
//! - [`project_guard`] — Malicious-project ceilings: archive/JSON limits and an iterative
//!   single-owner block-graph walk (the Rust half of `web/project-guard.js`).
//! - [`sb3`] — Pure-Rust `.sb3` ZIP reader/writer (`Stored` + `Deflate` + CRC32) and initial
//!   asset priority planner.
//! - [`security`] — TurboWarp security manager capability policy and per-session approvals.
//! - [`monitors`] — Stage monitor collision-avoidance auto-placement layout engine.
//! - [`restore_points`] — Automatic/manual restore points retention, eviction, and metadata
//!   serialization.
//! - [`restore_store`] — On-disk restore point metadata/archive/thumbnail storage.

pub mod monitors;
pub mod platform;
pub mod project_guard;
pub mod restore_points;
pub mod restore_store;
pub mod sb3;
pub mod security;

pub use monitors::{
    DEFAULT_STAGE_HEIGHT, DEFAULT_STAGE_WIDTH, MonitorLayout, MonitorRect, PADDING,
    SCREEN_EDGE_BUFFER, get_initial_position,
};
pub use platform::{MemoryPlatformIo, PlatformIo};
pub use project_guard::{ProjectLimits, ProjectLoadMode, ProjectRejected};
pub use restore_points::{
    DEFAULT_INTERVAL_MS, DEFAULT_MAX_BYTES, DEFAULT_MAX_COUNT, RestorePointConfig, RestorePointEntry,
    RestorePointInput, RestorePointKind, RestorePointManager,
};
pub use restore_store::RestoreStore;
pub use sb3::{
    AssetLoadPlan, Sb3Error, Sb3Project, ZipCompression, plan_initial_asset_priority,
};
pub use security::{SandboxMode, SecurityCapability, SecurityDecision, SecurityPolicy};
