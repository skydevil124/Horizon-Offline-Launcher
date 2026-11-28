//! Low-end machines: DX10-era graphics, integrated graphics that share the system's memory,
//! and computers whose only graphics adapter is software.
//!
//! # What the graphics stack can reach
//!
//! wgpu has no DirectX 10 or 11 backend. The oldest paths it has are:
//!
//! - **OpenGL** (`Backends::GL`): OpenGL 3.3 core or OpenGL ES 3.0, which is what DirectX 10-era
//!   GPUs (2007–2010, e.g. GeForce 8xxx and later, Radeon HD 2xxx and later, Intel HD Graphics)
//!   ship with. Its driver has to be installed: without one, Mesa's `llvmpipe` (a drop-in
//!   `opengl32.dll`/`libGL`) renders on the CPU at a few frames a second.
//! - **DirectX 12** (`Backends::DX12`): feature level 11_0 or later, so DirectX 11-era GPUs and
//!   never DirectX 10-only ones. WARP, its software rasterizer, is a `DeviceType::Cpu` adapter.
//! - **Vulkan** (`Backends::VULKAN`): 2016-and-later drivers only.
//!
//! `gfx::device_search` already tries every backend, then the same backends with a software
//! adapter allowed, so a machine with no usable GPU driver gets a frame at all. This module
//! covers the other half of old hardware: the settings the game starts with, because the
//! defaults (12 chunks, every animation, a 256 MiB texture budget, per-frame uploads) ask for
//! several times what a shared-memory iGPU or a CPU rasterizer can deliver.
//!
//! # When the profile applies
//!
//! [`should_apply`] is true when `HORIZON_LOW_END` asks for it, and also by itself on a first
//! run (no `options.txt` yet) where the adapter is integrated or software; `HORIZON_LOW_END=0`
//! turns it off even then. A player's existing settings are never replaced, and a profile chosen
//! by the environment is not written to `options.txt` unless it is the first run, so unsetting
//! the variable restores the file's own settings.
//!
//! The profile is a starting point, not a lock: every value it sets is a normal graphics or
//! video option, and the player can change any of them (which saves them as `custom`).

use std::sync::atomic::{AtomicBool, Ordering};

use crate::settings::Settings;

/// Environment variable that turns the profile on: `1`, `true`, `yes`, `on` (or empty, as a
/// launcher that only sets it when it wants it may pass). `0`, `false`, `no`, `off` turn it off
/// and win over the automatic choice, which is what a player on weak hardware who knows their
/// machine wants more may need.
pub const ENV: &str = "HORIZON_LOW_END";

/// The adapter the renderer ended up on is integrated or software (`note_adapter`).
static WEAK_ADAPTER: AtomicBool = AtomicBool::new(false);
/// The game started with no `options.txt` (`note_first_run`).
static FIRST_RUN: AtomicBool = AtomicBool::new(false);

/// Records whether this start has no `options.txt` yet: the game calls it before anything
/// writes the file, so a first run is a first run even though the start marks itself started.
pub fn note_first_run(value: bool) {
    FIRST_RUN.store(value, Ordering::Relaxed);
}

/// Whether this start had no `options.txt` when it began.
pub fn first_run() -> bool {
    FIRST_RUN.load(Ordering::Relaxed)
}

/// Records the adapter the renderer opened, logging what the profile will do about it.
/// Called once, from `gfx::open_backend`, before the first frame.
pub fn note_adapter(info: &wgpu::AdapterInfo) -> bool {
    let weak = is_weak(info);
    WEAK_ADAPTER.store(weak, Ordering::Relaxed);
    if weak {
        log::info!(
            "Horizon renderer: {} ({:?}, {}) is low-end hardware; the low-end profile fits the \
             graphics settings to it (set {ENV}=0 to keep your own)",
            info.name,
            info.device_type,
            info.backend.to_str()
        );
    }
    weak
}

/// [`note_adapter`]'s answer: whether the machine's adapter is integrated or software.
pub fn adapter_is_weak() -> bool {
    WEAK_ADAPTER.load(Ordering::Relaxed)
}

/// Whether an adapter is one the profile is meant for: integrated graphics (which draw from the
/// same memory as the game), a software rasterizer (`DeviceType::Cpu`: WARP, llvmpipe, SwiftShader),
/// and the ones whose name gives them away even when they report another kind.
pub fn is_weak(info: &wgpu::AdapterInfo) -> bool {
    if matches!(
        info.device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
    ) {
        return true;
    }
    const SOFTWARE: [&str; 5] = [
        "llvmpipe",
        "softpipe",
        "swiftshader",
        "microsoft basic render",
        "warp",
    ];
    let name = info.name.to_ascii_lowercase();
    SOFTWARE.iter().any(|s| name.contains(s))
}

/// What `HORIZON_LOW_END` says about the profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// On, whatever the hardware and whether the player has settings already.
    Forced,
    /// Off, even on a first run on weak hardware: the player keeps the defaults.
    Off,
    /// Up to the hardware: on for a first run on integrated or software graphics.
    Auto,
}

/// What `HORIZON_LOW_END` says in this process.
pub fn choice() -> Choice {
    choice_from(std::env::var(ENV).ok().as_deref())
}

/// [`choice`] for one value of the variable. A value that names neither an on nor an off state
/// (a typo) leaves the automatic choice in place.
pub fn choice_from(value: Option<&str>) -> Choice {
    match value.map(str::trim).map(str::to_ascii_lowercase).as_deref() {
        None => Choice::Auto,
        Some("") | Some("1") | Some("true") | Some("yes") | Some("on") => Choice::Forced,
        Some("0") | Some("false") | Some("no") | Some("off") => Choice::Off,
        Some(_) => Choice::Auto,
    }
}

/// Whether this start takes the low-end profile: forced, or a first run on a weak adapter.
pub fn should_apply() -> bool {
    should_apply_from(choice(), first_run(), adapter_is_weak())
}

/// [`should_apply`] from its three answers, for tests.
pub fn should_apply_from(choice: Choice, first_run: bool, weak: bool) -> bool {
    match choice {
        Choice::Forced => true,
        Choice::Off => false,
        Choice::Auto => first_run && weak,
    }
}

/// Fits the graphics and video settings to old hardware: Performance's values, then fewer
/// chunks, a smaller frame and capped per-frame uploads, which is where a shared-memory iGPU and
/// a CPU rasterizer lose their frames. Values a player already lowered stay lowered.
pub fn apply(settings: &mut Settings) {
    use crate::graphics::{FarDetail, FrameGeneration, Preset, Upscaling, apply_preset};
    // Values the player already lowered survive the preset, which sets every one of them.
    // 0 is "unset" for the three budget options (unlimited, or Horizon's own default), so the
    // profile writes the cap itself rather than taking the smaller of 0 and the cap.
    let render_distance = settings.render_distance.min(6);
    let simulation_distance = settings.simulation_distance.min(5);
    let resolution_scale = settings.horizon.resolution_scale.clamp(50, 70);
    let lod_distance = settings.horizon.lod_distance.min(128);
    apply_preset(Preset::Performance, settings);
    // Performance's own distances (8 and 6 chunks) still build more than a software rasterizer
    // draws; a player who set 2 keeps 2.
    settings.render_distance = render_distance;
    settings.simulation_distance = simulation_distance;
    let g = &mut settings.horizon;
    // The world at 70% of the window, upscaled: the frame's pixels are what an iGPU's fill rate
    // pays for, and the HUD stays sharp.
    g.resolution_scale = resolution_scale;
    g.upscaling = Upscaling::Native;
    g.taa = false;
    g.fxaa = false;
    // Far terrain: the reduced detail level draws a silhouette beyond the chunks in front of it;
    // 0 (Auto) stays 0, which leaves LOD off.
    g.far_detail = FarDetail::Reduced;
    g.lod_distance = lod_distance;
    // Frame generation and GPU-driven culling are for hardware that has frames to spare.
    g.frame_generation = FrameGeneration::Off;
    g.gpu_culling = false;
    g.shadow_cache = true;
    // Section uploads spread over frames: a burst of them stalls the frame the player sees.
    g.chunk_updates = 4;
    g.upload_budget_kib = 4096;
    g.texture_budget_mib = 256;
    // The chunk workers keep `horizon_threads::default_workers`' size (every core but one),
    // which is also what old dual-core machines want: 0 means Auto.
    g.workers = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, device_type: wgpu::DeviceType) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: name.into(),
            vendor: 0,
            device: 0,
            device_type,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend: wgpu::Backend::Gl,
            subgroup_min_size: 0,
            subgroup_max_size: 0,
            transient_saves_memory: None,
            limit_bucket: None,
        }
    }

    #[test]
    fn the_variable_parses_like_a_switch() {
        for on in ["1", "true", " TRUE ", "yes", "on", ""] {
            assert_eq!(choice_from(Some(on)), Choice::Forced, "{on:?} forces it");
        }
        for off in ["0", "false", "no", "off", "OFF"] {
            assert_eq!(choice_from(Some(off)), Choice::Off, "{off:?} turns it off");
        }
        for unset in [None, Some("2"), Some("maybe")] {
            assert_eq!(
                choice_from(unset),
                Choice::Auto,
                "{unset:?} leaves it to the hardware"
            );
        }
    }

    #[test]
    fn old_and_shared_memory_adapters_are_weak() {
        assert!(is_weak(&adapter(
            "Intel(R) HD Graphics 4000",
            wgpu::DeviceType::IntegratedGpu
        )));
        assert!(is_weak(&adapter(
            "llvmpipe (LLVM 15.0.7, 256 bits)",
            wgpu::DeviceType::Cpu
        )));
        assert!(is_weak(&adapter(
            "Microsoft Basic Render Driver",
            wgpu::DeviceType::Other
        )));
        assert!(!is_weak(&adapter(
            "NVIDIA GeForce RTX 4070",
            wgpu::DeviceType::DiscreteGpu
        )));
    }

    #[test]
    fn the_profile_is_forced_or_taken_on_a_first_run_of_weak_hardware() {
        assert!(
            should_apply_from(Choice::Forced, false, false),
            "forced, strong adapter"
        );
        assert!(
            should_apply_from(Choice::Auto, true, true),
            "first run, weak adapter"
        );
        assert!(
            !should_apply_from(Choice::Auto, false, true),
            "a returning player keeps their settings"
        );
        assert!(
            !should_apply_from(Choice::Auto, true, false),
            "a first run on a real GPU keeps the vanilla defaults"
        );
        assert!(
            !should_apply_from(Choice::Off, true, true),
            "HORIZON_LOW_END=0 wins even on a first run"
        );
    }

    #[test]
    fn the_profile_lowers_what_old_hardware_pays_for() {
        let mut settings = Settings::default();
        settings.render_distance = 12;
        settings.simulation_distance = 12;
        apply(&mut settings);
        assert_eq!(
            settings.horizon.preset,
            crate::graphics::Preset::Performance
        );
        assert_eq!(settings.render_distance, 6);
        assert_eq!(settings.simulation_distance, 5);
        assert_eq!(settings.horizon.resolution_scale, 70);
        assert_eq!(
            settings.horizon.far_detail,
            crate::graphics::FarDetail::Reduced
        );
        assert_eq!(
            settings.horizon.frame_generation,
            crate::graphics::FrameGeneration::Off
        );
        assert!(!settings.horizon.gpu_culling);
        assert!(settings.horizon.chunk_updates <= 4);
        assert!(settings.horizon.texture_budget_mib <= 256);
        // Vanilla's own cheap defaults stay on: clouds off, no shadows, 2/3 particles.
        assert!(!settings.entity_shadows);
        assert_eq!(settings.horizon.workers, 0);
    }

    #[test]
    fn the_profile_keeps_settings_the_player_already_lowered() {
        let mut settings = Settings::default();
        settings.render_distance = 2;
        settings.horizon.resolution_scale = 50;
        apply(&mut settings);
        assert_eq!(settings.render_distance, 2);
        assert_eq!(settings.horizon.resolution_scale, 50);
    }
}
