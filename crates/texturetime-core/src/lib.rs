#![forbid(unsafe_code)]
//! Pure type definitions for texturetime.
//!
//! This crate contains no native handles, GL function pointers, or wgpu-hal
//! values. It defines the shared descriptor, error, backend, format, usage, and
//! capability types used by the public facade.
//!
//! GPU blits may still happen when producers populate shared targets; CPU
//! readback does not.

use core::fmt;
use std::{cell::Cell, marker::PhantomData, rc::Rc};

/// wgpu backends considered by texturetime.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackendKind {
    /// Vulkan backend.
    Vulkan,
    /// Metal backend.
    Metal,
    /// Direct3D 12 backend.
    Dx12,
    /// Unknown or unsupported backend.
    Unknown,
}

/// Operating system family used for interop planning.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformKind {
    /// Microsoft Windows.
    Windows,
    /// Apple macOS.
    MacOS,
    /// Apple iOS.
    IOS,
    /// Linux.
    Linux,
    /// Android.
    Android,
    /// Unknown or unsupported platform.
    Unknown,
}

/// Returns the platform represented by the current compilation target.
pub const fn current_platform_kind() -> PlatformKind {
    if cfg!(target_os = "windows") {
        PlatformKind::Windows
    } else if cfg!(target_os = "macos") {
        PlatformKind::MacOS
    } else if cfg!(target_os = "ios") {
        PlatformKind::IOS
    } else if cfg!(target_os = "linux") {
        PlatformKind::Linux
    } else if cfg!(target_os = "android") {
        PlatformKind::Android
    } else {
        PlatformKind::Unknown
    }
}

/// Planned backend-specific interop paths.
///
/// Phase 1 uses this only for capability reporting shape. It does not perform
/// native interop.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InteropPath {
    /// Vulkan external memory file descriptor path.
    VulkanExternalMemoryFd,
    /// Metal IOSurface path.
    MetalIoSurface,
    /// Direct3D shared handle path for DX12/D3D11 interop.
    Dx12D3D11SharedHandle,
}

/// Planned backend/platform interop path.
///
/// This is only a plan. It does not mean resource sharing has been implemented
/// or that runtime platform extensions have been probed.
#[non_exhaustive]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteropPlan {
    /// wgpu backend family.
    pub backend: BackendKind,
    /// Platform family.
    pub platform: PlatformKind,
    /// Planned resource-sharing path.
    pub path: InteropPath,
    /// Whether this path is expected to need a producer-side GPU blit.
    pub requires_gpu_blit: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl InteropPlan {
    /// Creates an interop plan while preserving the no-CPU-fallback contract.
    pub const fn new(
        backend: BackendKind,
        platform: PlatformKind,
        path: InteropPath,
        requires_gpu_blit: bool,
    ) -> Self {
        Self {
            backend,
            platform,
            path,
            requires_gpu_blit,
            supports_cpu_fallback: false,
        }
    }
}

/// Ownership model for a planned or constructed shared resource.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceOwnership {
    /// The resource is created or owned by texturetime.
    TextureTimeOwned,
    /// The resource is borrowed from a wgpu-owned object.
    BorrowedFromWgpu,
    /// Reserved for future backend-specific escape hatches.
    ///
    /// This is not a safe arbitrary `GLuint` import contract.
    BorrowedFromGl,
    /// Ownership has not been established.
    Unknown,
}

/// Lifecycle model for a shared texture target.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceLifecycle {
    /// Descriptor and interop planning only.
    Planned,
    /// Native backend resource has been allocated.
    AllocatedNative,
    /// IOSurface-backed Metal texture exists, but not wgpu or GL wrappers.
    WrappedForMetal,
    /// Native resource has been wrapped for GL writes.
    WrappedForGl,
    /// Native resource has been wrapped for wgpu reads.
    WrappedForWgpu,
    /// Resource is ready for normal GL/write and wgpu/read sequencing.
    Ready,
    /// Resource was released.
    Released,
    /// Resource must not be used after an invariant or runtime failure.
    Poisoned,
}

/// GPU resource contents initialization state.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceInitialization {
    /// The resource contents have not been initialized.
    Uninitialized,
    /// The resource contents have been initialized by a backend-defined path.
    Initialized,
    /// Initialization state has not been established.
    Unknown,
}

/// Backend-neutral initialization strategy.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InitializationStrategy {
    /// Apple Metal render pass clear used as a one-time initialization write.
    MetalRenderPassClear,
    /// Reserved for future producers that fully initialize every texel.
    ExternalProducerFullWrite,
    /// No initialization strategy has been planned.
    NotPlanned,
}

/// Backend-neutral clear color used by initialization strategies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClearColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl ClearColor {
    /// Transparent black.
    pub const TRANSPARENT_BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };

    /// Validates that every channel is finite.
    pub fn validate(self, backend: BackendKind) -> Result<(), TextureTimeError> {
        if !self.r.is_finite() {
            return Err(TextureTimeError::InvalidInitialization {
                backend,
                reason: "clear color red channel must be finite",
            });
        }

        if !self.g.is_finite() {
            return Err(TextureTimeError::InvalidInitialization {
                backend,
                reason: "clear color green channel must be finite",
            });
        }

        if !self.b.is_finite() {
            return Err(TextureTimeError::InvalidInitialization {
                backend,
                reason: "clear color blue channel must be finite",
            });
        }

        if !self.a.is_finite() {
            return Err(TextureTimeError::InvalidInitialization {
                backend,
                reason: "clear color alpha channel must be finite",
            });
        }

        Ok(())
    }
}

impl Default for ClearColor {
    fn default() -> Self {
        Self::TRANSPARENT_BLACK
    }
}

/// Whether a backend-private native resource is ready for future wgpu wrapping.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuWrapReadiness {
    /// All preflight requirements for wrapping have been satisfied.
    Ready,
    /// One or more preflight requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for future wgpu wrapping preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgpuWrapReadinessReport {
    /// Overall readiness after evaluating all preflight inputs.
    pub readiness: WgpuWrapReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Current resource lifecycle.
    pub lifecycle: ResourceLifecycle,
    /// Current resource contents initialization state.
    pub initialization: ResourceInitialization,
    /// Whether the wgpu descriptor matches the backend-native descriptor.
    pub descriptor_matches: bool,
    /// Whether the backend-native object is tied to the same internal device.
    pub device_identity_confirmed: bool,
    /// Whether a backend synchronization path has been planned.
    pub synchronization_planned: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuWrapReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback contract.
    pub const fn new(
        readiness: WgpuWrapReadiness,
        backend: BackendKind,
        lifecycle: ResourceLifecycle,
        initialization: ResourceInitialization,
        descriptor_matches: bool,
        device_identity_confirmed: bool,
        synchronization_planned: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            lifecycle,
            initialization,
            descriptor_matches,
            device_identity_confirmed,
            synchronization_planned,
            supports_cpu_fallback: false,
        }
    }
}

/// Whether a backend-private resource is ready for future GL write target
/// creation.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlWriteTargetReadiness {
    /// All preflight requirements for GL target creation have been satisfied.
    Ready,
    /// One or more preflight requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for future GL write target creation preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlWriteTargetReadinessReport {
    /// Overall readiness after evaluating all preflight inputs.
    pub readiness: GlWriteTargetReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Platform being evaluated.
    pub platform: PlatformKind,
    /// Current resource lifecycle.
    pub lifecycle: ResourceLifecycle,
    /// Current resource ownership.
    pub ownership: ResourceOwnership,
    /// Current resource contents initialization state.
    pub initialization: ResourceInitialization,
    /// Current CPU-side access state.
    pub access_state: AccessState,
    /// Whether the GL target recipe matches the backend-native descriptor.
    pub descriptor_matches: bool,
    /// Whether current-context evidence was supplied.
    pub gl_context_current: bool,
    /// Whether a backend GL binding path has been planned.
    pub binding_path_planned: bool,
    /// Whether a backend synchronization path has been planned.
    pub synchronization_planned: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl GlWriteTargetReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: GlWriteTargetReadiness,
        backend: BackendKind,
        platform: PlatformKind,
        lifecycle: ResourceLifecycle,
        ownership: ResourceOwnership,
        initialization: ResourceInitialization,
        access_state: AccessState,
        descriptor_matches: bool,
        gl_context_current: bool,
        binding_path_planned: bool,
        synchronization_planned: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            platform,
            lifecycle,
            ownership,
            initialization,
            access_state,
            descriptor_matches,
            gl_context_current,
            binding_path_planned,
            synchronization_planned,
            supports_cpu_fallback: false,
        }
    }
}

/// Whether a backend-private wgpu read lease can be created.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuReadLeaseReadiness {
    /// All preflight requirements for private wgpu read leasing have been
    /// satisfied.
    Ready,
    /// One or more read lease requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for private wgpu read lease preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgpuReadLeaseReadinessReport {
    /// Overall readiness after evaluating all read lease inputs.
    pub readiness: WgpuReadLeaseReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Current backend resource lifecycle.
    pub lifecycle: ResourceLifecycle,
    /// Current resource ownership.
    pub ownership: ResourceOwnership,
    /// Current resource contents initialization state.
    pub initialization: ResourceInitialization,
    /// Current CPU-side access state.
    pub access_state: AccessState,
    /// Current cross-API synchronization state.
    pub sync_state: CrossApiSyncState,
    /// Whether the view descriptor matches the private wgpu texture.
    pub descriptor_matches: bool,
    /// Whether the private wgpu texture can be used as a binding.
    pub texture_usage_allows_binding: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuReadLeaseReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: WgpuReadLeaseReadiness,
        backend: BackendKind,
        lifecycle: ResourceLifecycle,
        ownership: ResourceOwnership,
        initialization: ResourceInitialization,
        access_state: AccessState,
        sync_state: CrossApiSyncState,
        descriptor_matches: bool,
        texture_usage_allows_binding: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            lifecycle,
            ownership,
            initialization,
            access_state,
            sync_state,
            descriptor_matches,
            texture_usage_allows_binding,
            supports_cpu_fallback: false,
        }
    }
}

/// Whether a backend-private sampled binding package can be created.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuSampledBindingReadiness {
    /// All preflight requirements for private sampled binding have been
    /// satisfied.
    Ready,
    /// One or more sampled binding requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for private sampled binding package preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgpuSampledBindingReadinessReport {
    /// Overall readiness after evaluating all sampled binding inputs.
    pub readiness: WgpuSampledBindingReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Current backend resource lifecycle.
    pub lifecycle: ResourceLifecycle,
    /// Current resource ownership.
    pub ownership: ResourceOwnership,
    /// Current resource contents initialization state.
    pub initialization: ResourceInitialization,
    /// Current CPU-side access state before lease creation.
    pub access_state: AccessState,
    /// Current cross-API synchronization state.
    pub sync_state: CrossApiSyncState,
    /// Whether private wgpu read lease preflight is ready.
    pub read_lease_ready: bool,
    /// Whether the private wgpu texture can be used as a binding.
    pub texture_usage_allows_binding: bool,
    /// Whether the private sampler plan is available.
    pub sampler_planned: bool,
    /// Whether the private bind group layout plan is available.
    pub bind_group_layout_planned: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuSampledBindingReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: WgpuSampledBindingReadiness,
        backend: BackendKind,
        lifecycle: ResourceLifecycle,
        ownership: ResourceOwnership,
        initialization: ResourceInitialization,
        access_state: AccessState,
        sync_state: CrossApiSyncState,
        read_lease_ready: bool,
        texture_usage_allows_binding: bool,
        sampler_planned: bool,
        bind_group_layout_planned: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            lifecycle,
            ownership,
            initialization,
            access_state,
            sync_state,
            read_lease_ready,
            texture_usage_allows_binding,
            sampler_planned,
            bind_group_layout_planned,
            supports_cpu_fallback: false,
        }
    }
}

/// Whether a backend-private render pipeline package can be created.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuRenderPipelineReadiness {
    /// All preflight requirements for private render pipeline creation have
    /// been satisfied.
    Ready,
    /// One or more render pipeline package requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for private render pipeline package preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgpuRenderPipelineReadinessReport {
    /// Overall readiness after evaluating all render pipeline inputs.
    pub readiness: WgpuRenderPipelineReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Whether private sampled binding package preflight is ready.
    pub sampled_binding_ready: bool,
    /// Color target format planned for the render pipeline.
    pub color_target_format: TextureTimeFormat,
    /// Whether a private shader module plan is available.
    pub shader_planned: bool,
    /// Whether a private pipeline layout plan is available.
    pub pipeline_layout_planned: bool,
    /// Whether a private render pipeline plan is available.
    pub render_pipeline_planned: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuRenderPipelineReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    pub const fn new(
        readiness: WgpuRenderPipelineReadiness,
        backend: BackendKind,
        sampled_binding_ready: bool,
        color_target_format: TextureTimeFormat,
        shader_planned: bool,
        pipeline_layout_planned: bool,
        render_pipeline_planned: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            sampled_binding_ready,
            color_target_format,
            shader_planned,
            pipeline_layout_planned,
            render_pipeline_planned,
            supports_cpu_fallback: false,
        }
    }
}

/// Whether backend-private render pass encoding can be performed.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuRenderPassEncodingReadiness {
    /// All preflight requirements for private render pass encoding have been
    /// satisfied.
    Ready,
    /// One or more render pass encoding requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for private render pass encoding preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgpuRenderPassEncodingReadinessReport {
    /// Overall readiness after evaluating all render pass encoding inputs.
    pub readiness: WgpuRenderPassEncodingReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Whether private sampled binding package preflight is ready.
    pub sampled_binding_ready: bool,
    /// Whether private render pipeline package preflight is ready.
    pub render_pipeline_ready: bool,
    /// CPU-side access state during the sampled binding package lifetime.
    pub access_state: AccessState,
    /// Cross-API synchronization state during encoding.
    pub sync_state: CrossApiSyncState,
    /// Caller-provided output format planned for the render pass.
    pub output_format: TextureTimeFormat,
    /// Whether the output load operation is planned.
    pub output_load_op_planned: bool,
    /// Whether the output store operation is planned.
    pub output_store_op_planned: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuRenderPassEncodingReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: WgpuRenderPassEncodingReadiness,
        backend: BackendKind,
        sampled_binding_ready: bool,
        render_pipeline_ready: bool,
        access_state: AccessState,
        sync_state: CrossApiSyncState,
        output_format: TextureTimeFormat,
        output_load_op_planned: bool,
        output_store_op_planned: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            sampled_binding_ready,
            render_pipeline_ready,
            access_state,
            sync_state,
            output_format,
            output_load_op_planned,
            output_store_op_planned,
            supports_cpu_fallback: false,
        }
    }
}

/// Load policy for a caller-provided wgpu render output attachment.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuRenderOutputLoadPolicy {
    /// Preserve existing output attachment contents.
    Load,
    /// Clear to transparent black before drawing. Reserved for a later phase.
    ClearTransparent,
}

/// Store policy for a caller-provided wgpu render output attachment.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuRenderOutputStorePolicy {
    /// Store render pass output in the attachment.
    Store,
}

/// Strategy used by backend-private wgpu command submission.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuSubmissionStrategy {
    /// Submit commands and block with `Device::poll` until completion is
    /// proven.
    BlockingDevicePoll,
    /// No submission strategy has been selected.
    NotPlanned,
}

/// Finite timeout for backend-private wgpu submission completion waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuSubmissionWaitConfig {
    /// Timeout in nanoseconds. Zero is invalid.
    pub timeout_ns: u64,
}

impl Default for WgpuSubmissionWaitConfig {
    fn default() -> Self {
        Self {
            timeout_ns: 1_000_000_000,
        }
    }
}

impl WgpuSubmissionWaitConfig {
    /// Validates that the submission wait has a finite nonzero timeout.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        if self.timeout_ns == 0 {
            Err(TextureTimeError::InvalidWgpuSubmissionConfig {
                reason: "wgpu submission wait timeout must be greater than zero",
            })
        } else {
            Ok(())
        }
    }
}

/// Whether backend-private wgpu command submission can be performed.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuCommandSubmissionReadiness {
    /// All preflight requirements for private command submission have been
    /// satisfied.
    Ready,
    /// One or more command submission requirements are not yet satisfied.
    NotReady,
}

/// Backend-neutral report for private wgpu command submission preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WgpuCommandSubmissionReadinessReport {
    /// Overall readiness after evaluating all command submission inputs.
    pub readiness: WgpuCommandSubmissionReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Whether private sampled binding package preflight is ready.
    pub sampled_binding_ready: bool,
    /// Whether private render pipeline package preflight is ready.
    pub render_pipeline_ready: bool,
    /// Whether private render pass encoding preflight is ready.
    pub render_pass_encoding_ready: bool,
    /// Whether a caller-provided output view is available.
    pub output_view_provided: bool,
    /// Whether a caller-provided queue is available.
    pub queue_provided: bool,
    /// Cross-API synchronization state before submission.
    pub sync_state: CrossApiSyncState,
    /// CPU-side access state while the sampled binding package is alive.
    pub access_state: AccessState,
    /// Submission strategy being evaluated.
    pub strategy: WgpuSubmissionStrategy,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuCommandSubmissionReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: WgpuCommandSubmissionReadiness,
        backend: BackendKind,
        sampled_binding_ready: bool,
        render_pipeline_ready: bool,
        render_pass_encoding_ready: bool,
        output_view_provided: bool,
        queue_provided: bool,
        sync_state: CrossApiSyncState,
        access_state: AccessState,
        strategy: WgpuSubmissionStrategy,
    ) -> Self {
        Self {
            readiness,
            backend,
            sampled_binding_ready,
            render_pipeline_ready,
            render_pass_encoding_ready,
            output_view_provided,
            queue_provided,
            sync_state,
            access_state,
            strategy,
            supports_cpu_fallback: false,
        }
    }
}

/// Diagnostic stage for backend-private frame orchestration.
///
/// A stage is not a GPU handle and does not imply public resource access.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FramePipelineStage {
    /// The frame pipeline has not started.
    NotStarted,
    /// The backend is blitting from the GL producer into the private GL target.
    GlProducerBlit,
    /// The backend is waiting for GL writes to become safe for wgpu reads.
    GlToWgpuSynchronization,
    /// The backend is creating the private sampled binding package.
    SampledBindingPackage,
    /// The backend is creating the private sampling pipeline package.
    SamplingPipelinePackage,
    /// The backend is submitting the private wgpu sampled render pass.
    WgpuSubmission,
    /// The private frame pipeline completed successfully.
    Completed,
    /// The private frame pipeline failed.
    Failed,
}

/// Whether backend-private frame orchestration can start.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FramePipelineReadiness {
    /// All preflight requirements for private frame orchestration are met.
    Ready,
    /// One or more frame orchestration requirements are not yet met.
    NotReady,
}

/// Backend-neutral report for private frame orchestration preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePipelineReadinessReport {
    /// Overall readiness after evaluating frame pipeline inputs.
    pub readiness: FramePipelineReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Platform being evaluated.
    pub platform: PlatformKind,
    /// Lifecycle of the GL write target at frame start.
    pub target_lifecycle: ResourceLifecycle,
    /// Ownership of the target resource chain.
    pub ownership: ResourceOwnership,
    /// Initialization state of the target resource chain.
    pub initialization: ResourceInitialization,
    /// CPU-side access state at frame start.
    pub access_state: AccessState,
    /// Cross-API sync state at frame start.
    pub sync_state: CrossApiSyncState,
    /// Whether a caller-provided output view is available.
    pub output_view_provided: bool,
    /// Whether a caller-provided queue is available.
    pub queue_provided: bool,
    /// Whether current GL context evidence is available.
    pub gl_context_current: bool,
    /// Whether the private GL producer blit stage can run.
    pub can_blit_from_current_read_framebuffer: bool,
    /// Whether the private GL-to-wgpu synchronization stage can run.
    pub can_synchronize_gl_to_wgpu: bool,
    /// Whether the private sampled binding package stage can run.
    pub can_create_sampled_binding_package: bool,
    /// Whether the private sampling pipeline package stage can run.
    pub can_create_sampling_pipeline_package: bool,
    /// Whether the private command submission stage can run.
    pub can_submit_wgpu_commands: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl FramePipelineReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: FramePipelineReadiness,
        backend: BackendKind,
        platform: PlatformKind,
        target_lifecycle: ResourceLifecycle,
        ownership: ResourceOwnership,
        initialization: ResourceInitialization,
        access_state: AccessState,
        sync_state: CrossApiSyncState,
        output_view_provided: bool,
        queue_provided: bool,
        gl_context_current: bool,
        can_blit_from_current_read_framebuffer: bool,
        can_synchronize_gl_to_wgpu: bool,
        can_create_sampled_binding_package: bool,
        can_create_sampling_pipeline_package: bool,
        can_submit_wgpu_commands: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            platform,
            target_lifecycle,
            ownership,
            initialization,
            access_state,
            sync_state,
            output_view_provided,
            queue_provided,
            gl_context_current,
            can_blit_from_current_read_framebuffer,
            can_synchronize_gl_to_wgpu,
            can_create_sampled_binding_package,
            can_create_sampling_pipeline_package,
            can_submit_wgpu_commands,
            supports_cpu_fallback: false,
        }
    }
}

/// Whether backend-private surface frame presentation can start.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SurfaceFrameReadiness {
    /// All preflight requirements for private surface frame presentation are met.
    Ready,
    /// One or more surface frame presentation requirements are not yet met.
    NotReady,
}

/// Backend-neutral report for private surface frame preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceFrameReadinessReport {
    /// Overall readiness after evaluating surface frame inputs.
    pub readiness: SurfaceFrameReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Platform being evaluated.
    pub platform: PlatformKind,
    /// Whether the private frame pipeline can run.
    pub frame_pipeline_ready: bool,
    /// Whether a caller-provided, already-configured surface is available.
    pub surface_provided: bool,
    /// Whether a caller-provided queue is available.
    pub queue_provided: bool,
    /// Format of the caller-configured surface.
    pub surface_format: TextureTimeFormat,
    /// Whether the backend plans to create an output view from the acquired frame.
    pub output_view_created: bool,
    /// Whether presentation is planned after successful frame completion.
    pub present_planned: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl SurfaceFrameReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: SurfaceFrameReadiness,
        backend: BackendKind,
        platform: PlatformKind,
        frame_pipeline_ready: bool,
        surface_provided: bool,
        queue_provided: bool,
        surface_format: TextureTimeFormat,
        output_view_created: bool,
        present_planned: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            platform,
            frame_pipeline_ready,
            surface_provided,
            queue_provided,
            surface_format,
            output_view_created,
            present_planned,
            supports_cpu_fallback: false,
        }
    }
}

/// Diagnostic stage for backend-private resource construction.
///
/// A stage is not a GPU handle and does not imply public resource access.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceConstructionStage {
    /// The construction pipeline has not started.
    NotStarted,
    /// The backend is validating the planned shared texture description.
    PlanSharedTexture,
    /// The backend is allocating native shared storage.
    AllocateNativeStorage,
    /// The backend is creating a native texture view over that storage.
    CreateNativeTextureView,
    /// The backend is initializing native texture contents.
    InitializeNativeContents,
    /// The backend is wrapping the initialized texture for wgpu.
    WrapForWgpu,
    /// The backend is creating the private GL write target.
    CreateGlWriteTarget,
    /// The private construction pipeline completed successfully.
    Completed,
    /// The private construction pipeline failed.
    Failed,
}

/// Whether backend-private resource construction can start.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceConstructionReadiness {
    /// All preflight requirements for private construction are met.
    Ready,
    /// One or more construction requirements are not yet met.
    NotReady,
}

/// Backend-neutral report for private resource construction preflight.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceConstructionReadinessReport {
    /// Overall readiness after evaluating construction inputs.
    pub readiness: ResourceConstructionReadiness,
    /// Backend being evaluated.
    pub backend: BackendKind,
    /// Platform being evaluated.
    pub platform: PlatformKind,
    /// Whether the shared texture descriptor is valid.
    pub descriptor_valid: bool,
    /// Whether an interop plan is available.
    pub interop_plan_available: bool,
    /// Whether HAL access was available during planning.
    pub hal_access_available: bool,
    /// Whether current GL context evidence is available.
    pub gl_context_current: bool,
    /// Whether a native construction description is available.
    pub construction_description_available: bool,
    /// Whether the Apple IOSurface plan is available.
    pub apple_iosurface_plan_available: bool,
    /// Whether the Apple Metal texture plan is available.
    pub apple_metal_texture_plan_available: bool,
    /// Whether the Apple wgpu wrap preflight plan is available.
    pub apple_wgpu_wrap_preflight_available: bool,
    /// Whether the Apple GL target plan is available.
    pub apple_gl_target_plan_available: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl ResourceConstructionReadinessReport {
    /// Creates a readiness report while preserving the no-CPU-fallback
    /// contract.
    #[allow(clippy::too_many_arguments)]
    pub const fn new(
        readiness: ResourceConstructionReadiness,
        backend: BackendKind,
        platform: PlatformKind,
        descriptor_valid: bool,
        interop_plan_available: bool,
        hal_access_available: bool,
        gl_context_current: bool,
        construction_description_available: bool,
        apple_iosurface_plan_available: bool,
        apple_metal_texture_plan_available: bool,
        apple_wgpu_wrap_preflight_available: bool,
        apple_gl_target_plan_available: bool,
    ) -> Self {
        Self {
            readiness,
            backend,
            platform,
            descriptor_valid,
            interop_plan_available,
            hal_access_available,
            gl_context_current,
            construction_description_available,
            apple_iosurface_plan_available,
            apple_metal_texture_plan_available,
            apple_wgpu_wrap_preflight_available,
            apple_gl_target_plan_available,
            supports_cpu_fallback: false,
        }
    }
}

/// Filter mode used by backend-private wgpu sampler plans.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WgpuSamplerFilter {
    /// Nearest-neighbor filtering.
    Nearest,
    /// Linear filtering.
    Linear,
}

/// Backend-neutral private sampler plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuSamplerPlan {
    /// Magnification filter.
    pub mag_filter: WgpuSamplerFilter,
    /// Minification filter.
    pub min_filter: WgpuSamplerFilter,
}

impl WgpuSamplerPlan {
    /// Conservative Phase 18 nearest-neighbor sampler plan.
    pub const NEAREST: Self = Self {
        mag_filter: WgpuSamplerFilter::Nearest,
        min_filter: WgpuSamplerFilter::Nearest,
    };
}

impl Default for WgpuSamplerPlan {
    fn default() -> Self {
        Self::NEAREST
    }
}

/// Cross-API visibility state after backend-private operations.
///
/// This is not GPU synchronization. It records when a future backend
/// synchronization operation is required before another API observes the
/// resource.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossApiSyncState {
    /// No pending cross-API write is known.
    Clean,
    /// GL has written the resource; wgpu must wait through a future backend
    /// synchronization path before reading it.
    GlWritePendingWgpuSync,
    /// Reserved for future flows where GL must wait after wgpu-side access.
    WgpuReadPendingGlSync,
    /// State could not be proven.
    Unknown,
}

/// Rectangle used for backend-private GL blit operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl GlRect {
    /// Creates a GL rectangle from inclusive/exclusive endpoint coordinates.
    pub const fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> Self {
        Self { x0, y0, x1, y1 }
    }

    /// Validates that the rectangle covers a non-empty area.
    pub fn validate_non_empty(&self) -> Result<(), TextureTimeError> {
        self.validate_non_empty_for_backend(BackendKind::Unknown)
    }

    /// Validates that the rectangle covers a non-empty area for a backend.
    pub fn validate_non_empty_for_backend(
        &self,
        backend: BackendKind,
    ) -> Result<(), TextureTimeError> {
        if self.x0 == self.x1 || self.y0 == self.y1 {
            return Err(TextureTimeError::InvalidGlWrite {
                backend,
                reason: "GL blit source rectangle must be non-empty",
            });
        }

        Ok(())
    }
}

/// GL blit filtering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlBlitFilter {
    /// Nearest-neighbor filtering.
    Nearest,
    /// Linear filtering.
    Linear,
}

/// Result of a backend-private GL producer write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GlWriteOutcome {
    /// Whether the operation wrote the full destination surface.
    pub wrote_full_surface: bool,
    /// Cross-API synchronization state after the operation.
    pub sync_state: CrossApiSyncState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl GlWriteOutcome {
    /// Successful Phase 15 full-surface GL write outcome.
    pub const fn full_surface_pending_wgpu_sync() -> Self {
        Self {
            wrote_full_surface: true,
            sync_state: CrossApiSyncState::GlWritePendingWgpuSync,
            supports_cpu_fallback: false,
        }
    }
}

/// Backend-neutral cross-API synchronization strategy.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossApiSynchronizationStrategy {
    /// macOS GL fence followed by a blocking client wait.
    MacOsGlFenceClientWait,
    /// No synchronization strategy is planned.
    NotPlanned,
}

/// Direction of a cross-API synchronization operation.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CrossApiSynchronizationDirection {
    /// Synchronize a GL producer write before future wgpu reads.
    GlToWgpu,
    /// Reserved for future wgpu-to-GL ordering.
    WgpuToGl,
}

/// Blocking cross-API synchronization wait configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CrossApiSyncWaitConfig {
    /// Timeout in nanoseconds. Zero is invalid.
    pub timeout_ns: u64,
}

impl CrossApiSyncWaitConfig {
    /// Validates the wait configuration.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        if self.timeout_ns == 0 {
            return Err(TextureTimeError::InvalidSynchronizationConfig {
                reason: "cross-API synchronization timeout must be greater than zero",
            });
        }

        Ok(())
    }
}

impl Default for CrossApiSyncWaitConfig {
    fn default() -> Self {
        Self {
            timeout_ns: 1_000_000_000,
        }
    }
}

/// Backend-neutral configuration for one private frame pipeline run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FramePipelineConfig {
    /// Source rectangle in the caller-bound GL_READ_FRAMEBUFFER.
    pub gl_source_rect: GlRect,
    /// GL color blit filter.
    pub gl_filter: GlBlitFilter,
    /// Wait config for GL-to-wgpu synchronization.
    pub gl_to_wgpu_sync_wait: CrossApiSyncWaitConfig,
    /// Wait config for wgpu submission completion.
    pub wgpu_submission_wait: WgpuSubmissionWaitConfig,
    /// Private wgpu sampler plan.
    pub sampler_plan: WgpuSamplerPlan,
    /// Output attachment load policy.
    pub output_load_policy: WgpuRenderOutputLoadPolicy,
    /// Output attachment store policy.
    pub output_store_policy: WgpuRenderOutputStorePolicy,
    /// Caller-provided output view format.
    pub output_format: TextureTimeFormat,
}

impl FramePipelineConfig {
    /// Creates a conservative Phase 22 frame pipeline config.
    pub const fn new(gl_source_rect: GlRect, output_format: TextureTimeFormat) -> Self {
        Self {
            gl_source_rect,
            gl_filter: GlBlitFilter::Nearest,
            gl_to_wgpu_sync_wait: CrossApiSyncWaitConfig {
                timeout_ns: 1_000_000_000,
            },
            wgpu_submission_wait: WgpuSubmissionWaitConfig {
                timeout_ns: 1_000_000_000,
            },
            sampler_plan: WgpuSamplerPlan::NEAREST,
            output_load_policy: WgpuRenderOutputLoadPolicy::Load,
            output_store_policy: WgpuRenderOutputStorePolicy::Store,
            output_format,
        }
    }

    /// Validates frame-level configuration that does not depend on backend
    /// private objects.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        self.gl_source_rect
            .validate_non_empty_for_backend(BackendKind::Metal)
            .map_err(|_| TextureTimeError::InvalidFramePipelineConfig {
                reason: "frame pipeline GL source rectangle must be non-empty",
            })?;
        self.gl_to_wgpu_sync_wait.validate()?;
        self.wgpu_submission_wait.validate()?;
        Ok(())
    }
}

/// Backend-neutral configuration for one private surface frame run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SurfaceFrameConfig {
    /// Private frame pipeline configuration.
    pub frame: FramePipelineConfig,
    /// Caller-configured surface format.
    pub surface_format: TextureTimeFormat,
}

impl SurfaceFrameConfig {
    /// Creates a private surface frame config.
    pub const fn new(frame: FramePipelineConfig, surface_format: TextureTimeFormat) -> Self {
        Self {
            frame,
            surface_format,
        }
    }

    /// Validates surface-frame configuration that does not depend on backend
    /// private objects.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        self.frame
            .validate()
            .map_err(|_| TextureTimeError::InvalidSurfaceFrameConfig {
                reason: "surface frame contains invalid private frame configuration",
            })?;
        if self.frame.output_format != self.surface_format {
            return Err(TextureTimeError::InvalidSurfaceFrameConfig {
                reason: "surface format must match frame output format",
            });
        }

        Ok(())
    }
}

/// Backend-neutral configuration for private resource construction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResourceConstructionConfig {
    /// Native initialization strategy for the constructed resource.
    pub initialization_strategy: InitializationStrategy,
    /// Clear color used by the initial native contents write.
    pub clear_color: ClearColor,
}

impl ResourceConstructionConfig {
    /// Creates a private construction config.
    pub const fn new(
        initialization_strategy: InitializationStrategy,
        clear_color: ClearColor,
    ) -> Self {
        Self {
            initialization_strategy,
            clear_color,
        }
    }

    /// Validates construction configuration that does not depend on backend
    /// private objects.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        if self.initialization_strategy != InitializationStrategy::MetalRenderPassClear {
            return Err(TextureTimeError::InvalidResourceConstructionConfig {
                reason: "private Apple construction requires MetalRenderPassClear initialization",
            });
        }

        self.clear_color.validate(BackendKind::Metal).map_err(|_| {
            TextureTimeError::InvalidResourceConstructionConfig {
                reason: "private Apple construction clear color must be finite",
            }
        })
    }
}

impl Default for ResourceConstructionConfig {
    fn default() -> Self {
        Self {
            initialization_strategy: InitializationStrategy::MetalRenderPassClear,
            clear_color: ClearColor::TRANSPARENT_BLACK,
        }
    }
}

/// Result of a backend-private cross-API synchronization operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CrossApiSyncOutcome {
    /// Synchronization direction.
    pub direction: CrossApiSynchronizationDirection,
    /// Synchronization strategy.
    pub strategy: CrossApiSynchronizationStrategy,
    /// State before synchronization.
    pub previous_state: CrossApiSyncState,
    /// State after synchronization.
    pub next_state: CrossApiSyncState,
    /// Whether the operation waited for GPU completion.
    pub waited_on_gpu_completion: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl CrossApiSyncOutcome {
    /// Successful macOS GL-to-wgpu blocking synchronization outcome.
    pub const fn macos_gl_to_wgpu_blocking_success(previous_state: CrossApiSyncState) -> Self {
        Self {
            direction: CrossApiSynchronizationDirection::GlToWgpu,
            strategy: CrossApiSynchronizationStrategy::MacOsGlFenceClientWait,
            previous_state,
            next_state: CrossApiSyncState::Clean,
            waited_on_gpu_completion: true,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of a backend-private wgpu read lease creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuReadLeaseOutcome {
    /// CPU-side access state while the lease is alive.
    pub access_state_during_lease: AccessState,
    /// Cross-API synchronization state during the lease.
    pub sync_state: CrossApiSyncState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuReadLeaseOutcome {
    /// Successful private wgpu read lease outcome.
    pub const fn private_clean_wgpu_read() -> Self {
        Self {
            access_state_during_lease: AccessState::WgpuReading,
            sync_state: CrossApiSyncState::Clean,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of backend-private sampled binding package creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuSampledBindingOutcome {
    /// CPU-side access state while the package is alive.
    pub access_state_during_binding: AccessState,
    /// Cross-API synchronization state during the package lifetime.
    pub sync_state: CrossApiSyncState,
    /// Sampler magnification filter used by the private package.
    pub sampler_filter: WgpuSamplerFilter,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuSampledBindingOutcome {
    /// Successful Phase 18 nearest-sampled package outcome.
    pub const fn private_clean_nearest_sampled_binding() -> Self {
        Self {
            access_state_during_binding: AccessState::WgpuReading,
            sync_state: CrossApiSyncState::Clean,
            sampler_filter: WgpuSamplerFilter::Nearest,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of backend-private sampled render pipeline package creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuRenderPipelineOutcome {
    /// Color target format planned for the private pipeline.
    pub color_target_format: TextureTimeFormat,
    /// Bind group index used by the private sampled binding package.
    pub sampled_binding_group_index: u32,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuRenderPipelineOutcome {
    /// Successful Phase 19 sampled render pipeline package outcome.
    pub const fn private_sampled_pipeline(
        color_target_format: TextureTimeFormat,
        sampled_binding_group_index: u32,
    ) -> Self {
        Self {
            color_target_format,
            sampled_binding_group_index,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of backend-private render pass command encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuRenderPassEncodingOutcome {
    /// Whether the helper encoded the fullscreen triangle draw.
    pub drew_fullscreen_triangle: bool,
    /// Bind group index used by the private sampled binding package.
    pub sampled_binding_group_index: u32,
    /// Cross-API synchronization state during encoding.
    pub sync_state: CrossApiSyncState,
    /// CPU-side access state during encoding.
    pub access_state_during_encoding: AccessState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuRenderPassEncodingOutcome {
    /// Successful Phase 20 render pass encoding outcome.
    pub const fn private_fullscreen_triangle_sampled_encoding(
        sampled_binding_group_index: u32,
    ) -> Self {
        Self {
            drew_fullscreen_triangle: true,
            sampled_binding_group_index,
            sync_state: CrossApiSyncState::Clean,
            access_state_during_encoding: AccessState::WgpuReading,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of backend-private wgpu command submission and completion wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WgpuCommandSubmissionOutcome {
    /// Submission strategy used by the backend.
    pub strategy: WgpuSubmissionStrategy,
    /// Whether a command buffer was submitted.
    pub submitted: bool,
    /// Whether completion was proven before returning.
    pub waited_for_completion: bool,
    /// Cross-API synchronization state before submission began.
    pub previous_sync_state: CrossApiSyncState,
    /// Cross-API synchronization state after completion proof.
    pub next_sync_state: CrossApiSyncState,
    /// CPU-side access state while submitting and waiting.
    pub access_state_during_submission: AccessState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl WgpuCommandSubmissionOutcome {
    /// Successful Phase 21 blocking submission outcome.
    pub const fn blocking_device_poll_success(previous_sync_state: CrossApiSyncState) -> Self {
        Self {
            strategy: WgpuSubmissionStrategy::BlockingDevicePoll,
            submitted: true,
            waited_for_completion: true,
            previous_sync_state,
            next_sync_state: CrossApiSyncState::Clean,
            access_state_during_submission: AccessState::WgpuReading,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of one backend-private frame pipeline orchestration run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FramePipelineOutcome {
    /// Backend used by the frame pipeline.
    pub backend: BackendKind,
    /// Platform used by the frame pipeline.
    pub platform: PlatformKind,
    /// Whether the full private frame pipeline completed.
    pub completed: bool,
    /// Last stage reached by the frame pipeline.
    pub last_stage: FramePipelineStage,
    /// Outcome from the GL producer write stage, when reached.
    pub gl_write_outcome: Option<GlWriteOutcome>,
    /// Outcome from GL-to-wgpu synchronization, when reached.
    pub gl_to_wgpu_sync_outcome: Option<CrossApiSyncOutcome>,
    /// Outcome from wgpu command submission, when reached and completed.
    pub wgpu_submission_outcome: Option<WgpuCommandSubmissionOutcome>,
    /// Final cross-API synchronization state after the run.
    pub final_sync_state: CrossApiSyncState,
    /// Final CPU-side access state after the run.
    pub final_access_state: AccessState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl FramePipelineOutcome {
    /// Successful Phase 22 private Apple frame pipeline outcome.
    pub const fn completed_macos_metal(
        gl_write_outcome: GlWriteOutcome,
        gl_to_wgpu_sync_outcome: CrossApiSyncOutcome,
        wgpu_submission_outcome: WgpuCommandSubmissionOutcome,
    ) -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            completed: true,
            last_stage: FramePipelineStage::Completed,
            gl_write_outcome: Some(gl_write_outcome),
            gl_to_wgpu_sync_outcome: Some(gl_to_wgpu_sync_outcome),
            wgpu_submission_outcome: Some(wgpu_submission_outcome),
            final_sync_state: CrossApiSyncState::Clean,
            final_access_state: AccessState::Idle,
            supports_cpu_fallback: false,
        }
    }

    /// Failed private Apple frame pipeline outcome for diagnostics and tests.
    pub const fn failed_macos_metal(
        last_stage: FramePipelineStage,
        gl_write_outcome: Option<GlWriteOutcome>,
        gl_to_wgpu_sync_outcome: Option<CrossApiSyncOutcome>,
        wgpu_submission_outcome: Option<WgpuCommandSubmissionOutcome>,
        final_sync_state: CrossApiSyncState,
        final_access_state: AccessState,
    ) -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            completed: false,
            last_stage,
            gl_write_outcome,
            gl_to_wgpu_sync_outcome,
            wgpu_submission_outcome,
            final_sync_state,
            final_access_state,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of one backend-private surface frame run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SurfaceFrameOutcome {
    /// Backend used by the surface frame helper.
    pub backend: BackendKind,
    /// Platform used by the surface frame helper.
    pub platform: PlatformKind,
    /// Whether the helper acquired a surface texture.
    pub acquired_surface_texture: bool,
    /// Whether the private frame pipeline encoded, submitted, and completed.
    pub encoded_and_submitted_frame: bool,
    /// Whether the private frame pipeline waited for submission completion.
    pub waited_for_completion: bool,
    /// Whether the acquired surface texture was presented.
    pub presented: bool,
    /// Outcome from the private frame pipeline, when it completed.
    pub frame_outcome: Option<FramePipelineOutcome>,
    /// Final cross-API synchronization state after the run.
    pub final_sync_state: CrossApiSyncState,
    /// Final CPU-side access state after the run.
    pub final_access_state: AccessState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl SurfaceFrameOutcome {
    /// Successful Phase 23 private Apple surface frame outcome.
    pub const fn completed_macos_metal(frame_outcome: FramePipelineOutcome) -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            acquired_surface_texture: true,
            encoded_and_submitted_frame: true,
            waited_for_completion: true,
            presented: true,
            frame_outcome: Some(frame_outcome),
            final_sync_state: CrossApiSyncState::Clean,
            final_access_state: AccessState::Idle,
            supports_cpu_fallback: false,
        }
    }

    /// Failed private Apple surface frame outcome for diagnostics and tests.
    pub const fn failed_macos_metal_after_acquisition(
        frame_outcome: Option<FramePipelineOutcome>,
        final_sync_state: CrossApiSyncState,
        final_access_state: AccessState,
    ) -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            acquired_surface_texture: true,
            encoded_and_submitted_frame: false,
            waited_for_completion: false,
            presented: false,
            frame_outcome,
            final_sync_state,
            final_access_state,
            supports_cpu_fallback: false,
        }
    }
}

/// Result of one backend-private resource construction run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceConstructionOutcome {
    /// Backend used by the construction pipeline.
    pub backend: BackendKind,
    /// Platform used by the construction pipeline.
    pub platform: PlatformKind,
    /// Whether the full private construction pipeline completed.
    pub completed: bool,
    /// Last stage reached by the construction pipeline.
    pub last_stage: ResourceConstructionStage,
    /// Final resource lifecycle after the run.
    pub final_lifecycle: ResourceLifecycle,
    /// Final resource ownership after the run.
    pub final_ownership: ResourceOwnership,
    /// Final initialization state after the run.
    pub final_initialization: ResourceInitialization,
    /// Final cross-API synchronization state after the run.
    pub final_sync_state: CrossApiSyncState,
    /// Final CPU-side access state after the run.
    pub final_access_state: AccessState,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl ResourceConstructionOutcome {
    /// Successful Phase 24 private Apple construction outcome.
    pub const fn completed_macos_metal() -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            completed: true,
            last_stage: ResourceConstructionStage::Completed,
            final_lifecycle: ResourceLifecycle::WrappedForGl,
            final_ownership: ResourceOwnership::TextureTimeOwned,
            final_initialization: ResourceInitialization::Initialized,
            final_sync_state: CrossApiSyncState::Clean,
            final_access_state: AccessState::Idle,
            supports_cpu_fallback: false,
        }
    }

    /// Failed private Apple construction outcome for diagnostics and tests.
    pub const fn failed_macos_metal(
        last_stage: ResourceConstructionStage,
        final_lifecycle: ResourceLifecycle,
        final_ownership: ResourceOwnership,
        final_initialization: ResourceInitialization,
        final_sync_state: CrossApiSyncState,
        final_access_state: AccessState,
    ) -> Self {
        Self {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            completed: false,
            last_stage,
            final_lifecycle,
            final_ownership,
            final_initialization,
            final_sync_state,
            final_access_state,
            supports_cpu_fallback: false,
        }
    }
}

/// CPU-side access state for GL writes and wgpu reads.
///
/// This models API access ordering only. It is not GPU synchronization.
#[non_exhaustive]
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccessState {
    /// No GL write or wgpu read access is active.
    #[default]
    Idle,
    /// GL write access is active.
    GlWriting,
    /// wgpu read access is active.
    WgpuReading,
    /// Access has been permanently poisoned.
    Poisoned,
}

/// Safe runtime tracker for CPU-side access ordering.
///
/// AccessTracker is not a substitute for GPU synchronization. Backend
/// implementations must still perform required GPU signal and wait operations.
#[derive(Debug, Default)]
pub struct AccessTracker {
    state: Cell<AccessState>,
}

impl AccessTracker {
    /// Creates an idle access tracker.
    pub fn new() -> Self {
        Self {
            state: Cell::new(AccessState::Idle),
        }
    }

    /// Returns the current CPU-side access state.
    pub fn state(&self) -> AccessState {
        self.state.get()
    }

    /// Begins GL write access if no conflicting access is active.
    pub fn begin_gl_write(&self) -> Result<GlWritePermit<'_>, TextureTimeError> {
        match self.state() {
            AccessState::Idle => {
                self.state.set(AccessState::GlWriting);
                Ok(GlWritePermit {
                    tracker: self,
                    _not_send_or_sync: PhantomData,
                })
            }
            AccessState::Poisoned => Err(TextureTimeError::ResourcePoisoned {
                reason: "access tracker is poisoned",
            }),
            current => Err(TextureTimeError::AccessConflict {
                current,
                requested: AccessState::GlWriting,
            }),
        }
    }

    /// Begins wgpu read access if no conflicting access is active.
    pub fn begin_wgpu_read(&self) -> Result<WgpuReadPermit<'_>, TextureTimeError> {
        match self.state() {
            AccessState::Idle => {
                self.state.set(AccessState::WgpuReading);
                Ok(WgpuReadPermit {
                    tracker: self,
                    _not_send_or_sync: PhantomData,
                })
            }
            AccessState::Poisoned => Err(TextureTimeError::ResourcePoisoned {
                reason: "access tracker is poisoned",
            }),
            current => Err(TextureTimeError::AccessConflict {
                current,
                requested: AccessState::WgpuReading,
            }),
        }
    }

    /// Permanently poisons the tracker.
    pub fn poison(&self) {
        self.state.set(AccessState::Poisoned);
    }
}

/// RAII guard for active GL write access.
///
/// ```compile_fail
/// fn assert_send<T: Send>() {}
/// assert_send::<texturetime_core::GlWritePermit<'static>>();
/// ```
///
/// ```compile_fail
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<texturetime_core::GlWritePermit<'static>>();
/// ```
#[derive(Debug)]
pub struct GlWritePermit<'a> {
    tracker: &'a AccessTracker,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl Drop for GlWritePermit<'_> {
    fn drop(&mut self) {
        if self.tracker.state() == AccessState::GlWriting {
            self.tracker.state.set(AccessState::Idle);
        }
    }
}

/// RAII guard for active wgpu read access.
///
/// ```compile_fail
/// fn assert_send<T: Send>() {}
/// assert_send::<texturetime_core::WgpuReadPermit<'static>>();
/// ```
///
/// ```compile_fail
/// fn assert_sync<T: Sync>() {}
/// assert_sync::<texturetime_core::WgpuReadPermit<'static>>();
/// ```
#[derive(Debug)]
pub struct WgpuReadPermit<'a> {
    tracker: &'a AccessTracker,
    _not_send_or_sync: PhantomData<Rc<()>>,
}

impl Drop for WgpuReadPermit<'_> {
    fn drop(&mut self) {
        if self.tracker.state() == AccessState::WgpuReading {
            self.tracker.state.set(AccessState::Idle);
        }
    }
}

/// Planned synchronization path for a backend interop path.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SynchronizationPath {
    /// Planned Vulkan external semaphore file descriptor path.
    VulkanExternalSemaphoreFd,
    /// Planned Direct3D shared fence path.
    Dx12SharedFence,
    /// Provisional Metal backend boundary synchronization plan.
    MetalBackendBoundary,
    /// No synchronization path is planned.
    NotPlanned,
}

/// Planned synchronization behavior for a backend interop path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SynchronizationPlan {
    /// Planned synchronization path.
    pub path: SynchronizationPath,
    /// Whether the producer side must explicitly signal completion.
    pub requires_explicit_signal: bool,
    /// Whether the consumer side must explicitly wait before access.
    pub requires_explicit_wait: bool,
    /// Always false. CPU fallback is outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl SynchronizationPlan {
    /// Creates a synchronization plan while preserving the no-CPU-fallback contract.
    pub const fn new(
        path: SynchronizationPath,
        requires_explicit_signal: bool,
        requires_explicit_wait: bool,
    ) -> Self {
        Self {
            path,
            requires_explicit_signal,
            requires_explicit_wait,
            supports_cpu_fallback: false,
        }
    }
}

/// Maps a resource interop path to its planned synchronization path.
///
/// Phase 5 does not create semaphores, fences, command buffers, or shared
/// handles.
pub const fn plan_synchronization(path: InteropPath) -> SynchronizationPlan {
    match path {
        InteropPath::VulkanExternalMemoryFd => {
            SynchronizationPlan::new(SynchronizationPath::VulkanExternalSemaphoreFd, true, true)
        }
        InteropPath::Dx12D3D11SharedHandle => {
            SynchronizationPlan::new(SynchronizationPath::Dx12SharedFence, true, true)
        }
        InteropPath::MetalIoSurface => {
            SynchronizationPlan::new(SynchronizationPath::MetalBackendBoundary, true, true)
        }
    }
}

/// Returns whether a backend is in texturetime's native backend support plan.
///
/// Unsupported environments are expected to fail explicitly instead of falling
/// back to CPU readback.
pub const fn supports_backend(kind: BackendKind) -> bool {
    match kind {
        BackendKind::Vulkan | BackendKind::Metal | BackendKind::Dx12 => true,
        BackendKind::Unknown => false,
    }
}

/// Returns the planned interop path for a backend.
///
/// Phase 2 still uses this only for capability reporting; no native interop is
/// performed here.
pub const fn planned_interop_path(kind: BackendKind) -> Option<InteropPath> {
    match kind {
        BackendKind::Vulkan => Some(InteropPath::VulkanExternalMemoryFd),
        BackendKind::Metal => Some(InteropPath::MetalIoSurface),
        BackendKind::Dx12 => Some(InteropPath::Dx12D3D11SharedHandle),
        BackendKind::Unknown => None,
    }
}

/// Selects the planned interop path for a backend/platform pair.
///
/// This performs no runtime extension probing and does not allocate or import
/// any native resource.
pub fn plan_interop(
    backend: BackendKind,
    platform: PlatformKind,
) -> Result<InteropPlan, TextureTimeError> {
    match (backend, platform) {
        (BackendKind::Dx12, PlatformKind::Windows) => Ok(InteropPlan::new(
            backend,
            platform,
            InteropPath::Dx12D3D11SharedHandle,
            false,
        )),
        (BackendKind::Metal, PlatformKind::MacOS | PlatformKind::IOS) => Ok(InteropPlan::new(
            backend,
            platform,
            InteropPath::MetalIoSurface,
            false,
        )),
        (BackendKind::Vulkan, PlatformKind::Linux | PlatformKind::Android) => Ok(InteropPlan::new(
            backend,
            platform,
            InteropPath::VulkanExternalMemoryFd,
            false,
        )),
        (BackendKind::Unknown, _) => Err(TextureTimeError::InteropPlanUnavailable {
            backend,
            platform,
            reason: "unknown or unsupported backend",
        }),
        _ => Err(TextureTimeError::InteropPlanUnavailable {
            backend,
            platform,
            reason: "no planned interop path for backend/platform pair",
        }),
    }
}

/// Texture formats accepted by the Phase 1 API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureTimeFormat {
    /// 8-bit normalized RGBA.
    Rgba8Unorm,
    /// 8-bit normalized BGRA.
    Bgra8Unorm,
}

/// Intended usage for a shared texture target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureTimeUsage {
    /// The texture is sampled by wgpu.
    SampledByWgpu,
    /// GL renders or blits into the target before wgpu samples it.
    RenderedByGlThenSampledByWgpu,
}

/// Descriptor for a texturetime-owned shared target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedTextureDescriptor {
    /// Width in pixels. Must be greater than zero.
    pub width: u32,
    /// Height in pixels. Must be greater than zero.
    pub height: u32,
    /// Pixel format.
    pub format: TextureTimeFormat,
    /// Intended usage.
    pub usage: TextureTimeUsage,
    /// Optional debug label.
    pub label: Option<String>,
}

impl SharedTextureDescriptor {
    /// Creates a descriptor for a texturetime-owned shared target.
    pub fn new(
        width: u32,
        height: u32,
        format: TextureTimeFormat,
        usage: TextureTimeUsage,
    ) -> Self {
        Self {
            width,
            height,
            format,
            usage,
            label: None,
        }
    }

    /// Validates descriptor fields that are backend-independent.
    pub fn validate(&self) -> Result<(), TextureTimeError> {
        if self.width == 0 {
            return Err(TextureTimeError::InvalidDescriptor {
                reason: "width must be greater than zero",
            });
        }

        if self.height == 0 {
            return Err(TextureTimeError::InvalidDescriptor {
                reason: "height must be greater than zero",
            });
        }

        Ok(())
    }
}

/// Capability report shape for texturetime.
///
/// Phase 1 does not perform backend-specific runtime detection. Values produced
/// by this crate always set `supports_cpu_fallback` to `false`.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureTimeCapabilities {
    /// Backend represented by this report.
    pub backend: BackendKind,
    /// Planned or detected interop path, when one is available.
    pub interop_path: Option<InteropPath>,
    /// Whether the reported path can avoid CPU readback.
    pub supports_zero_copy: bool,
    /// Always false. CPU fallback is intentionally outside the crate contract.
    pub supports_cpu_fallback: bool,
}

impl TextureTimeCapabilities {
    /// Creates a capability report while preserving the no-CPU-fallback contract.
    pub const fn new(
        backend: BackendKind,
        interop_path: Option<InteropPath>,
        supports_zero_copy: bool,
    ) -> Self {
        Self {
            backend,
            interop_path,
            supports_zero_copy,
            supports_cpu_fallback: false,
        }
    }

    /// Creates an unsupported capability report for a backend.
    pub const fn unsupported(backend: BackendKind) -> Self {
        Self::new(backend, None, false)
    }
}

/// Returns Phase 2 capability shape for a backend without runtime detection.
///
/// `supports_cpu_fallback` is always false. GPU-side blits may still happen
/// when producers populate shared targets; CPU readback does not.
pub const fn capabilities_for_backend(backend: BackendKind) -> TextureTimeCapabilities {
    TextureTimeCapabilities::new(backend, planned_interop_path(backend), false)
}

/// Backend-neutral trait implemented by versioned wgpu adapter crates.
///
/// Associated types keep the concrete `wgpu` type universe out of core.
pub trait WgpuAdapter {
    /// Concrete device type owned by a versioned adapter crate.
    type Device;
    /// Concrete texture type owned by a versioned adapter crate.
    type Texture;

    /// Returns the backend represented by this adapter.
    fn backend_kind(&self) -> BackendKind;

    /// Returns capability reporting for this adapter.
    fn capabilities(&self) -> TextureTimeCapabilities;
}

/// Error type for texturetime operations.
#[non_exhaustive]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureTimeError {
    /// The selected backend is not supported.
    UnsupportedBackend { backend: BackendKind },
    /// The current platform cannot support the requested operation.
    UnsupportedPlatform { reason: &'static str },
    /// The requested texture format is not supported.
    UnsupportedFormat { format: TextureTimeFormat },
    /// The requested usage is not supported.
    UnsupportedUsage { usage: TextureTimeUsage },
    /// A required capability is missing.
    MissingCapability { capability: &'static str },
    /// The descriptor is invalid before backend construction begins.
    InvalidDescriptor { reason: &'static str },
    /// The API shape exists, but the feature is not implemented yet.
    NotImplemented { feature: &'static str },
    /// The backend detected at runtime does not match the expected backend.
    BackendMismatch {
        expected: BackendKind,
        actual: BackendKind,
    },
    /// The versioned adapter could not access the matching wgpu-hal device.
    HalAccessUnavailable { backend: BackendKind },
    /// No planned interop path exists for a backend/platform pair.
    InteropPlanUnavailable {
        backend: BackendKind,
        platform: PlatformKind,
        reason: &'static str,
    },
    /// A documented unsafe interop invariant was violated.
    UnsafeInvariantViolation { invariant: &'static str },
    /// A GL/write or wgpu/read access request conflicts with current access.
    AccessConflict {
        current: AccessState,
        requested: AccessState,
    },
    /// The resource or access tracker has been poisoned.
    ResourcePoisoned { reason: &'static str },
    /// A backend-native allocation failed before any public wrapper was built.
    NativeAllocationFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// A backend-native resource view failed to wrap an allocated resource.
    NativeWrapFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// A backend-native resource could not be wrapped as a wgpu-hal texture.
    HalTextureWrapFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// A backend-native initialization command failed.
    NativeInitializationFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// Initialization configuration is invalid for the requested backend.
    InvalidInitialization {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Future wgpu wrapping preflight failed before texture creation.
    WgpuWrapPreflightFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Future GL write target wrapping preflight failed before GL object creation.
    GlWrapPreflightFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// The caller did not provide current GL context evidence.
    GlContextUnavailable { reason: &'static str },
    /// GL/native interop path is not available for the backend/platform pair.
    GlInteropUnavailable {
        backend: BackendKind,
        platform: PlatformKind,
        reason: &'static str,
    },
    /// Backend-private GL resource creation failed before public construction.
    GlResourceCreationFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// Backend-private framebuffer completeness validation failed.
    GlFramebufferIncomplete { backend: BackendKind, status: u32 },
    /// Backend-private GL producer write failed.
    GlWriteFailed {
        backend: BackendKind,
        operation: &'static str,
        reason: &'static str,
    },
    /// A requested backend-private GL write is invalid.
    InvalidGlWrite {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Cross-API synchronization is required before the requested access.
    SynchronizationRequired {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private cross-API synchronization failed.
    CrossApiSynchronizationFailed {
        backend: BackendKind,
        direction: CrossApiSynchronizationDirection,
        reason: &'static str,
    },
    /// Backend-private cross-API synchronization timed out.
    CrossApiSynchronizationTimedOut {
        backend: BackendKind,
        direction: CrossApiSynchronizationDirection,
        timeout_ns: u64,
    },
    /// Cross-API synchronization was requested in the wrong state.
    InvalidCrossApiSyncState {
        backend: BackendKind,
        current: CrossApiSyncState,
        expected: CrossApiSyncState,
    },
    /// Cross-API synchronization configuration is invalid.
    InvalidSynchronizationConfig { reason: &'static str },
    /// Backend-private wgpu read lease cannot be created.
    WgpuReadLeaseUnavailable {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private wgpu read lease was requested in an invalid state.
    InvalidWgpuReadLeaseState {
        backend: BackendKind,
        lifecycle: ResourceLifecycle,
        initialization: ResourceInitialization,
        sync_state: CrossApiSyncState,
    },
    /// Backend-private wgpu texture view creation failed.
    WgpuTextureViewCreationFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private sampled binding package cannot be created.
    WgpuSampledBindingUnavailable {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private sampled binding was requested in an invalid state.
    InvalidWgpuSampledBindingState {
        backend: BackendKind,
        lifecycle: ResourceLifecycle,
        initialization: ResourceInitialization,
        sync_state: CrossApiSyncState,
    },
    /// Backend-private bind group package creation failed.
    WgpuBindGroupCreationFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// Backend-private render pipeline package cannot be created.
    WgpuRenderPipelineUnavailable {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Render target format is not supported by the private pipeline package.
    UnsupportedRenderTargetFormat { format: TextureTimeFormat },
    /// Backend-private shader module creation failed.
    WgpuShaderCreationFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private pipeline package creation failed.
    WgpuPipelineCreationFailed {
        backend: BackendKind,
        resource: &'static str,
        reason: &'static str,
    },
    /// Backend-private render pass encoding cannot proceed.
    WgpuRenderPassEncodingUnavailable {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private render pass encoding was requested in an invalid state.
    InvalidWgpuRenderPassEncodingState {
        backend: BackendKind,
        access_state: AccessState,
        sync_state: CrossApiSyncState,
    },
    /// Requested output attachment policy is not supported in this phase.
    UnsupportedRenderOutputPolicy { reason: &'static str },
    /// Backend-private render pass command encoding failed.
    WgpuRenderPassEncodingFailed {
        backend: BackendKind,
        operation: &'static str,
        reason: &'static str,
    },
    /// Backend-private wgpu command submission cannot proceed.
    WgpuCommandSubmissionUnavailable {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private wgpu submission configuration is invalid.
    InvalidWgpuSubmissionConfig { reason: &'static str },
    /// Backend-private wgpu command submission failed.
    WgpuCommandSubmissionFailed {
        backend: BackendKind,
        operation: &'static str,
        reason: &'static str,
    },
    /// Backend-private wgpu command submission completion wait timed out.
    WgpuCommandSubmissionTimedOut {
        backend: BackendKind,
        timeout_ns: u64,
    },
    /// Backend-private wgpu command completion could not be proven.
    WgpuCommandCompletionFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private frame orchestration cannot start.
    FramePipelineUnavailable {
        backend: BackendKind,
        platform: PlatformKind,
        reason: &'static str,
    },
    /// Backend-private frame orchestration failed at a known stage.
    FramePipelineFailed {
        backend: BackendKind,
        stage: FramePipelineStage,
        reason: &'static str,
    },
    /// Backend-private frame orchestration configuration is invalid.
    InvalidFramePipelineConfig { reason: &'static str },
    /// Backend-private surface frame presentation cannot start.
    SurfaceFrameUnavailable {
        backend: BackendKind,
        platform: PlatformKind,
        reason: &'static str,
    },
    /// Backend-private surface texture acquisition failed.
    SurfaceFrameAcquisitionFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private surface presentation failed.
    SurfaceFramePresentFailed {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Backend-private surface frame configuration is invalid.
    InvalidSurfaceFrameConfig { reason: &'static str },
    /// Backend-private resource construction cannot start.
    ResourceConstructionUnavailable {
        backend: BackendKind,
        platform: PlatformKind,
        reason: &'static str,
    },
    /// Backend-private resource construction failed at a known stage.
    ResourceConstructionFailed {
        backend: BackendKind,
        stage: ResourceConstructionStage,
        reason: &'static str,
    },
    /// Backend-private resource construction configuration is invalid.
    InvalidResourceConstructionConfig { reason: &'static str },
    /// A backend-native resource has not been initialized for wgpu observation.
    UninitializedResource {
        backend: BackendKind,
        resource: &'static str,
    },
    /// Backend-native and wgpu descriptors do not match.
    DescriptorMismatch {
        backend: BackendKind,
        reason: &'static str,
    },
    /// Device identity could not be confirmed for future wgpu wrapping.
    DeviceIdentityUnconfirmed { backend: BackendKind },
}

impl fmt::Display for TextureTimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedBackend { backend } => {
                write!(f, "unsupported backend: {backend:?}")
            }
            Self::UnsupportedPlatform { reason } => {
                write!(f, "unsupported platform: {reason}")
            }
            Self::UnsupportedFormat { format } => {
                write!(f, "unsupported texture format: {format:?}")
            }
            Self::UnsupportedUsage { usage } => {
                write!(f, "unsupported texture usage: {usage:?}")
            }
            Self::MissingCapability { capability } => {
                write!(f, "missing capability: {capability}")
            }
            Self::InvalidDescriptor { reason } => {
                write!(f, "invalid shared texture descriptor: {reason}")
            }
            Self::NotImplemented { feature } => {
                write!(f, "feature is not implemented: {feature}")
            }
            Self::BackendMismatch { expected, actual } => {
                write!(
                    f,
                    "backend mismatch: expected {expected:?}, actual {actual:?}"
                )
            }
            Self::HalAccessUnavailable { backend } => {
                write!(f, "HAL access is unavailable for backend: {backend:?}")
            }
            Self::InteropPlanUnavailable {
                backend,
                platform,
                reason,
            } => {
                write!(
                    f,
                    "interop plan unavailable for backend {backend:?} on platform {platform:?}: {reason}"
                )
            }
            Self::UnsafeInvariantViolation { invariant } => {
                write!(f, "unsafe invariant violation: {invariant}")
            }
            Self::AccessConflict { current, requested } => {
                write!(
                    f,
                    "access conflict: current {current:?}, requested {requested:?}"
                )
            }
            Self::ResourcePoisoned { reason } => {
                write!(f, "resource poisoned: {reason}")
            }
            Self::NativeAllocationFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "native allocation failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::NativeWrapFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "native wrap failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::HalTextureWrapFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "HAL texture wrap failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::NativeInitializationFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "native initialization failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::InvalidInitialization { backend, reason } => {
                write!(
                    f,
                    "invalid initialization for backend {backend:?}: {reason}"
                )
            }
            Self::WgpuWrapPreflightFailed { backend, reason } => {
                write!(
                    f,
                    "wgpu wrap preflight failed for backend {backend:?}: {reason}"
                )
            }
            Self::GlWrapPreflightFailed { backend, reason } => {
                write!(
                    f,
                    "GL wrap preflight failed for backend {backend:?}: {reason}"
                )
            }
            Self::GlContextUnavailable { reason } => {
                write!(f, "GL context unavailable: {reason}")
            }
            Self::GlInteropUnavailable {
                backend,
                platform,
                reason,
            } => {
                write!(
                    f,
                    "GL interop unavailable for backend {backend:?} on platform {platform:?}: {reason}"
                )
            }
            Self::GlResourceCreationFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "GL resource creation failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::GlFramebufferIncomplete { backend, status } => {
                write!(
                    f,
                    "GL framebuffer incomplete for backend {backend:?}: status 0x{status:04x}"
                )
            }
            Self::GlWriteFailed {
                backend,
                operation,
                reason,
            } => {
                write!(
                    f,
                    "GL write failed for {operation} on backend {backend:?}: {reason}"
                )
            }
            Self::InvalidGlWrite { backend, reason } => {
                write!(f, "invalid GL write for backend {backend:?}: {reason}")
            }
            Self::SynchronizationRequired { backend, reason } => {
                write!(
                    f,
                    "synchronization required for backend {backend:?}: {reason}"
                )
            }
            Self::CrossApiSynchronizationFailed {
                backend,
                direction,
                reason,
            } => {
                write!(
                    f,
                    "cross-API synchronization failed for backend {backend:?} direction {direction:?}: {reason}"
                )
            }
            Self::CrossApiSynchronizationTimedOut {
                backend,
                direction,
                timeout_ns,
            } => {
                write!(
                    f,
                    "cross-API synchronization timed out for backend {backend:?} direction {direction:?} after {timeout_ns} ns"
                )
            }
            Self::InvalidCrossApiSyncState {
                backend,
                current,
                expected,
            } => {
                write!(
                    f,
                    "invalid cross-API sync state for backend {backend:?}: current {current:?}, expected {expected:?}"
                )
            }
            Self::InvalidSynchronizationConfig { reason } => {
                write!(f, "invalid synchronization config: {reason}")
            }
            Self::WgpuReadLeaseUnavailable { backend, reason } => {
                write!(
                    f,
                    "wgpu read lease unavailable for backend {backend:?}: {reason}"
                )
            }
            Self::InvalidWgpuReadLeaseState {
                backend,
                lifecycle,
                initialization,
                sync_state,
            } => {
                write!(
                    f,
                    "invalid wgpu read lease state for backend {backend:?}: lifecycle {lifecycle:?}, initialization {initialization:?}, sync state {sync_state:?}"
                )
            }
            Self::WgpuTextureViewCreationFailed { backend, reason } => {
                write!(
                    f,
                    "wgpu texture view creation failed for backend {backend:?}: {reason}"
                )
            }
            Self::WgpuSampledBindingUnavailable { backend, reason } => {
                write!(
                    f,
                    "wgpu sampled binding unavailable for backend {backend:?}: {reason}"
                )
            }
            Self::InvalidWgpuSampledBindingState {
                backend,
                lifecycle,
                initialization,
                sync_state,
            } => {
                write!(
                    f,
                    "invalid wgpu sampled binding state for backend {backend:?}: lifecycle {lifecycle:?}, initialization {initialization:?}, sync state {sync_state:?}"
                )
            }
            Self::WgpuBindGroupCreationFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "wgpu bind group package creation failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::WgpuRenderPipelineUnavailable { backend, reason } => {
                write!(
                    f,
                    "wgpu render pipeline package unavailable for backend {backend:?}: {reason}"
                )
            }
            Self::UnsupportedRenderTargetFormat { format } => {
                write!(f, "unsupported render target format: {format:?}")
            }
            Self::WgpuShaderCreationFailed { backend, reason } => {
                write!(
                    f,
                    "wgpu shader module creation failed for backend {backend:?}: {reason}"
                )
            }
            Self::WgpuPipelineCreationFailed {
                backend,
                resource,
                reason,
            } => {
                write!(
                    f,
                    "wgpu pipeline package creation failed for {resource} on backend {backend:?}: {reason}"
                )
            }
            Self::WgpuRenderPassEncodingUnavailable { backend, reason } => {
                write!(
                    f,
                    "wgpu render pass encoding unavailable for backend {backend:?}: {reason}"
                )
            }
            Self::InvalidWgpuRenderPassEncodingState {
                backend,
                access_state,
                sync_state,
            } => {
                write!(
                    f,
                    "invalid wgpu render pass encoding state for backend {backend:?}: access state {access_state:?}, sync state {sync_state:?}"
                )
            }
            Self::UnsupportedRenderOutputPolicy { reason } => {
                write!(f, "unsupported render output policy: {reason}")
            }
            Self::WgpuRenderPassEncodingFailed {
                backend,
                operation,
                reason,
            } => {
                write!(
                    f,
                    "wgpu render pass encoding failed for {operation} on backend {backend:?}: {reason}"
                )
            }
            Self::WgpuCommandSubmissionUnavailable { backend, reason } => {
                write!(
                    f,
                    "wgpu command submission unavailable for backend {backend:?}: {reason}"
                )
            }
            Self::InvalidWgpuSubmissionConfig { reason } => {
                write!(f, "invalid wgpu submission config: {reason}")
            }
            Self::WgpuCommandSubmissionFailed {
                backend,
                operation,
                reason,
            } => {
                write!(
                    f,
                    "wgpu command submission failed for {operation} on backend {backend:?}: {reason}"
                )
            }
            Self::WgpuCommandSubmissionTimedOut {
                backend,
                timeout_ns,
            } => {
                write!(
                    f,
                    "wgpu command submission timed out on backend {backend:?} after {timeout_ns} ns"
                )
            }
            Self::WgpuCommandCompletionFailed { backend, reason } => {
                write!(
                    f,
                    "wgpu command completion failed for backend {backend:?}: {reason}"
                )
            }
            Self::FramePipelineUnavailable {
                backend,
                platform,
                reason,
            } => {
                write!(
                    f,
                    "frame pipeline unavailable for backend {backend:?} on platform {platform:?}: {reason}"
                )
            }
            Self::FramePipelineFailed {
                backend,
                stage,
                reason,
            } => {
                write!(
                    f,
                    "frame pipeline failed for backend {backend:?} at stage {stage:?}: {reason}"
                )
            }
            Self::InvalidFramePipelineConfig { reason } => {
                write!(f, "invalid frame pipeline config: {reason}")
            }
            Self::SurfaceFrameUnavailable {
                backend,
                platform,
                reason,
            } => {
                write!(
                    f,
                    "surface frame unavailable for backend {backend:?} on platform {platform:?}: {reason}"
                )
            }
            Self::SurfaceFrameAcquisitionFailed { backend, reason } => {
                write!(
                    f,
                    "surface frame acquisition failed for backend {backend:?}: {reason}"
                )
            }
            Self::SurfaceFramePresentFailed { backend, reason } => {
                write!(
                    f,
                    "surface frame present failed for backend {backend:?}: {reason}"
                )
            }
            Self::InvalidSurfaceFrameConfig { reason } => {
                write!(f, "invalid surface frame config: {reason}")
            }
            Self::ResourceConstructionUnavailable {
                backend,
                platform,
                reason,
            } => {
                write!(
                    f,
                    "resource construction unavailable for backend {backend:?} on platform {platform:?}: {reason}"
                )
            }
            Self::ResourceConstructionFailed {
                backend,
                stage,
                reason,
            } => {
                write!(
                    f,
                    "resource construction failed for backend {backend:?} at stage {stage:?}: {reason}"
                )
            }
            Self::InvalidResourceConstructionConfig { reason } => {
                write!(f, "invalid resource construction config: {reason}")
            }
            Self::UninitializedResource { backend, resource } => {
                write!(
                    f,
                    "uninitialized native resource for backend {backend:?}: {resource}"
                )
            }
            Self::DescriptorMismatch { backend, reason } => {
                write!(f, "descriptor mismatch for backend {backend:?}: {reason}")
            }
            Self::DeviceIdentityUnconfirmed { backend } => {
                write!(f, "device identity is unconfirmed for backend: {backend:?}")
            }
        }
    }
}

impl std::error::Error for TextureTimeError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptor(width: u32, height: u32) -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            width,
            height,
            TextureTimeFormat::Rgba8Unorm,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    #[test]
    fn width_zero_is_invalid() {
        let error = descriptor(0, 1).validate().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason == "width must be greater than zero"
        ));
    }

    #[test]
    fn height_zero_is_invalid() {
        let error = descriptor(1, 0).validate().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason == "height must be greater than zero"
        ));
    }

    #[test]
    fn valid_descriptor_passes_validation() {
        descriptor(1, 1).validate().unwrap();
    }

    #[test]
    fn capabilities_do_not_enable_cpu_fallback() {
        let capabilities = TextureTimeCapabilities::new(
            BackendKind::Vulkan,
            Some(InteropPath::VulkanExternalMemoryFd),
            true,
        );

        assert!(!capabilities.supports_cpu_fallback);
    }

    #[test]
    fn support_helpers_classify_backends() {
        assert!(supports_backend(BackendKind::Vulkan));
        assert!(supports_backend(BackendKind::Metal));
        assert!(supports_backend(BackendKind::Dx12));
        assert!(!supports_backend(BackendKind::Unknown));
    }

    #[test]
    fn generated_capabilities_do_not_enable_cpu_fallback() {
        let capabilities = capabilities_for_backend(BackendKind::Dx12);

        assert!(!capabilities.supports_cpu_fallback);
    }

    #[test]
    fn readiness_report_does_not_enable_cpu_fallback() {
        let report = WgpuWrapReadinessReport::new(
            WgpuWrapReadiness::NotReady,
            BackendKind::Metal,
            ResourceLifecycle::WrappedForMetal,
            ResourceInitialization::Uninitialized,
            true,
            false,
            true,
        );

        assert_eq!(report.readiness, WgpuWrapReadiness::NotReady);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn gl_write_target_readiness_report_does_not_enable_cpu_fallback() {
        let report = GlWriteTargetReadinessReport::new(
            GlWriteTargetReadiness::NotReady,
            BackendKind::Metal,
            PlatformKind::MacOS,
            ResourceLifecycle::WrappedForWgpu,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            AccessState::Idle,
            true,
            false,
            true,
            true,
        );

        assert_eq!(report.readiness, GlWriteTargetReadiness::NotReady);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn wgpu_read_lease_readiness_report_does_not_enable_cpu_fallback() {
        let report = WgpuReadLeaseReadinessReport::new(
            WgpuReadLeaseReadiness::Ready,
            BackendKind::Metal,
            ResourceLifecycle::WrappedForGl,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            AccessState::Idle,
            CrossApiSyncState::Clean,
            true,
            true,
        );

        assert_eq!(report.readiness, WgpuReadLeaseReadiness::Ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn wgpu_read_lease_outcome_marks_wgpu_reading_without_cpu_fallback() {
        let outcome = WgpuReadLeaseOutcome::private_clean_wgpu_read();

        assert_eq!(outcome.access_state_during_lease, AccessState::WgpuReading);
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn sampled_binding_readiness_report_does_not_enable_cpu_fallback() {
        let report = WgpuSampledBindingReadinessReport::new(
            WgpuSampledBindingReadiness::Ready,
            BackendKind::Metal,
            ResourceLifecycle::WrappedForGl,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            AccessState::Idle,
            CrossApiSyncState::Clean,
            true,
            true,
            true,
            true,
        );

        assert_eq!(report.readiness, WgpuSampledBindingReadiness::Ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn render_pipeline_readiness_report_does_not_enable_cpu_fallback() {
        let report = WgpuRenderPipelineReadinessReport::new(
            WgpuRenderPipelineReadiness::Ready,
            BackendKind::Metal,
            true,
            TextureTimeFormat::Bgra8Unorm,
            true,
            true,
            true,
        );

        assert_eq!(report.readiness, WgpuRenderPipelineReadiness::Ready);
        assert_eq!(report.color_target_format, TextureTimeFormat::Bgra8Unorm);
        assert!(report.sampled_binding_ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn render_pass_encoding_readiness_report_does_not_enable_cpu_fallback() {
        let report = WgpuRenderPassEncodingReadinessReport::new(
            WgpuRenderPassEncodingReadiness::Ready,
            BackendKind::Metal,
            true,
            true,
            AccessState::WgpuReading,
            CrossApiSyncState::Clean,
            TextureTimeFormat::Bgra8Unorm,
            true,
            true,
        );

        assert_eq!(report.readiness, WgpuRenderPassEncodingReadiness::Ready);
        assert!(report.sampled_binding_ready);
        assert!(report.render_pipeline_ready);
        assert_eq!(report.access_state, AccessState::WgpuReading);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn submission_strategy_and_wait_config_are_explicit() {
        assert_eq!(
            WgpuSubmissionStrategy::BlockingDevicePoll,
            WgpuSubmissionStrategy::BlockingDevicePoll
        );
        assert_eq!(
            WgpuSubmissionStrategy::NotPlanned,
            WgpuSubmissionStrategy::NotPlanned
        );
        assert!(WgpuSubmissionWaitConfig::default().timeout_ns > 0);
        WgpuSubmissionWaitConfig::default().validate().unwrap();
    }

    #[test]
    fn submission_wait_config_rejects_zero_timeout() {
        let error = WgpuSubmissionWaitConfig { timeout_ns: 0 }
            .validate()
            .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidWgpuSubmissionConfig { reason }
                if reason.contains("greater than zero")
        ));
    }

    #[test]
    fn command_submission_readiness_report_does_not_enable_cpu_fallback() {
        let report = WgpuCommandSubmissionReadinessReport::new(
            WgpuCommandSubmissionReadiness::Ready,
            BackendKind::Metal,
            true,
            true,
            true,
            true,
            true,
            CrossApiSyncState::Clean,
            AccessState::WgpuReading,
            WgpuSubmissionStrategy::BlockingDevicePoll,
        );

        assert_eq!(report.readiness, WgpuCommandSubmissionReadiness::Ready);
        assert!(report.sampled_binding_ready);
        assert!(report.render_pipeline_ready);
        assert!(report.render_pass_encoding_ready);
        assert!(report.output_view_provided);
        assert!(report.queue_provided);
        assert_eq!(report.sync_state, CrossApiSyncState::Clean);
        assert_eq!(report.access_state, AccessState::WgpuReading);
        assert_eq!(report.strategy, WgpuSubmissionStrategy::BlockingDevicePoll);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_stage_and_readiness_are_explicit() {
        assert_eq!(
            FramePipelineStage::NotStarted,
            FramePipelineStage::NotStarted
        );
        assert_eq!(FramePipelineStage::Completed, FramePipelineStage::Completed);
        assert_eq!(FramePipelineReadiness::Ready, FramePipelineReadiness::Ready);
    }

    #[test]
    fn frame_pipeline_readiness_report_does_not_enable_cpu_fallback() {
        let report = FramePipelineReadinessReport::new(
            FramePipelineReadiness::Ready,
            BackendKind::Metal,
            PlatformKind::MacOS,
            ResourceLifecycle::WrappedForGl,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            AccessState::Idle,
            CrossApiSyncState::Clean,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        );

        assert_eq!(report.readiness, FramePipelineReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.platform, PlatformKind::MacOS);
        assert!(report.output_view_provided);
        assert!(report.queue_provided);
        assert!(report.gl_context_current);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_readiness_report_does_not_enable_cpu_fallback() {
        let report = SurfaceFrameReadinessReport::new(
            SurfaceFrameReadiness::Ready,
            BackendKind::Metal,
            PlatformKind::MacOS,
            true,
            true,
            true,
            TextureTimeFormat::Bgra8Unorm,
            true,
            true,
        );

        assert_eq!(SurfaceFrameReadiness::Ready, SurfaceFrameReadiness::Ready);
        assert_eq!(report.readiness, SurfaceFrameReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.platform, PlatformKind::MacOS);
        assert!(report.frame_pipeline_ready);
        assert!(report.surface_provided);
        assert!(report.queue_provided);
        assert!(report.output_view_created);
        assert!(report.present_planned);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_stage_and_readiness_are_explicit() {
        assert_eq!(
            ResourceConstructionStage::NotStarted,
            ResourceConstructionStage::NotStarted
        );
        assert_eq!(
            ResourceConstructionStage::Completed,
            ResourceConstructionStage::Completed
        );
        assert_eq!(
            ResourceConstructionReadiness::Ready,
            ResourceConstructionReadiness::Ready
        );
    }

    #[test]
    fn resource_construction_readiness_report_does_not_enable_cpu_fallback() {
        let report = ResourceConstructionReadinessReport::new(
            ResourceConstructionReadiness::Ready,
            BackendKind::Metal,
            PlatformKind::MacOS,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
            true,
        );

        assert_eq!(report.readiness, ResourceConstructionReadiness::Ready);
        assert_eq!(report.backend, BackendKind::Metal);
        assert_eq!(report.platform, PlatformKind::MacOS);
        assert!(report.descriptor_valid);
        assert!(report.interop_plan_available);
        assert!(report.hal_access_available);
        assert!(report.gl_context_current);
        assert!(report.construction_description_available);
        assert!(report.apple_iosurface_plan_available);
        assert!(report.apple_metal_texture_plan_available);
        assert!(report.apple_wgpu_wrap_preflight_available);
        assert!(report.apple_gl_target_plan_available);
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_config_uses_conservative_defaults_and_validates() {
        let config =
            FramePipelineConfig::new(GlRect::new(0, 0, 64, 32), TextureTimeFormat::Bgra8Unorm);

        assert_eq!(config.gl_filter, GlBlitFilter::Nearest);
        assert_eq!(config.sampler_plan, WgpuSamplerPlan::NEAREST);
        assert_eq!(config.output_load_policy, WgpuRenderOutputLoadPolicy::Load);
        assert_eq!(
            config.output_store_policy,
            WgpuRenderOutputStorePolicy::Store
        );
        assert_eq!(config.output_format, TextureTimeFormat::Bgra8Unorm);
        config.validate().unwrap();
    }

    #[test]
    fn frame_pipeline_config_rejects_invalid_inputs() {
        let empty_rect =
            FramePipelineConfig::new(GlRect::new(0, 0, 0, 32), TextureTimeFormat::Bgra8Unorm);
        assert!(matches!(
            empty_rect.validate().unwrap_err(),
            TextureTimeError::InvalidFramePipelineConfig { reason }
                if reason.contains("non-empty")
        ));

        let mut zero_sync_timeout =
            FramePipelineConfig::new(GlRect::new(0, 0, 64, 32), TextureTimeFormat::Bgra8Unorm);
        zero_sync_timeout.gl_to_wgpu_sync_wait.timeout_ns = 0;
        assert!(matches!(
            zero_sync_timeout.validate().unwrap_err(),
            TextureTimeError::InvalidSynchronizationConfig { .. }
        ));

        let mut zero_submission_timeout =
            FramePipelineConfig::new(GlRect::new(0, 0, 64, 32), TextureTimeFormat::Bgra8Unorm);
        zero_submission_timeout.wgpu_submission_wait.timeout_ns = 0;
        assert!(matches!(
            zero_submission_timeout.validate().unwrap_err(),
            TextureTimeError::InvalidWgpuSubmissionConfig { .. }
        ));
    }

    #[test]
    fn surface_frame_config_wraps_frame_config_and_validates_format() {
        let frame =
            FramePipelineConfig::new(GlRect::new(0, 0, 64, 32), TextureTimeFormat::Bgra8Unorm);
        let config = SurfaceFrameConfig::new(frame, TextureTimeFormat::Bgra8Unorm);

        assert_eq!(config.frame, frame);
        assert_eq!(config.surface_format, TextureTimeFormat::Bgra8Unorm);
        config.validate().unwrap();
    }

    #[test]
    fn surface_frame_config_rejects_invalid_frame_or_format_mismatch() {
        let invalid_frame =
            FramePipelineConfig::new(GlRect::new(0, 0, 0, 32), TextureTimeFormat::Bgra8Unorm);
        let invalid_config = SurfaceFrameConfig::new(invalid_frame, TextureTimeFormat::Bgra8Unorm);
        assert!(matches!(
            invalid_config.validate().unwrap_err(),
            TextureTimeError::InvalidSurfaceFrameConfig { reason }
                if reason.contains("invalid private frame")
        ));

        let frame =
            FramePipelineConfig::new(GlRect::new(0, 0, 64, 32), TextureTimeFormat::Bgra8Unorm);
        let mismatch = SurfaceFrameConfig::new(frame, TextureTimeFormat::Rgba8Unorm);
        assert!(matches!(
            mismatch.validate().unwrap_err(),
            TextureTimeError::InvalidSurfaceFrameConfig { reason }
                if reason.contains("must match")
        ));
    }

    #[test]
    fn resource_construction_config_uses_metal_clear_defaults_and_validates() {
        let config = ResourceConstructionConfig::default();

        assert_eq!(
            config.initialization_strategy,
            InitializationStrategy::MetalRenderPassClear
        );
        assert_eq!(config.clear_color, ClearColor::default());
        config.validate().unwrap();
    }

    #[test]
    fn resource_construction_config_rejects_invalid_inputs() {
        let wrong_strategy = ResourceConstructionConfig::new(
            InitializationStrategy::NotPlanned,
            ClearColor::default(),
        );
        assert!(matches!(
            wrong_strategy.validate().unwrap_err(),
            TextureTimeError::InvalidResourceConstructionConfig { reason }
                if reason.contains("MetalRenderPassClear")
        ));

        let invalid_clear = ResourceConstructionConfig::new(
            InitializationStrategy::MetalRenderPassClear,
            ClearColor {
                r: f64::NAN,
                ..ClearColor::default()
            },
        );
        assert!(matches!(
            invalid_clear.validate().unwrap_err(),
            TextureTimeError::InvalidResourceConstructionConfig { reason }
                if reason.contains("finite")
        ));
    }

    #[test]
    fn render_output_policy_defaults_are_load_and_store_semantics() {
        assert_eq!(
            WgpuRenderOutputLoadPolicy::Load,
            WgpuRenderOutputLoadPolicy::Load
        );
        assert_eq!(
            WgpuRenderOutputStorePolicy::Store,
            WgpuRenderOutputStorePolicy::Store
        );
    }

    #[test]
    fn default_sampler_plan_uses_nearest_filters() {
        let plan = WgpuSamplerPlan::default();

        assert_eq!(plan.mag_filter, WgpuSamplerFilter::Nearest);
        assert_eq!(plan.min_filter, WgpuSamplerFilter::Nearest);
        assert_eq!(plan, WgpuSamplerPlan::NEAREST);
    }

    #[test]
    fn sampled_binding_outcome_marks_wgpu_reading_without_cpu_fallback() {
        let outcome = WgpuSampledBindingOutcome::private_clean_nearest_sampled_binding();

        assert_eq!(
            outcome.access_state_during_binding,
            AccessState::WgpuReading
        );
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.sampler_filter, WgpuSamplerFilter::Nearest);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn render_pipeline_outcome_uses_group_zero_without_cpu_fallback() {
        let outcome =
            WgpuRenderPipelineOutcome::private_sampled_pipeline(TextureTimeFormat::Rgba8Unorm, 0);

        assert_eq!(outcome.color_target_format, TextureTimeFormat::Rgba8Unorm);
        assert_eq!(outcome.sampled_binding_group_index, 0);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn render_pass_encoding_outcome_draws_fullscreen_triangle_without_cpu_fallback() {
        let outcome =
            WgpuRenderPassEncodingOutcome::private_fullscreen_triangle_sampled_encoding(0);

        assert!(outcome.drew_fullscreen_triangle);
        assert_eq!(outcome.sampled_binding_group_index, 0);
        assert_eq!(outcome.sync_state, CrossApiSyncState::Clean);
        assert_eq!(
            outcome.access_state_during_encoding,
            AccessState::WgpuReading
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn command_submission_outcome_blocks_until_completion_without_cpu_fallback() {
        let outcome =
            WgpuCommandSubmissionOutcome::blocking_device_poll_success(CrossApiSyncState::Clean);

        assert_eq!(outcome.strategy, WgpuSubmissionStrategy::BlockingDevicePoll);
        assert!(outcome.submitted);
        assert!(outcome.waited_for_completion);
        assert_eq!(outcome.previous_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.next_sync_state, CrossApiSyncState::Clean);
        assert_eq!(
            outcome.access_state_during_submission,
            AccessState::WgpuReading
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_success_outcome_is_completed_clean_and_idle() {
        let gl_write = GlWriteOutcome::full_surface_pending_wgpu_sync();
        let sync = CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
            CrossApiSyncState::GlWritePendingWgpuSync,
        );
        let submission =
            WgpuCommandSubmissionOutcome::blocking_device_poll_success(CrossApiSyncState::Clean);

        let outcome = FramePipelineOutcome::completed_macos_metal(gl_write, sync, submission);

        assert!(outcome.completed);
        assert_eq!(outcome.last_stage, FramePipelineStage::Completed);
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert_eq!(outcome.gl_write_outcome, Some(gl_write));
        assert_eq!(outcome.gl_to_wgpu_sync_outcome, Some(sync));
        assert_eq!(outcome.wgpu_submission_outcome, Some(submission));
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn frame_pipeline_failure_outcome_preserves_failed_stage_and_state() {
        let outcome = FramePipelineOutcome::failed_macos_metal(
            FramePipelineStage::WgpuSubmission,
            Some(GlWriteOutcome::full_surface_pending_wgpu_sync()),
            Some(CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
                CrossApiSyncState::GlWritePendingWgpuSync,
            )),
            None,
            CrossApiSyncState::WgpuReadPendingGlSync,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(outcome.last_stage, FramePipelineStage::WgpuSubmission);
        assert_eq!(
            outcome.final_sync_state,
            CrossApiSyncState::WgpuReadPendingGlSync
        );
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_success_outcome_is_completed_clean_idle() {
        let outcome = ResourceConstructionOutcome::completed_macos_metal();

        assert!(outcome.completed);
        assert_eq!(outcome.last_stage, ResourceConstructionStage::Completed);
        assert_eq!(outcome.final_lifecycle, ResourceLifecycle::WrappedForGl);
        assert_eq!(outcome.final_ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(
            outcome.final_initialization,
            ResourceInitialization::Initialized
        );
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn resource_construction_failure_outcome_preserves_failed_stage_and_state() {
        let outcome = ResourceConstructionOutcome::failed_macos_metal(
            ResourceConstructionStage::WrapForWgpu,
            ResourceLifecycle::WrappedForMetal,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            CrossApiSyncState::Clean,
            AccessState::Idle,
        );

        assert!(!outcome.completed);
        assert_eq!(outcome.last_stage, ResourceConstructionStage::WrapForWgpu);
        assert_eq!(outcome.final_lifecycle, ResourceLifecycle::WrappedForMetal);
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_success_outcome_records_presented_clean_idle() {
        let gl_write = GlWriteOutcome::full_surface_pending_wgpu_sync();
        let sync = CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
            CrossApiSyncState::GlWritePendingWgpuSync,
        );
        let submission =
            WgpuCommandSubmissionOutcome::blocking_device_poll_success(CrossApiSyncState::Clean);
        let frame_outcome = FramePipelineOutcome::completed_macos_metal(gl_write, sync, submission);
        let outcome = SurfaceFrameOutcome::completed_macos_metal(frame_outcome.clone());

        assert!(outcome.acquired_surface_texture);
        assert!(outcome.encoded_and_submitted_frame);
        assert!(outcome.waited_for_completion);
        assert!(outcome.presented);
        assert_eq!(outcome.frame_outcome, Some(frame_outcome));
        assert_eq!(outcome.final_sync_state, CrossApiSyncState::Clean);
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn surface_frame_failed_after_acquisition_is_not_presented() {
        let outcome = SurfaceFrameOutcome::failed_macos_metal_after_acquisition(
            None,
            CrossApiSyncState::GlWritePendingWgpuSync,
            AccessState::Idle,
        );

        assert!(outcome.acquired_surface_texture);
        assert!(!outcome.encoded_and_submitted_frame);
        assert!(!outcome.waited_for_completion);
        assert!(!outcome.presented);
        assert_eq!(
            outcome.final_sync_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert_eq!(outcome.final_access_state, AccessState::Idle);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn cross_api_sync_state_clean_has_initial_semantics() {
        assert_eq!(CrossApiSyncState::Clean, CrossApiSyncState::Clean);
        assert_ne!(
            CrossApiSyncState::Clean,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
    }

    #[test]
    fn gl_write_outcome_marks_pending_wgpu_sync_without_cpu_fallback() {
        let outcome = GlWriteOutcome::full_surface_pending_wgpu_sync();

        assert!(outcome.wrote_full_surface);
        assert_eq!(
            outcome.sync_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn cross_api_sync_strategy_and_direction_exist() {
        assert_eq!(
            CrossApiSynchronizationStrategy::MacOsGlFenceClientWait,
            CrossApiSynchronizationStrategy::MacOsGlFenceClientWait
        );
        assert_eq!(
            CrossApiSynchronizationDirection::GlToWgpu,
            CrossApiSynchronizationDirection::GlToWgpu
        );
    }

    #[test]
    fn cross_api_sync_wait_config_default_is_finite_and_nonzero() {
        let config = CrossApiSyncWaitConfig::default();

        assert_eq!(config.timeout_ns, 1_000_000_000);
        config.validate().unwrap();
    }

    #[test]
    fn cross_api_sync_wait_config_rejects_zero_timeout() {
        let config = CrossApiSyncWaitConfig { timeout_ns: 0 };

        assert!(matches!(
            config.validate(),
            Err(TextureTimeError::InvalidSynchronizationConfig { .. })
        ));
    }

    #[test]
    fn cross_api_sync_outcome_transitions_pending_gl_write_to_clean() {
        let outcome = CrossApiSyncOutcome::macos_gl_to_wgpu_blocking_success(
            CrossApiSyncState::GlWritePendingWgpuSync,
        );

        assert_eq!(
            outcome.direction,
            CrossApiSynchronizationDirection::GlToWgpu
        );
        assert_eq!(
            outcome.strategy,
            CrossApiSynchronizationStrategy::MacOsGlFenceClientWait
        );
        assert_eq!(
            outcome.previous_state,
            CrossApiSyncState::GlWritePendingWgpuSync
        );
        assert_eq!(outcome.next_state, CrossApiSyncState::Clean);
        assert!(outcome.waited_on_gpu_completion);
        assert!(!outcome.supports_cpu_fallback);
    }

    #[test]
    fn gl_rect_rejects_empty_rectangles() {
        let empty_width = GlRect::new(0, 0, 0, 10);
        let empty_height = GlRect::new(0, 5, 10, 5);
        let valid = GlRect::new(10, 20, 0, 0);

        assert!(matches!(
            empty_width.validate_non_empty(),
            Err(TextureTimeError::InvalidGlWrite {
                backend: BackendKind::Unknown,
                ..
            })
        ));
        assert!(matches!(
            empty_height.validate_non_empty_for_backend(BackendKind::Metal),
            Err(TextureTimeError::InvalidGlWrite {
                backend: BackendKind::Metal,
                ..
            })
        ));
        valid.validate_non_empty().unwrap();
    }

    #[test]
    fn clear_color_default_is_transparent_black() {
        assert_eq!(
            ClearColor::default(),
            ClearColor {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }
        );
        assert_eq!(ClearColor::default(), ClearColor::TRANSPARENT_BLACK);
    }

    #[test]
    fn clear_color_rejects_nan_and_infinity() {
        let invalid = [
            ClearColor {
                r: f64::NAN,
                ..ClearColor::default()
            },
            ClearColor {
                g: f64::INFINITY,
                ..ClearColor::default()
            },
            ClearColor {
                b: f64::NEG_INFINITY,
                ..ClearColor::default()
            },
            ClearColor {
                a: f64::NAN,
                ..ClearColor::default()
            },
        ];

        for color in invalid {
            assert!(matches!(
                color.validate(BackendKind::Metal),
                Err(TextureTimeError::InvalidInitialization {
                    backend: BackendKind::Metal,
                    ..
                })
            ));
        }
    }

    #[test]
    fn documentation_states_core_dependency_boundary() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let readme = std::fs::read_to_string(root.join("README.md")).unwrap();
        let architecture = std::fs::read_to_string(root.join("docs/architecture.md")).unwrap();

        assert!(readme.contains("The core crate does not depend on wgpu or wgpu-hal."));
        assert!(architecture
            .contains("The core crate remains independent from wgpu, wgpu-hal, and GL crates."));
    }

    #[test]
    fn windows_dx12_plan_uses_shared_handle() {
        let plan = plan_interop(BackendKind::Dx12, PlatformKind::Windows).unwrap();

        assert_eq!(plan.path, InteropPath::Dx12D3D11SharedHandle);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn macos_metal_plan_uses_iosurface() {
        let plan = plan_interop(BackendKind::Metal, PlatformKind::MacOS).unwrap();

        assert_eq!(plan.path, InteropPath::MetalIoSurface);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn ios_metal_plan_uses_iosurface() {
        let plan = plan_interop(BackendKind::Metal, PlatformKind::IOS).unwrap();

        assert_eq!(plan.path, InteropPath::MetalIoSurface);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn linux_vulkan_plan_uses_external_memory_fd() {
        let plan = plan_interop(BackendKind::Vulkan, PlatformKind::Linux).unwrap();

        assert_eq!(plan.path, InteropPath::VulkanExternalMemoryFd);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn android_vulkan_plan_uses_external_memory_fd() {
        let plan = plan_interop(BackendKind::Vulkan, PlatformKind::Android).unwrap();

        assert_eq!(plan.path, InteropPath::VulkanExternalMemoryFd);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn unsupported_backend_has_no_plan() {
        let error = plan_interop(BackendKind::Unknown, PlatformKind::Linux).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Unknown,
                platform: PlatformKind::Linux,
                ..
            }
        ));
    }

    #[test]
    fn unsupported_backend_platform_pair_has_no_plan() {
        let error = plan_interop(BackendKind::Metal, PlatformKind::Linux).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Metal,
                platform: PlatformKind::Linux,
                ..
            }
        ));
    }

    #[test]
    fn all_successful_plans_disable_cpu_fallback() {
        let planned_pairs = [
            (BackendKind::Dx12, PlatformKind::Windows),
            (BackendKind::Metal, PlatformKind::MacOS),
            (BackendKind::Metal, PlatformKind::IOS),
            (BackendKind::Vulkan, PlatformKind::Linux),
            (BackendKind::Vulkan, PlatformKind::Android),
        ];

        for (backend, platform) in planned_pairs {
            let plan = plan_interop(backend, platform).unwrap();

            assert!(!plan.supports_cpu_fallback);
        }
    }

    #[test]
    fn current_platform_kind_returns_a_known_variant() {
        assert!(matches!(
            current_platform_kind(),
            PlatformKind::Windows
                | PlatformKind::MacOS
                | PlatformKind::IOS
                | PlatformKind::Linux
                | PlatformKind::Android
                | PlatformKind::Unknown
        ));
    }

    #[test]
    fn phase_3_error_display_is_specific() {
        let mismatch = TextureTimeError::BackendMismatch {
            expected: BackendKind::Vulkan,
            actual: BackendKind::Metal,
        };
        let unavailable = TextureTimeError::HalAccessUnavailable {
            backend: BackendKind::Dx12,
        };
        let invariant = TextureTimeError::UnsafeInvariantViolation {
            invariant: "device identity",
        };

        assert!(mismatch.to_string().contains("backend mismatch"));
        assert!(unavailable
            .to_string()
            .contains("HAL access is unavailable"));
        assert!(invariant.to_string().contains("device identity"));
    }

    #[test]
    fn access_tracker_initial_state_is_idle() {
        let tracker = AccessTracker::new();

        assert_eq!(tracker.state(), AccessState::Idle);
    }

    #[test]
    fn begin_gl_write_changes_state_until_drop() {
        let tracker = AccessTracker::new();

        {
            let _permit = tracker.begin_gl_write().unwrap();
            assert_eq!(tracker.state(), AccessState::GlWriting);
        }

        assert_eq!(tracker.state(), AccessState::Idle);
    }

    #[test]
    fn begin_wgpu_read_changes_state_until_drop() {
        let tracker = AccessTracker::new();

        {
            let _permit = tracker.begin_wgpu_read().unwrap();
            assert_eq!(tracker.state(), AccessState::WgpuReading);
        }

        assert_eq!(tracker.state(), AccessState::Idle);
    }

    #[test]
    fn gl_write_conflicts_with_active_gl_write() {
        let tracker = AccessTracker::new();
        let _permit = tracker.begin_gl_write().unwrap();
        let error = tracker.begin_gl_write().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::GlWriting,
                requested: AccessState::GlWriting
            }
        ));
    }

    #[test]
    fn wgpu_read_conflicts_with_active_gl_write() {
        let tracker = AccessTracker::new();
        let _permit = tracker.begin_gl_write().unwrap();
        let error = tracker.begin_wgpu_read().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::GlWriting,
                requested: AccessState::WgpuReading
            }
        ));
    }

    #[test]
    fn gl_write_conflicts_with_active_wgpu_read() {
        let tracker = AccessTracker::new();
        let _permit = tracker.begin_wgpu_read().unwrap();
        let error = tracker.begin_gl_write().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::AccessConflict {
                current: AccessState::WgpuReading,
                requested: AccessState::GlWriting
            }
        ));
    }

    #[test]
    fn poisoned_tracker_rejects_new_access() {
        let tracker = AccessTracker::new();
        tracker.poison();

        assert_eq!(tracker.state(), AccessState::Poisoned);
        assert!(matches!(
            tracker.begin_gl_write().unwrap_err(),
            TextureTimeError::ResourcePoisoned { .. }
        ));
        assert!(matches!(
            tracker.begin_wgpu_read().unwrap_err(),
            TextureTimeError::ResourcePoisoned { .. }
        ));
    }

    #[test]
    fn dropping_permit_does_not_clear_poisoned_state() {
        let tracker = AccessTracker::new();
        let permit = tracker.begin_gl_write().unwrap();
        tracker.poison();
        drop(permit);

        assert_eq!(tracker.state(), AccessState::Poisoned);
    }

    #[test]
    fn access_error_display_is_specific() {
        let conflict = TextureTimeError::AccessConflict {
            current: AccessState::GlWriting,
            requested: AccessState::WgpuReading,
        };
        let poisoned = TextureTimeError::ResourcePoisoned {
            reason: "test poison",
        };

        assert!(conflict.to_string().contains("access conflict"));
        assert!(poisoned.to_string().contains("test poison"));
    }

    #[test]
    fn native_allocation_error_display_is_backend_neutral() {
        let error = TextureTimeError::NativeAllocationFailed {
            backend: BackendKind::Metal,
            resource: "IOSurface",
            reason: "allocation returned nil",
        };

        let message = error.to_string();

        assert!(message.contains("native allocation failed"));
        assert!(message.contains("Metal"));
        assert!(message.contains("IOSurface"));
    }

    #[test]
    fn native_wrap_error_display_is_backend_neutral() {
        let error = TextureTimeError::NativeWrapFailed {
            backend: BackendKind::Metal,
            resource: "MTLTexture",
            reason: "texture creation returned nil",
        };

        let message = error.to_string();

        assert!(message.contains("native wrap failed"));
        assert!(message.contains("Metal"));
        assert!(message.contains("MTLTexture"));
    }

    #[test]
    fn hal_texture_wrap_error_display_is_backend_neutral() {
        let error = TextureTimeError::HalTextureWrapFailed {
            backend: BackendKind::Metal,
            resource: "MTLTexture",
            reason: "wgpu-hal Metal texture construction failed",
        };

        let message = error.to_string();

        assert!(message.contains("HAL texture wrap failed"));
        assert!(message.contains("Metal"));
        assert!(message.contains("MTLTexture"));
    }

    #[test]
    fn native_initialization_errors_display_backend_neutral_context() {
        let failed = TextureTimeError::NativeInitializationFailed {
            backend: BackendKind::Metal,
            resource: "MTLTexture",
            reason: "command buffer did not complete successfully",
        };
        let invalid = TextureTimeError::InvalidInitialization {
            backend: BackendKind::Metal,
            reason: "clear color red channel must be finite",
        };

        assert!(failed.to_string().contains("native initialization failed"));
        assert!(failed.to_string().contains("MTLTexture"));
        assert!(invalid.to_string().contains("invalid initialization"));
        assert!(invalid.to_string().contains("finite"));
    }

    #[test]
    fn wgpu_wrap_preflight_errors_display_backend_neutral_context() {
        let preflight = TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "resource is not ready",
        };
        let uninitialized = TextureTimeError::UninitializedResource {
            backend: BackendKind::Metal,
            resource: "MTLTexture",
        };
        let mismatch = TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "format mismatch",
        };
        let identity = TextureTimeError::DeviceIdentityUnconfirmed {
            backend: BackendKind::Metal,
        };

        assert!(preflight.to_string().contains("wgpu wrap preflight"));
        assert!(uninitialized.to_string().contains("uninitialized"));
        assert!(mismatch.to_string().contains("format mismatch"));
        assert!(identity.to_string().contains("unconfirmed"));
    }

    #[test]
    fn gl_wrap_preflight_errors_display_backend_neutral_context() {
        let preflight = TextureTimeError::GlWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "GL target recipe is not ready",
        };
        let context = TextureTimeError::GlContextUnavailable {
            reason: "current context token was not provided",
        };
        let interop = TextureTimeError::GlInteropUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::IOS,
            reason: "iOS OpenGL ES IOSurface binding path is deferred",
        };
        let creation = TextureTimeError::GlResourceCreationFailed {
            backend: BackendKind::Metal,
            resource: "framebuffer",
            reason: "gleam returned no object name",
        };
        let incomplete = TextureTimeError::GlFramebufferIncomplete {
            backend: BackendKind::Metal,
            status: 0x8cd6,
        };

        assert!(preflight.to_string().contains("GL wrap preflight"));
        assert!(context.to_string().contains("current context token"));
        assert!(interop.to_string().contains("iOS"));
        assert!(interop.to_string().contains("deferred"));
        assert!(creation.to_string().contains("GL resource creation failed"));
        assert!(creation.to_string().contains("framebuffer"));
        assert!(incomplete.to_string().contains("0x8cd6"));
    }

    #[test]
    fn gl_write_errors_display_backend_neutral_context() {
        let failed = TextureTimeError::GlWriteFailed {
            backend: BackendKind::Metal,
            operation: "GL framebuffer blit",
            reason: "OpenGL error after blit",
        };
        let invalid = TextureTimeError::InvalidGlWrite {
            backend: BackendKind::Metal,
            reason: "source rectangle is empty",
        };
        let sync = TextureTimeError::SynchronizationRequired {
            backend: BackendKind::Metal,
            reason: "GL write is pending wgpu synchronization",
        };

        assert!(failed.to_string().contains("GL write failed"));
        assert!(failed.to_string().contains("GL framebuffer blit"));
        assert!(invalid.to_string().contains("invalid GL write"));
        assert!(invalid.to_string().contains("source rectangle"));
        assert!(sync.to_string().contains("synchronization required"));
    }

    #[test]
    fn cross_api_sync_errors_display_backend_neutral_context() {
        let failed = TextureTimeError::CrossApiSynchronizationFailed {
            backend: BackendKind::Metal,
            direction: CrossApiSynchronizationDirection::GlToWgpu,
            reason: "GL fence wait failed",
        };
        let timeout = TextureTimeError::CrossApiSynchronizationTimedOut {
            backend: BackendKind::Metal,
            direction: CrossApiSynchronizationDirection::GlToWgpu,
            timeout_ns: 1,
        };
        let invalid_state = TextureTimeError::InvalidCrossApiSyncState {
            backend: BackendKind::Metal,
            current: CrossApiSyncState::Clean,
            expected: CrossApiSyncState::GlWritePendingWgpuSync,
        };
        let invalid_config = TextureTimeError::InvalidSynchronizationConfig {
            reason: "timeout must be nonzero",
        };

        assert!(failed
            .to_string()
            .contains("cross-API synchronization failed"));
        assert!(failed.to_string().contains("GlToWgpu"));
        assert!(timeout.to_string().contains("timed out"));
        assert!(timeout.to_string().contains("1 ns"));
        assert!(invalid_state.to_string().contains("expected"));
        assert!(invalid_config.to_string().contains("nonzero"));
    }

    #[test]
    fn wgpu_read_lease_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::WgpuReadLeaseUnavailable {
            backend: BackendKind::Metal,
            reason: "resource has pending GL write synchronization",
        };
        let invalid_state = TextureTimeError::InvalidWgpuReadLeaseState {
            backend: BackendKind::Metal,
            lifecycle: ResourceLifecycle::WrappedForGl,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::GlWritePendingWgpuSync,
        };
        let view_failed = TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "texture usage does not allow binding",
        };

        assert!(unavailable.to_string().contains("wgpu read lease"));
        assert!(unavailable.to_string().contains("pending GL write"));
        assert!(invalid_state.to_string().contains("WrappedForGl"));
        assert!(invalid_state.to_string().contains("GlWritePendingWgpuSync"));
        assert!(view_failed.to_string().contains("texture view"));
    }

    #[test]
    fn sampled_binding_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::WgpuSampledBindingUnavailable {
            backend: BackendKind::Metal,
            reason: "read lease is not ready",
        };
        let invalid_state = TextureTimeError::InvalidWgpuSampledBindingState {
            backend: BackendKind::Metal,
            lifecycle: ResourceLifecycle::WrappedForGl,
            initialization: ResourceInitialization::Initialized,
            sync_state: CrossApiSyncState::GlWritePendingWgpuSync,
        };
        let creation = TextureTimeError::WgpuBindGroupCreationFailed {
            backend: BackendKind::Metal,
            resource: "BindGroup",
            reason: "bind group descriptor validation failed",
        };

        assert!(unavailable.to_string().contains("sampled binding"));
        assert!(unavailable.to_string().contains("read lease"));
        assert!(invalid_state.to_string().contains("WrappedForGl"));
        assert!(invalid_state.to_string().contains("GlWritePendingWgpuSync"));
        assert!(creation.to_string().contains("BindGroup"));
    }

    #[test]
    fn render_pipeline_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::WgpuRenderPipelineUnavailable {
            backend: BackendKind::Metal,
            reason: "sampled binding package is not ready",
        };
        let unsupported = TextureTimeError::UnsupportedRenderTargetFormat {
            format: TextureTimeFormat::Bgra8Unorm,
        };
        let shader = TextureTimeError::WgpuShaderCreationFailed {
            backend: BackendKind::Metal,
            reason: "shader descriptor validation failed",
        };
        let pipeline = TextureTimeError::WgpuPipelineCreationFailed {
            backend: BackendKind::Metal,
            resource: "RenderPipeline",
            reason: "pipeline descriptor validation failed",
        };

        assert!(unavailable.to_string().contains("render pipeline"));
        assert!(unavailable.to_string().contains("sampled binding"));
        assert!(unsupported.to_string().contains("render target format"));
        assert!(shader.to_string().contains("shader module"));
        assert!(pipeline.to_string().contains("RenderPipeline"));
    }

    #[test]
    fn render_pass_encoding_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::WgpuRenderPassEncodingUnavailable {
            backend: BackendKind::Metal,
            reason: "sampled binding package is not ready",
        };
        let invalid_state = TextureTimeError::InvalidWgpuRenderPassEncodingState {
            backend: BackendKind::Metal,
            access_state: AccessState::Idle,
            sync_state: CrossApiSyncState::Clean,
        };
        let unsupported = TextureTimeError::UnsupportedRenderOutputPolicy {
            reason: "only Load/Store output policy is implemented",
        };
        let failed = TextureTimeError::WgpuRenderPassEncodingFailed {
            backend: BackendKind::Metal,
            operation: "draw fullscreen triangle",
            reason: "render pass encoding failed",
        };

        assert!(unavailable.to_string().contains("render pass encoding"));
        assert!(unavailable.to_string().contains("sampled binding"));
        assert!(invalid_state.to_string().contains("wgpu render pass"));
        assert!(unsupported.to_string().contains("render output policy"));
        assert!(failed.to_string().contains("draw fullscreen triangle"));
    }

    #[test]
    fn command_submission_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::WgpuCommandSubmissionUnavailable {
            backend: BackendKind::Metal,
            reason: "render pass encoding is not ready",
        };
        let invalid = TextureTimeError::InvalidWgpuSubmissionConfig {
            reason: "timeout must be greater than zero",
        };
        let failed = TextureTimeError::WgpuCommandSubmissionFailed {
            backend: BackendKind::Metal,
            operation: "queue submit",
            reason: "submission failed",
        };
        let timed_out = TextureTimeError::WgpuCommandSubmissionTimedOut {
            backend: BackendKind::Metal,
            timeout_ns: 42,
        };
        let completion = TextureTimeError::WgpuCommandCompletionFailed {
            backend: BackendKind::Metal,
            reason: "device poll failed",
        };

        assert!(unavailable.to_string().contains("command submission"));
        assert!(unavailable.to_string().contains("render pass encoding"));
        assert!(invalid.to_string().contains("submission config"));
        assert!(failed.to_string().contains("queue submit"));
        assert!(timed_out.to_string().contains("42"));
        assert!(completion.to_string().contains("device poll failed"));
    }

    #[test]
    fn frame_pipeline_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::FramePipelineUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            reason: "output view is missing",
        };
        let failed = TextureTimeError::FramePipelineFailed {
            backend: BackendKind::Metal,
            stage: FramePipelineStage::GlToWgpuSynchronization,
            reason: "GL fence wait timed out",
        };
        let invalid = TextureTimeError::InvalidFramePipelineConfig {
            reason: "source rectangle is empty",
        };

        assert!(unavailable.to_string().contains("frame pipeline"));
        assert!(unavailable.to_string().contains("output view"));
        assert!(failed.to_string().contains("GlToWgpuSynchronization"));
        assert!(failed.to_string().contains("GL fence wait timed out"));
        assert!(invalid.to_string().contains("frame pipeline config"));
    }

    #[test]
    fn surface_frame_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::SurfaceFrameUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            reason: "surface is missing",
        };
        let acquisition = TextureTimeError::SurfaceFrameAcquisitionFailed {
            backend: BackendKind::Metal,
            reason: "outdated surface",
        };
        let present = TextureTimeError::SurfaceFramePresentFailed {
            backend: BackendKind::Metal,
            reason: "present failed",
        };
        let invalid = TextureTimeError::InvalidSurfaceFrameConfig {
            reason: "surface format mismatch",
        };

        assert!(unavailable.to_string().contains("surface frame"));
        assert!(unavailable.to_string().contains("surface is missing"));
        assert!(acquisition.to_string().contains("outdated surface"));
        assert!(present.to_string().contains("present failed"));
        assert!(invalid.to_string().contains("surface frame config"));
    }

    #[test]
    fn resource_construction_errors_display_backend_neutral_context() {
        let unavailable = TextureTimeError::ResourceConstructionUnavailable {
            backend: BackendKind::Metal,
            platform: PlatformKind::MacOS,
            reason: "construction preflight failed",
        };
        let failed = TextureTimeError::ResourceConstructionFailed {
            backend: BackendKind::Metal,
            stage: ResourceConstructionStage::WrapForWgpu,
            reason: "wgpu wrap preflight failed",
        };
        let invalid = TextureTimeError::InvalidResourceConstructionConfig {
            reason: "clear color must be finite",
        };

        assert!(unavailable
            .to_string()
            .contains("resource construction unavailable"));
        assert!(unavailable
            .to_string()
            .contains("construction preflight failed"));
        assert!(failed.to_string().contains("WrapForWgpu"));
        assert!(failed.to_string().contains("wgpu wrap preflight failed"));
        assert!(invalid.to_string().contains("resource construction config"));
    }

    #[test]
    fn synchronization_maps_vulkan_external_memory_to_external_semaphore() {
        let plan = plan_synchronization(InteropPath::VulkanExternalMemoryFd);

        assert_eq!(plan.path, SynchronizationPath::VulkanExternalSemaphoreFd);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn synchronization_maps_dx12_shared_handle_to_shared_fence() {
        let plan = plan_synchronization(InteropPath::Dx12D3D11SharedHandle);

        assert_eq!(plan.path, SynchronizationPath::Dx12SharedFence);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn synchronization_maps_metal_iosurface_to_backend_boundary() {
        let plan = plan_synchronization(InteropPath::MetalIoSurface);

        assert_eq!(plan.path, SynchronizationPath::MetalBackendBoundary);
        assert!(!plan.supports_cpu_fallback);
    }

    #[test]
    fn all_synchronization_plans_disable_cpu_fallback() {
        for path in [
            InteropPath::VulkanExternalMemoryFd,
            InteropPath::Dx12D3D11SharedHandle,
            InteropPath::MetalIoSurface,
        ] {
            assert!(!plan_synchronization(path).supports_cpu_fallback);
        }
    }
}
