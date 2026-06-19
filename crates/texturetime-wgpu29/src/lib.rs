#![deny(unsafe_op_in_unsafe_fn)]
#![deny(clippy::undocumented_unsafe_blocks)]
//! wgpu 29 adapter boundary for texturetime.
//!
//! This crate owns references to the wgpu 29 / wgpu-hal 29 type universe. It
//! can perform dry-run planning and temporary HAL access probes, but it does
//! not create native textures or wrap HAL resources.

mod backend;

use texturetime_core::{
    capabilities_for_backend, plan_interop, plan_synchronization, AccessState, AccessTracker,
    BackendKind, InteropPath, InteropPlan, PlatformKind, ResourceLifecycle, ResourceOwnership,
    SharedTextureDescriptor, SynchronizationPlan, TextureTimeCapabilities, TextureTimeError,
    TextureTimeFormat, TextureTimeUsage, WgpuAdapter, WgpuReadPermit,
};

/// Result of probing access to the internal wgpu-hal device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HalAccessReport {
    /// Backend that was probed.
    pub backend: BackendKind,
    /// Whether a matching HAL device guard was reachable.
    pub available: bool,
}

/// Adapter wrapper for a wgpu 29 device.
#[derive(Debug, Clone, Copy)]
pub struct Wgpu29Adapter<'a> {
    device: &'a wgpu::Device,
    backend: BackendKind,
}

/// Owned dry-run descriptor plan for a wgpu 29 texture.
///
/// This is not a `wgpu::Texture` and does not allocate GPU resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wgpu29TextureDescriptorPlan {
    /// Planned texture size.
    pub size: wgpu::Extent3d,
    /// Planned mip level count.
    pub mip_level_count: u32,
    /// Planned sample count.
    pub sample_count: u32,
    /// Planned texture dimension.
    pub dimension: wgpu::TextureDimension,
    /// Planned wgpu texture format.
    pub format: wgpu::TextureFormat,
    /// Planned wgpu texture usages.
    pub usage: wgpu::TextureUsages,
}

impl Wgpu29TextureDescriptorPlan {
    /// Creates a borrowed wgpu texture descriptor from this owned plan.
    ///
    /// This only creates a descriptor value. It does not create a texture.
    pub fn as_wgpu_descriptor<'a>(&'a self, label: Option<&'a str>) -> wgpu::TextureDescriptor<'a> {
        wgpu::TextureDescriptor {
            label,
            size: self.size,
            mip_level_count: self.mip_level_count,
            sample_count: self.sample_count,
            dimension: self.dimension,
            format: self.format,
            usage: self.usage,
            view_formats: &[],
        }
    }
}

/// Dry-run build plan for a shared texture on wgpu 29.
///
/// This does not own GPU resources and does not imply that shared texture
/// construction is implemented.
#[derive(Debug, Clone)]
pub struct Wgpu29BuildPlan {
    /// Validated texturetime descriptor.
    pub descriptor: SharedTextureDescriptor,
    /// Planned backend/platform interop path.
    pub interop: InteropPlan,
    /// Planned wgpu texture descriptor fields.
    pub texture: Wgpu29TextureDescriptorPlan,
    /// HAL access probe result used for this plan.
    pub hal: HalAccessReport,
    /// Planned resource ownership.
    pub ownership: ResourceOwnership,
    /// Planned resource lifecycle state.
    pub lifecycle: ResourceLifecycle,
    /// Planned backend synchronization path.
    pub synchronization: SynchronizationPlan,
    /// Initial CPU-side access state for the plan.
    pub access_state: AccessState,
}

impl Wgpu29BuildPlan {
    /// Describes the backend-specific native construction path for this plan.
    ///
    /// This returns a dry-run description only. It does not allocate native
    /// resources, import or export external memory, wrap GL objects, or create
    /// wgpu textures.
    pub fn describe_native_construction(
        &self,
    ) -> Result<NativeConstructionPlanDescription, TextureTimeError> {
        backend::describe_native_construction_for_plan(self).map(Into::into)
    }
}

/// Public dry-run description of the planned backend construction path.
///
/// This is not a resource and contains no native handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeConstructionPlanDescription {
    /// Backend that would be used by a later native construction phase.
    pub backend: BackendKind,
    /// Planned interop path for the backend.
    pub interop_path: InteropPath,
    /// Planned resource ownership.
    pub ownership: ResourceOwnership,
    /// Initial lifecycle state.
    pub lifecycle: ResourceLifecycle,
    /// Planned synchronization path.
    pub synchronization: SynchronizationPlan,
    /// Whether a later phase must wrap the resource for GL writes.
    pub requires_gl_wrap: bool,
    /// Whether a later phase must wrap the resource for wgpu reads.
    pub requires_wgpu_wrap: bool,
}

impl From<backend::NativeConstructionPlan> for NativeConstructionPlanDescription {
    fn from(plan: backend::NativeConstructionPlan) -> Self {
        Self {
            backend: plan.backend,
            interop_path: plan.interop_path,
            ownership: plan.ownership,
            lifecycle: plan.initial_lifecycle,
            synchronization: plan.synchronization,
            requires_gl_wrap: plan.requires_gl_wrap,
            requires_wgpu_wrap: plan.requires_wgpu_wrap,
        }
    }
}

/// Experimental macOS-only Apple shared texture facade.
///
/// This is not the final cross-platform `SharedTexture` API. It owns the
/// backend-private Apple resource chain and only exposes a narrow frame method
/// that presents the caller-bound current `GL_READ_FRAMEBUFFER` into a
/// caller-provided, already-configured wgpu surface.
#[cfg(all(target_os = "macos", feature = "experimental-macos-apple"))]
pub struct MacosAppleSharedTexture<'gl> {
    target: backend::apple_gl::AppleGlWriteTargetAllocation<'gl>,
    tracker: AccessTracker,
    _not_send_sync: std::marker::PhantomData<std::rc::Rc<()>>,
}

#[cfg(all(target_os = "macos", feature = "experimental-macos-apple"))]
impl std::fmt::Debug for MacosAppleSharedTexture<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MacosAppleSharedTexture")
            .field("target", &self.target)
            .field("access_state", &self.tracker.state())
            .finish_non_exhaustive()
    }
}

#[cfg(all(target_os = "macos", feature = "experimental-macos-apple"))]
impl<'gl> MacosAppleSharedTexture<'gl> {
    /// Constructs the experimental macOS Apple resource chain.
    ///
    /// The constructor validates and plans the descriptor, then delegates to
    /// the private Apple construction pipeline. It does not accept raw GL,
    /// IOSurface, Metal, or wgpu resource handles.
    pub fn new(
        adapter: &crate::Wgpu29Adapter<'_>,
        descriptor: SharedTextureDescriptor,
        gl: &'gl texturetime_gleam::GleamGlContext<'gl>,
        config: texturetime_core::ResourceConstructionConfig,
    ) -> Result<Self, TextureTimeError> {
        descriptor.validate()?;
        let build_plan = adapter.plan_shared_texture(&descriptor, PlatformKind::MacOS)?;
        let (target, _construction_outcome) =
            backend::apple_gl::construct_private_macos_apple_gl_wgpu_target(
                adapter,
                &build_plan,
                gl,
                config,
            )?;

        Ok(Self {
            target,
            tracker: AccessTracker::new(),
            _not_send_sync: std::marker::PhantomData,
        })
    }

    /// Presents the caller-bound current `GL_READ_FRAMEBUFFER` into a surface.
    ///
    /// The caller owns and configures `surface`, owns `queue`, and must bind the
    /// intended GL producer source to `GL_READ_FRAMEBUFFER` before calling this
    /// method. This method does not create or configure a surface and does not
    /// expose the acquired `SurfaceTexture`.
    pub fn present_current_gl_read_framebuffer(
        &mut self,
        adapter: &crate::Wgpu29Adapter<'_>,
        surface: &wgpu::Surface<'_>,
        queue: &wgpu::Queue,
        config: texturetime_core::SurfaceFrameConfig,
    ) -> Result<texturetime_core::SurfaceFrameOutcome, TextureTimeError> {
        backend::apple_gl::run_private_macos_apple_surface_frame(
            adapter,
            surface,
            queue,
            &mut self.target,
            &self.tracker,
            config,
        )
    }
}

impl<'a> Wgpu29Adapter<'a> {
    /// Creates an adapter boundary from a wgpu 29 device.
    ///
    /// The backend is `Unknown` until adapter information is supplied.
    pub fn new(device: &'a wgpu::Device) -> Self {
        Self {
            device,
            backend: BackendKind::Unknown,
        }
    }

    /// Creates an adapter boundary from a wgpu 29 device and adapter info.
    pub fn with_adapter_info(device: &'a wgpu::Device, adapter_info: &wgpu::AdapterInfo) -> Self {
        Self::from_device_and_adapter_info(device, adapter_info)
    }

    /// Creates an adapter boundary from a wgpu 29 device and adapter info.
    pub fn from_device_and_adapter_info(
        device: &'a wgpu::Device,
        adapter_info: &wgpu::AdapterInfo,
    ) -> Self {
        Self {
            device,
            backend: detect_backend_kind(adapter_info),
        }
    }

    /// Returns the borrowed wgpu 29 device.
    pub fn device(&self) -> &'a wgpu::Device {
        self.device
    }

    /// Returns the detected texturetime backend kind.
    pub fn backend_kind(&self) -> BackendKind {
        self.backend
    }

    /// Probes whether this adapter can reach the matching internal HAL device.
    ///
    /// This does not store the HAL guard and does not imply that texture sharing
    /// is implemented.
    pub fn probe_hal_access(&self) -> Result<HalAccessReport, TextureTimeError> {
        let available = match self.backend {
            BackendKind::Vulkan => self.probe_vulkan_hal_device(),
            BackendKind::Metal => self.probe_metal_hal_device(),
            BackendKind::Dx12 => self.probe_dx12_hal_device(),
            BackendKind::Unknown => {
                return Err(TextureTimeError::HalAccessUnavailable {
                    backend: self.backend,
                });
            }
            _ => {
                return Err(TextureTimeError::HalAccessUnavailable {
                    backend: self.backend,
                });
            }
        };

        Ok(HalAccessReport {
            backend: self.backend,
            available,
        })
    }

    /// Creates a dry-run build plan for a shared texture.
    ///
    /// This method validates descriptors, selects the planned interop path,
    /// maps wgpu 29 descriptor fields, and probes HAL access. It does not create
    /// GPU resources.
    pub fn plan_shared_texture(
        &self,
        desc: &SharedTextureDescriptor,
        platform: PlatformKind,
    ) -> Result<Wgpu29BuildPlan, TextureTimeError> {
        let _planned = plan_interop_and_texture(desc, self.backend, platform)?;
        let hal = self.probe_hal_access()?;

        plan_shared_texture_from_parts(desc, self.backend, platform, hal)
    }

    /// Begins a CPU-side wgpu read access section.
    ///
    /// This does not call wgpu APIs and does not perform GPU synchronization.
    pub fn begin_read<'b>(
        &'b self,
        tracker: &'b AccessTracker,
    ) -> Result<WgpuReadPermit<'b>, TextureTimeError> {
        tracker.begin_wgpu_read()
    }

    fn probe_vulkan_hal_device(&self) -> bool {
        // SAFETY: This Phase 3 probe only asks wgpu for a temporary guard to
        // the Vulkan HAL device for this exact `wgpu::Device`. The guard is not
        // stored, no HAL methods are called, and no resource is destroyed or
        // wrapped. Dropping the guard immediately preserves wgpu's ownership.
        unsafe { self.device.as_hal::<wgpu::hal::api::Vulkan>() }.is_some()
    }

    fn probe_metal_hal_device(&self) -> bool {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        {
            // SAFETY: This Phase 3 probe only asks wgpu for a temporary guard
            // to the Metal HAL device for this exact `wgpu::Device`. The guard
            // is not stored, no HAL methods are called, and no resource is
            // destroyed or wrapped. Dropping the guard immediately preserves
            // wgpu's ownership.
            unsafe { self.device.as_hal::<wgpu::hal::api::Metal>() }.is_some()
        }

        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        {
            false
        }
    }

    fn probe_dx12_hal_device(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            // SAFETY: This Phase 3 probe only asks wgpu for a temporary guard
            // to the DX12 HAL device for this exact `wgpu::Device`. The guard
            // is not stored, no HAL methods are called, and no resource is
            // destroyed or wrapped. Dropping the guard immediately preserves
            // wgpu's ownership.
            unsafe { self.device.as_hal::<wgpu::hal::api::Dx12>() }.is_some()
        }

        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }
}

impl WgpuAdapter for Wgpu29Adapter<'_> {
    type Device = wgpu::Device;
    type Texture = wgpu::Texture;

    fn backend_kind(&self) -> BackendKind {
        self.backend
    }

    fn capabilities(&self) -> TextureTimeCapabilities {
        capabilities_for_backend(self.backend)
    }
}

/// Maps texturetime formats to wgpu 29 texture formats.
pub fn map_texture_format(format: TextureTimeFormat) -> wgpu::TextureFormat {
    match format {
        TextureTimeFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        TextureTimeFormat::Bgra8Unorm => wgpu::TextureFormat::Bgra8Unorm,
    }
}

/// Maps texturetime usage to wgpu 29 texture usages.
pub fn map_texture_usage(usage: TextureTimeUsage) -> wgpu::TextureUsages {
    match usage {
        TextureTimeUsage::SampledByWgpu | TextureTimeUsage::RenderedByGlThenSampledByWgpu => {
            wgpu::TextureUsages::TEXTURE_BINDING
        }
    }
}

/// Creates the wgpu 29 texture descriptor plan for a validated descriptor.
pub fn plan_wgpu_texture_descriptor(
    desc: &SharedTextureDescriptor,
) -> Result<Wgpu29TextureDescriptorPlan, TextureTimeError> {
    desc.validate()?;

    Ok(texture_descriptor_plan_from_validated(desc))
}

fn texture_descriptor_plan_from_validated(
    desc: &SharedTextureDescriptor,
) -> Wgpu29TextureDescriptorPlan {
    Wgpu29TextureDescriptorPlan {
        size: wgpu::Extent3d {
            width: desc.width,
            height: desc.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: map_texture_format(desc.format),
        usage: map_texture_usage(desc.usage),
    }
}

fn plan_interop_and_texture(
    desc: &SharedTextureDescriptor,
    backend: BackendKind,
    platform: PlatformKind,
) -> Result<(InteropPlan, Wgpu29TextureDescriptorPlan), TextureTimeError> {
    desc.validate()?;
    let interop = plan_interop(backend, platform)?;
    let texture = texture_descriptor_plan_from_validated(desc);

    Ok((interop, texture))
}

pub(crate) fn plan_shared_texture_from_parts(
    desc: &SharedTextureDescriptor,
    backend: BackendKind,
    platform: PlatformKind,
    hal: HalAccessReport,
) -> Result<Wgpu29BuildPlan, TextureTimeError> {
    let (interop, texture) = plan_interop_and_texture(desc, backend, platform)?;

    build_plan_from_mapped_parts(desc, backend, interop, texture, hal)
}

fn build_plan_from_mapped_parts(
    desc: &SharedTextureDescriptor,
    backend: BackendKind,
    interop: InteropPlan,
    texture: Wgpu29TextureDescriptorPlan,
    hal: HalAccessReport,
) -> Result<Wgpu29BuildPlan, TextureTimeError> {
    if hal.backend != backend {
        return Err(TextureTimeError::BackendMismatch {
            expected: backend,
            actual: hal.backend,
        });
    }

    if !hal.available {
        return Err(TextureTimeError::HalAccessUnavailable { backend });
    }

    let synchronization = plan_synchronization(interop.path);

    Ok(Wgpu29BuildPlan {
        descriptor: desc.clone(),
        interop,
        texture,
        hal,
        ownership: ResourceOwnership::TextureTimeOwned,
        lifecycle: ResourceLifecycle::Planned,
        synchronization,
        access_state: AccessState::Idle,
    })
}

/// Converts a wgpu 29 adapter's backend into texturetime's backend kind.
pub fn detect_backend_kind(adapter_info: &wgpu::AdapterInfo) -> BackendKind {
    backend_kind_from_wgpu(adapter_info.backend)
}

/// Converts a wgpu 29 backend enum into texturetime's backend kind.
pub fn backend_kind_from_wgpu(backend: wgpu::Backend) -> BackendKind {
    match backend {
        wgpu::Backend::Vulkan => BackendKind::Vulkan,
        wgpu::Backend::Metal => BackendKind::Metal,
        wgpu::Backend::Dx12 => BackendKind::Dx12,
        wgpu::Backend::Noop | wgpu::Backend::Gl | wgpu::Backend::BrowserWebGpu => {
            BackendKind::Unknown
        }
    }
}

/// Returns whether a wgpu 29 adapter is in texturetime's backend support plan.
pub fn adapter_backend_is_planned(adapter_info: &wgpu::AdapterInfo) -> bool {
    texturetime_core::supports_backend(detect_backend_kind(adapter_info))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter_info(backend: wgpu::Backend) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "test adapter".to_owned(),
            vendor: 0,
            device: 0,
            device_type: wgpu::DeviceType::Other,
            device_pci_bus_id: String::new(),
            driver: String::new(),
            driver_info: String::new(),
            backend,
            subgroup_min_size: wgpu::MINIMUM_SUBGROUP_MIN_SIZE,
            subgroup_max_size: wgpu::MAXIMUM_SUBGROUP_MAX_SIZE,
            transient_saves_memory: false,
        }
    }

    fn shared_descriptor() -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            320,
            240,
            TextureTimeFormat::Rgba8Unorm,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    fn hal_report(backend: BackendKind, available: bool) -> HalAccessReport {
        HalAccessReport { backend, available }
    }

    fn assert_successful_plan_contract(
        plan: &Wgpu29BuildPlan,
        expected_sync_path: texturetime_core::SynchronizationPath,
    ) {
        assert_eq!(plan.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(plan.lifecycle, ResourceLifecycle::Planned);
        assert_eq!(plan.access_state, AccessState::Idle);
        assert_eq!(plan.synchronization.path, expected_sync_path);
        assert!(!plan.synchronization.supports_cpu_fallback);
    }

    fn assert_construction_description_contract(
        description: &NativeConstructionPlanDescription,
        expected_backend: BackendKind,
        expected_path: InteropPath,
        expected_sync_path: texturetime_core::SynchronizationPath,
    ) {
        assert_eq!(description.backend, expected_backend);
        assert_eq!(description.interop_path, expected_path);
        assert_eq!(description.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(description.lifecycle, ResourceLifecycle::Planned);
        assert_eq!(description.synchronization.path, expected_sync_path);
        assert!(!description.synchronization.supports_cpu_fallback);
        assert!(description.requires_gl_wrap);
        assert!(description.requires_wgpu_wrap);
    }

    #[test]
    fn vulkan_maps_to_texturetime_vulkan() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Vulkan)),
            BackendKind::Vulkan
        );
    }

    #[test]
    fn metal_maps_to_texturetime_metal() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Metal)),
            BackendKind::Metal
        );
    }

    #[test]
    fn dx12_maps_to_texturetime_dx12() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Dx12)),
            BackendKind::Dx12
        );
    }

    #[test]
    fn gl_maps_to_unknown() {
        let info = adapter_info(wgpu::Backend::Gl);

        assert_eq!(detect_backend_kind(&info), BackendKind::Unknown);
        assert!(!adapter_backend_is_planned(&info));
    }

    #[test]
    fn browser_webgpu_and_noop_map_to_unknown() {
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::BrowserWebGpu)),
            BackendKind::Unknown
        );
        assert_eq!(
            detect_backend_kind(&adapter_info(wgpu::Backend::Noop)),
            BackendKind::Unknown
        );
    }

    #[test]
    fn non_native_wgpu_backends_have_no_interop_plan() {
        for backend in [
            wgpu::Backend::Gl,
            wgpu::Backend::BrowserWebGpu,
            wgpu::Backend::Noop,
        ] {
            let kind = detect_backend_kind(&adapter_info(backend));
            let error = texturetime_core::plan_interop(kind, texturetime_core::PlatformKind::Linux)
                .unwrap_err();

            assert!(matches!(
                error,
                TextureTimeError::InteropPlanUnavailable {
                    backend: BackendKind::Unknown,
                    ..
                }
            ));
        }
    }

    #[test]
    fn maps_rgba8_unorm() {
        assert_eq!(
            map_texture_format(TextureTimeFormat::Rgba8Unorm),
            wgpu::TextureFormat::Rgba8Unorm
        );
    }

    #[test]
    fn maps_bgra8_unorm() {
        assert_eq!(
            map_texture_format(TextureTimeFormat::Bgra8Unorm),
            wgpu::TextureFormat::Bgra8Unorm
        );
    }

    #[test]
    fn usage_sampled_by_wgpu_is_texture_binding_only() {
        let usage = map_texture_usage(TextureTimeUsage::SampledByWgpu);

        assert_eq!(usage, wgpu::TextureUsages::TEXTURE_BINDING);
        assert!(!usage.contains(wgpu::TextureUsages::COPY_SRC));
        assert!(!usage.contains(wgpu::TextureUsages::COPY_DST));
        assert!(!usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT));
    }

    #[test]
    fn usage_rendered_by_gl_then_sampled_by_wgpu_is_texture_binding_only() {
        let usage = map_texture_usage(TextureTimeUsage::RenderedByGlThenSampledByWgpu);

        assert_eq!(usage, wgpu::TextureUsages::TEXTURE_BINDING);
        assert!(!usage.contains(wgpu::TextureUsages::COPY_SRC));
        assert!(!usage.contains(wgpu::TextureUsages::COPY_DST));
        assert!(!usage.contains(wgpu::TextureUsages::RENDER_ATTACHMENT));
    }

    #[test]
    fn descriptor_plan_uses_fixed_phase_4_texture_shape() {
        let plan = plan_wgpu_texture_descriptor(&shared_descriptor()).unwrap();

        assert_eq!(
            plan.size,
            wgpu::Extent3d {
                width: 320,
                height: 240,
                depth_or_array_layers: 1,
            }
        );
        assert_eq!(plan.mip_level_count, 1);
        assert_eq!(plan.sample_count, 1);
        assert_eq!(plan.dimension, wgpu::TextureDimension::D2);
        assert_eq!(plan.format, wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!(plan.usage, wgpu::TextureUsages::TEXTURE_BINDING);
    }

    #[test]
    fn descriptor_plan_can_create_borrowed_wgpu_descriptor() {
        let plan = plan_wgpu_texture_descriptor(&shared_descriptor()).unwrap();
        let descriptor = plan.as_wgpu_descriptor(Some("dry-run"));

        assert_eq!(descriptor.label, Some("dry-run"));
        assert_eq!(descriptor.view_formats, &[]);
        assert_eq!(descriptor.size.width, 320);
    }

    #[test]
    fn dry_run_validation_happens_before_backend_planning() {
        let mut desc = shared_descriptor();
        desc.width = 0;

        let error = plan_shared_texture_from_parts(
            &desc,
            BackendKind::Unknown,
            PlatformKind::Unknown,
            hal_report(BackendKind::Unknown, false),
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason == "width must be greater than zero"
        ));
    }

    #[test]
    fn linux_vulkan_plan_maps_to_external_memory_fd() {
        let plan = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Vulkan,
            PlatformKind::Linux,
            hal_report(BackendKind::Vulkan, true),
        )
        .unwrap();

        assert_eq!(
            plan.interop.path,
            texturetime_core::InteropPath::VulkanExternalMemoryFd
        );
        assert_eq!(plan.texture.format, wgpu::TextureFormat::Rgba8Unorm);
        assert!(!plan.interop.supports_cpu_fallback);
        assert_successful_plan_contract(
            &plan,
            texturetime_core::SynchronizationPath::VulkanExternalSemaphoreFd,
        );

        let construction = plan.describe_native_construction().unwrap();
        assert_construction_description_contract(
            &construction,
            BackendKind::Vulkan,
            InteropPath::VulkanExternalMemoryFd,
            texturetime_core::SynchronizationPath::VulkanExternalSemaphoreFd,
        );
    }

    #[test]
    fn dx12_windows_plan_maps_to_d3d11_shared_handle() {
        let plan = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Dx12,
            PlatformKind::Windows,
            hal_report(BackendKind::Dx12, true),
        )
        .unwrap();

        assert_eq!(
            plan.interop.path,
            texturetime_core::InteropPath::Dx12D3D11SharedHandle
        );
        assert!(!plan.interop.supports_cpu_fallback);
        assert_successful_plan_contract(
            &plan,
            texturetime_core::SynchronizationPath::Dx12SharedFence,
        );

        let construction = plan.describe_native_construction().unwrap();
        assert_construction_description_contract(
            &construction,
            BackendKind::Dx12,
            InteropPath::Dx12D3D11SharedHandle,
            texturetime_core::SynchronizationPath::Dx12SharedFence,
        );
    }

    #[test]
    fn metal_macos_plan_maps_to_iosurface() {
        let plan = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Metal,
            PlatformKind::MacOS,
            hal_report(BackendKind::Metal, true),
        )
        .unwrap();

        assert_eq!(
            plan.interop.path,
            texturetime_core::InteropPath::MetalIoSurface
        );
        assert!(!plan.interop.supports_cpu_fallback);
        assert_successful_plan_contract(
            &plan,
            texturetime_core::SynchronizationPath::MetalBackendBoundary,
        );

        let construction = plan.describe_native_construction().unwrap();
        assert_construction_description_contract(
            &construction,
            BackendKind::Metal,
            InteropPath::MetalIoSurface,
            texturetime_core::SynchronizationPath::MetalBackendBoundary,
        );
    }

    #[test]
    fn mismatched_backend_path_has_no_construction_description() {
        let mut plan = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Vulkan,
            PlatformKind::Linux,
            hal_report(BackendKind::Vulkan, true),
        )
        .unwrap();
        plan.interop.path = InteropPath::MetalIoSurface;

        let error = plan.describe_native_construction().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Vulkan,
                ..
            }
        ));
    }

    #[test]
    fn unsupported_backend_has_no_construction_description() {
        let mut plan = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Vulkan,
            PlatformKind::Linux,
            hal_report(BackendKind::Vulkan, true),
        )
        .unwrap();
        plan.interop.backend = BackendKind::Unknown;

        let error = plan.describe_native_construction().unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Unknown,
                ..
            }
        ));
    }

    #[test]
    fn unsupported_backend_has_no_dry_run_plan() {
        let error = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Unknown,
            PlatformKind::Linux,
            hal_report(BackendKind::Unknown, true),
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Unknown,
                ..
            }
        ));
    }

    #[test]
    fn hal_unavailable_fails_without_fallback() {
        let error = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Vulkan,
            PlatformKind::Linux,
            hal_report(BackendKind::Vulkan, false),
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::HalAccessUnavailable {
                backend: BackendKind::Vulkan
            }
        ));
    }

    #[test]
    fn hal_backend_mismatch_fails() {
        let error = plan_shared_texture_from_parts(
            &shared_descriptor(),
            BackendKind::Vulkan,
            PlatformKind::Linux,
            hal_report(BackendKind::Metal, true),
        )
        .unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::BackendMismatch {
                expected: BackendKind::Vulkan,
                actual: BackendKind::Metal
            }
        ));
    }

    fn crate_source(relative: &str) -> String {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative))
            .unwrap()
    }

    #[test]
    fn experimental_macos_apple_feature_is_not_default() {
        let manifest = crate_source("Cargo.toml");

        assert!(manifest.contains("default = []"));
        assert!(manifest.contains("experimental-macos-apple = [\"apple-gl-gleam\"]"));
    }

    #[test]
    fn macos_apple_shared_texture_is_experimental_macos_only() {
        let source = crate_source("src/lib.rs");

        assert!(source.contains(
            "#[cfg(all(target_os = \"macos\", feature = \"experimental-macos-apple\"))]\npub struct MacosAppleSharedTexture<'gl>"
        ));
        assert!(source.contains("target: backend::apple_gl::AppleGlWriteTargetAllocation<'gl>"));
        assert!(source.contains("tracker: AccessTracker"));
        assert!(source.contains("_not_send_sync: std::marker::PhantomData<std::rc::Rc<()>>"));
        assert!(!source.contains(&["pub ", "target:"].concat()));
        assert!(!source.contains(&["pub ", "tracker:"].concat()));
    }

    #[test]
    fn experimental_constructor_uses_private_construction_pipeline() {
        let source = crate_source("src/lib.rs");
        let constructor_start = source
            .find("pub fn new(")
            .expect("experimental constructor must exist");
        let constructor_end = source[constructor_start..]
            .find("\n    }\n\n    /// Presents")
            .map(|offset| constructor_start + offset)
            .expect("experimental constructor end marker must exist");
        let constructor = &source[constructor_start..constructor_end];

        assert!(constructor.contains("descriptor.validate()?"));
        assert!(
            constructor.contains("adapter.plan_shared_texture(&descriptor, PlatformKind::MacOS)?")
        );
        assert!(constructor.contains("construct_private_macos_apple_gl_wgpu_target"));
        assert!(!constructor.contains("allocate_iosurface_for_plan"));
        assert!(!constructor.contains("create_metal_texture_for_iosurface"));
        assert!(!constructor.contains("create_macos_cgl_write_target_with_gleam"));
    }

    #[test]
    fn experimental_frame_method_uses_private_surface_helper() {
        let source = crate_source("src/lib.rs");
        let method_start = source
            .find("pub fn present_current_gl_read_framebuffer")
            .expect("experimental frame method must exist");
        let method_end = source[method_start..]
            .find("\n    }\n}\n\nimpl<'a> Wgpu29Adapter")
            .map(|offset| method_start + offset)
            .expect("experimental frame method end marker must exist");
        let method = &source[method_start..method_end];

        assert!(method.contains("surface: &wgpu::Surface<'_>"));
        assert!(method.contains("queue: &wgpu::Queue"));
        assert!(method.contains("run_private_macos_apple_surface_frame"));
        assert!(!method.contains(&["get_current", "_texture"].concat()));
        assert!(!method.contains(&[".", "present("].concat()));
        assert!(!method.contains(&[".", "configure("].concat()));
    }

    #[test]
    fn experimental_public_api_exposes_no_backend_resource_accessors() {
        let source = crate_source("src/lib.rs");
        let forbidden = [
            ["from_gl", "_texture"].concat(),
            ["import_gl", "_texture"].concat(),
            ["gl", "_texture_id"].concat(),
            ["gl", "_frame", "buffer_id"].concat(),
            ["iosurface", "_id"].concat(),
            ["raw", "_iosurface"].concat(),
            ["raw", "_mtl_texture"].concat(),
            ["pub fn ", "wgpu", "_texture"].concat(),
            ["pub fn ", "texture_view"].concat(),
            ["pub fn ", "bind_group"].concat(),
            ["pub fn ", "render_pipeline"].concat(),
            ["wgpu", "::TextureView"].concat(),
            ["wgpu", "::BindGroup"].concat(),
            ["wgpu", "::RenderPipeline"].concat(),
            ["IOSurface", "Ref"].concat(),
            ["IOSurface", "ID"].concat(),
            ["MTL", "Texture"].concat(),
            ["MTL", "Device"].concat(),
            ["CGL", "ContextObj"].concat(),
            ["GL", "uint"].concat(),
        ];

        for forbidden in forbidden {
            assert!(!source.contains(&forbidden));
        }
    }
}
