//! Private Metal / IOSurface construction boundary.

use core::fmt;

use texturetime_core::{
    plan_synchronization, BackendKind, ClearColor, InitializationStrategy, InteropPath,
    PlatformKind, ResourceInitialization, ResourceLifecycle, ResourceOwnership, TextureTimeError,
    TextureTimeFormat, WgpuWrapReadiness, WgpuWrapReadinessReport,
};

use super::{BackendDriver, NativeConstructionPlan};

const UNSUPPORTED_PLATFORM_REASON: &str =
    "Metal IOSurface construction is planned only for target_os = \"macos\" or target_os = \"ios\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedMetalIoSurface;

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple {
    //! Apple framework imports for IOSurface allocation and Metal texture
    //! creation stay behind this target gate.

    use objc2::{rc::Retained, runtime::ProtocolObject};
    use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString, CFType};
    use objc2_io_surface::{
        kIOSurfaceBytesPerElement, kIOSurfaceBytesPerRow, kIOSurfaceHeight, kIOSurfacePixelFormat,
        kIOSurfaceWidth, IOSurfaceRef,
    };
    use objc2_metal::{
        MTLClearColor, MTLCommandBuffer, MTLCommandBufferStatus, MTLCommandEncoder,
        MTLCommandQueue, MTLDevice, MTLLoadAction, MTLPixelFormat, MTLRenderPassDescriptor,
        MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureType,
        MTLTextureUsage,
    };
    use texturetime_core::{BackendKind, ClearColor, TextureTimeError};

    use super::{
        plan_iosurface_properties, validate_metal_texture_descriptor_plan,
        AppleMetalDeviceIdentity, AppleMetalIoSurfaceDescriptor, AppleMetalPixelFormat,
        AppleMetalStorageMode, AppleMetalTextureDescriptorPlan, AppleMetalTextureType,
        AppleMetalTextureUsages,
    };

    pub(super) type RetainedIoSurface = CFRetained<IOSurfaceRef>;
    pub(super) type RetainedMetalTexture = Retained<ProtocolObject<dyn MTLTexture>>;
    type IoSurfaceProperties = CFDictionary<CFString, CFType>;

    pub(super) fn build_iosurface_properties(
        desc: &AppleMetalIoSurfaceDescriptor,
    ) -> Result<CFRetained<IoSurfaceProperties>, TextureTimeError> {
        let plan = plan_iosurface_properties(desc)?;

        // SAFETY: These are immutable property-key symbols exported by the
        // IOSurface framework. The references are used only while constructing
        // a CFDictionary that retains its inputs.
        let keys = unsafe {
            [
                kIOSurfaceWidth,
                kIOSurfaceHeight,
                kIOSurfaceBytesPerElement,
                kIOSurfaceBytesPerRow,
                kIOSurfacePixelFormat,
            ]
        };
        let width = CFNumber::new_i64(i64::from(plan.width));
        let height = CFNumber::new_i64(i64::from(plan.height));
        let bytes_per_element =
            CFNumber::new_i64(i64::try_from(plan.bytes_per_element).map_err(|_| {
                TextureTimeError::InvalidDescriptor {
                    reason: "IOSurface bytes_per_element does not fit i64",
                }
            })?);
        let bytes_per_row = CFNumber::new_i64(i64::try_from(plan.bytes_per_row).map_err(|_| {
            TextureTimeError::InvalidDescriptor {
                reason: "IOSurface bytes_per_row does not fit i64",
            }
        })?);
        let pixel_format = CFNumber::new_i64(i64::from(plan.pixel_format.as_ostype()));
        let values: [&CFType; 5] = [
            width.as_ref(),
            height.as_ref(),
            bytes_per_element.as_ref(),
            bytes_per_row.as_ref(),
            pixel_format.as_ref(),
        ];

        Ok(CFDictionary::from_slices(&keys, &values))
    }

    pub(super) fn allocate_iosurface(
        properties: &IoSurfaceProperties,
    ) -> Result<RetainedIoSurface, TextureTimeError> {
        // SAFETY: The CFDictionary is retained for the duration of the call,
        // contains the required IOSurface creation keys, and IOSurfaceRef::new
        // returns a retained object on success. The retained IOSurface remains
        // crate-private and is not exposed as a raw handle.
        unsafe { IOSurfaceRef::new(properties.as_ref()) }.ok_or(
            TextureTimeError::NativeAllocationFailed {
                backend: BackendKind::Metal,
                resource: "IOSurface",
                reason: "IOSurfaceCreate returned null",
            },
        )
    }

    pub(super) fn create_mtl_texture_descriptor(
        plan: &AppleMetalTextureDescriptorPlan,
    ) -> Result<Retained<MTLTextureDescriptor>, TextureTimeError> {
        validate_metal_texture_descriptor_plan(plan)?;

        let descriptor = MTLTextureDescriptor::new();
        descriptor.setTextureType(map_mtl_texture_type(plan.texture_type));
        descriptor.setPixelFormat(map_mtl_pixel_format(plan.pixel_format));
        descriptor.setStorageMode(map_mtl_storage_mode(plan.storage_mode));
        descriptor.setUsage(map_mtl_texture_usages(plan.usages));

        let width =
            usize::try_from(plan.width).map_err(|_| TextureTimeError::InvalidDescriptor {
                reason: "Metal texture width does not fit NSUInteger",
            })?;
        let height =
            usize::try_from(plan.height).map_err(|_| TextureTimeError::InvalidDescriptor {
                reason: "Metal texture height does not fit NSUInteger",
            })?;
        let mipmap_level_count = usize::try_from(plan.mipmap_level_count).map_err(|_| {
            TextureTimeError::InvalidDescriptor {
                reason: "Metal mipmap level count does not fit NSUInteger",
            }
        })?;
        let sample_count = usize::try_from(plan.sample_count).map_err(|_| {
            TextureTimeError::InvalidDescriptor {
                reason: "Metal sample count does not fit NSUInteger",
            }
        })?;
        let array_length = usize::try_from(plan.array_length).map_err(|_| {
            TextureTimeError::InvalidDescriptor {
                reason: "Metal array length does not fit NSUInteger",
            }
        })?;

        // SAFETY: The owned plan was validated immediately above. It describes
        // a non-zero D2 texture with one mip level, sample_count = 1, and one
        // array layer. These values match the IOSurface descriptor that will be
        // passed to newTextureWithDescriptor:iosurface:plane:.
        unsafe {
            descriptor.setWidth(width);
            descriptor.setHeight(height);
            descriptor.setMipmapLevelCount(mipmap_level_count);
            descriptor.setSampleCount(sample_count);
            descriptor.setArrayLength(array_length);
        }

        Ok(descriptor)
    }

    pub(super) fn create_iosurface_backed_metal_texture(
        device: &ProtocolObject<dyn MTLDevice>,
        descriptor: &MTLTextureDescriptor,
        iosurface: &IOSurfaceRef,
        plane: usize,
    ) -> Result<RetainedMetalTexture, TextureTimeError> {
        device
            .newTextureWithDescriptor_iosurface_plane(descriptor, iosurface, plane)
            .ok_or(TextureTimeError::NativeWrapFailed {
                backend: BackendKind::Metal,
                resource: "MTLTexture",
                reason: "newTextureWithDescriptor:iosurface:plane: returned nil",
            })
    }

    pub(super) fn initialize_metal_texture_with_render_pass_clear(
        device: &ProtocolObject<dyn MTLDevice>,
        texture: &ProtocolObject<dyn MTLTexture>,
        clear_color: ClearColor,
    ) -> Result<(), TextureTimeError> {
        let queue =
            device
                .newCommandQueue()
                .ok_or(TextureTimeError::NativeInitializationFailed {
                    backend: BackendKind::Metal,
                    resource: "MTLCommandQueue",
                    reason: "newCommandQueue returned nil",
                })?;
        let command_buffer =
            queue
                .commandBuffer()
                .ok_or(TextureTimeError::NativeInitializationFailed {
                    backend: BackendKind::Metal,
                    resource: "MTLCommandBuffer",
                    reason: "commandBuffer returned nil",
                })?;

        let render_pass = MTLRenderPassDescriptor::new();
        let color_attachments = render_pass.colorAttachments();
        // SAFETY: Metal render pass descriptors always expose color attachment
        // slot 0. The descriptor is retained for the duration of command
        // encoding, and the texture is the retained IOSurface-backed
        // MTLTexture owned by AppleMetalTextureAllocation.
        let color_attachment = unsafe { color_attachments.objectAtIndexedSubscript(0) };
        color_attachment.setTexture(Some(texture));
        color_attachment.setLevel(0);
        color_attachment.setSlice(0);
        color_attachment.setDepthPlane(0);
        color_attachment.setLoadAction(MTLLoadAction::Clear);
        color_attachment.setStoreAction(MTLStoreAction::Store);
        color_attachment.setClearColor(MTLClearColor {
            red: clear_color.r,
            green: clear_color.g,
            blue: clear_color.b,
            alpha: clear_color.a,
        });

        let encoder = command_buffer
            .renderCommandEncoderWithDescriptor(&render_pass)
            .ok_or(TextureTimeError::NativeInitializationFailed {
                backend: BackendKind::Metal,
                resource: "MTLRenderCommandEncoder",
                reason: "renderCommandEncoderWithDescriptor returned nil",
            })?;
        encoder.endEncoding();

        command_buffer.commit();
        command_buffer.waitUntilCompleted();

        if command_buffer.status() != MTLCommandBufferStatus::Completed {
            return Err(TextureTimeError::NativeInitializationFailed {
                backend: BackendKind::Metal,
                resource: "MTLTexture",
                reason: "command buffer did not complete successfully",
            });
        }

        Ok(())
    }

    pub(super) fn device_identity(
        device: &ProtocolObject<dyn MTLDevice>,
    ) -> AppleMetalDeviceIdentity {
        AppleMetalDeviceIdentity(device as *const _ as *const () as usize)
    }

    fn map_mtl_pixel_format(format: AppleMetalPixelFormat) -> MTLPixelFormat {
        match format {
            AppleMetalPixelFormat::Rgba8Unorm => MTLPixelFormat::RGBA8Unorm,
            AppleMetalPixelFormat::Bgra8Unorm => MTLPixelFormat::BGRA8Unorm,
        }
    }

    fn map_mtl_storage_mode(storage_mode: AppleMetalStorageMode) -> MTLStorageMode {
        match storage_mode {
            AppleMetalStorageMode::Shared => MTLStorageMode::Shared,
            AppleMetalStorageMode::Private => MTLStorageMode::Private,
        }
    }

    fn map_mtl_texture_usages(usages: AppleMetalTextureUsages) -> MTLTextureUsage {
        let mut mapped = MTLTextureUsage::Unknown;

        if usages.shader_read {
            mapped |= MTLTextureUsage::ShaderRead;
        }

        if usages.render_target {
            mapped |= MTLTextureUsage::RenderTarget;
        }

        mapped
    }

    pub(super) fn map_mtl_texture_type(texture_type: AppleMetalTextureType) -> MTLTextureType {
        match texture_type {
            AppleMetalTextureType::D2 => MTLTextureType::Type2D,
        }
    }
}

/// Planned Apple Metal pixel format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalPixelFormat {
    Rgba8Unorm,
    Bgra8Unorm,
}

/// Planned Apple Metal texture storage mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalStorageMode {
    Shared,
    #[expect(dead_code, reason = "reserved for future Apple descriptor planning")]
    Private,
}

/// Planned Apple Metal texture usages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AppleMetalTextureUsages {
    pub(crate) shader_read: bool,
    pub(crate) render_target: bool,
}

impl AppleMetalTextureUsages {
    const fn for_phase_11_initialization() -> Self {
        Self {
            shader_read: true,
            render_target: true,
        }
    }
}

/// Planned Apple Metal texture type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalTextureType {
    D2,
}

/// Planned IOSurface pixel format code.
///
/// This is a planning artifact. It is converted to an Apple OSType/FourCC only
/// inside Apple-target allocation code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleIoSurfacePixelFormatCode {
    Rgba8,
    Bgra8,
}

impl AppleIoSurfacePixelFormatCode {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    const fn as_ostype(self) -> u32 {
        // IOSurface stores pixel formats as OSType/FourCC values. Spell the
        // codes as ASCII bytes instead of unchecked decimal constants.
        match self {
            Self::Rgba8 => u32::from_be_bytes([b'R', b'G', b'B', b'A']),
            Self::Bgra8 => u32::from_be_bytes([b'B', b'G', b'R', b'A']),
        }
    }
}

/// Pure plan for IOSurface creation properties.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppleIoSurfacePropertiesPlan {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) bytes_per_element: usize,
    pub(crate) bytes_per_row: usize,
    pub(crate) pixel_format: AppleIoSurfacePixelFormatCode,
}

/// Pure descriptor for a future IOSurface-backed Metal texture.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleMetalIoSurfaceDescriptor {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: AppleMetalPixelFormat,
    pub(crate) storage_mode: AppleMetalStorageMode,
    pub(crate) usages: AppleMetalTextureUsages,
    pub(crate) plane: usize,
}

/// Pure plan for a future IOSurface-backed Metal texture descriptor.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleMetalTextureDescriptorPlan {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixel_format: AppleMetalPixelFormat,
    pub(crate) storage_mode: AppleMetalStorageMode,
    pub(crate) usages: AppleMetalTextureUsages,
    pub(crate) texture_type: AppleMetalTextureType,
    pub(crate) mipmap_level_count: u32,
    pub(crate) sample_count: u32,
    pub(crate) array_length: u32,
}

/// Whole-texture sampled view plan for the private wgpu wrapper.
///
/// This is a planning artifact. It does not own a wgpu::TextureView.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct Wgpu29TextureViewDescriptorPlan {
    pub(crate) format: wgpu::TextureFormat,
    pub(crate) dimension: wgpu::TextureViewDimension,
    pub(crate) base_mip_level: u32,
    pub(crate) mip_level_count: Option<u32>,
    pub(crate) base_array_layer: u32,
    pub(crate) array_layer_count: Option<u32>,
}

impl Wgpu29TextureViewDescriptorPlan {
    #[allow(dead_code)]
    pub(crate) fn as_wgpu_descriptor<'a>(
        &self,
        label: Option<&'a str>,
    ) -> wgpu::TextureViewDescriptor<'a> {
        wgpu::TextureViewDescriptor {
            label,
            format: Some(self.format),
            dimension: Some(self.dimension),
            usage: None,
            aspect: wgpu::TextureAspect::All,
            base_mip_level: self.base_mip_level,
            mip_level_count: self.mip_level_count,
            base_array_layer: self.base_array_layer,
            array_layer_count: self.array_layer_count,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct AppleMetalInitializationConfig {
    pub(crate) strategy: InitializationStrategy,
    pub(crate) clear_color: ClearColor,
}

impl Default for AppleMetalInitializationConfig {
    fn default() -> Self {
        Self {
            strategy: InitializationStrategy::MetalRenderPassClear,
            clear_color: ClearColor::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AppleMetalDeviceIdentity(usize);

impl AppleMetalDeviceIdentity {
    #[cfg(all(test, not(any(target_os = "macos", target_os = "ios"))))]
    const fn for_test(value: usize) -> Self {
        Self(value)
    }
}

/// Future Apple construction steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum AppleMetalConstructionStep {
    AllocateIoSurface,
    CreateMetalTextureFromIoSurface,
    ValidateWgpuWrappingPreflight,
    InitializeGpuResourceContents,
    CreateHalMetalTexture,
    WrapWithWgpuTexture,
    CreateGlWriteTarget,
    EstablishSynchronization,
}

/// Recipe for a future Apple Metal / IOSurface construction path.
///
/// This is a planning artifact. It does not own IOSurface, MTLTexture, or wgpu
/// resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AppleMetalConstructionRecipe {
    pub(crate) descriptor: AppleMetalIoSurfaceDescriptor,
    pub(crate) steps: Vec<AppleMetalConstructionStep>,
    pub(crate) owns_resources: bool,
    pub(crate) supports_cpu_fallback: bool,
}

/// Backend-private owner for a texturetime-owned IOSurface allocation.
///
/// This is not a public resource handle. It does not expose IOSurface raw
/// handles, Metal textures, GL targets, or wgpu resources.
#[allow(dead_code)]
pub(crate) struct AppleIoSurfaceAllocation {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    surface: apple::RetainedIoSurface,
    descriptor: AppleMetalIoSurfaceDescriptor,
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
}

impl fmt::Debug for AppleIoSurfaceAllocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleIoSurfaceAllocation")
            .field("descriptor", &self.descriptor)
            .field("lifecycle", &self.lifecycle)
            .field("ownership", &self.ownership)
            .finish_non_exhaustive()
    }
}

/// Backend-private owner for an IOSurface-backed Metal texture.
///
/// This is not a public resource handle. It does not expose IOSurface raw
/// handles, Metal texture objects, GL targets, or wgpu resources.
#[allow(dead_code)]
pub(crate) struct AppleMetalTextureAllocation {
    // Drop order is declaration order, so the Metal texture is released before
    // the IOSurface owner below it.
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    texture: apple::RetainedMetalTexture,
    iosurface: AppleIoSurfaceAllocation,
    descriptor: AppleMetalIoSurfaceDescriptor,
    texture_descriptor: AppleMetalTextureDescriptorPlan,
    device_identity: AppleMetalDeviceIdentity,
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
}

impl fmt::Debug for AppleMetalTextureAllocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleMetalTextureAllocation")
            .field("descriptor", &self.descriptor)
            .field("texture_descriptor", &self.texture_descriptor)
            .field("iosurface_lifecycle", &self.iosurface.lifecycle)
            .field("lifecycle", &self.lifecycle)
            .field("ownership", &self.ownership)
            .field("initialization", &self.initialization)
            .finish_non_exhaustive()
    }
}

/// Backend-private owner for a wgpu wrapper around an IOSurface-backed Metal
/// texture.
///
/// This is not a public resource handle. It does not expose wgpu textures,
/// IOSurface raw handles, Metal texture objects, or GL targets.
#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) struct AppleWgpuTextureAllocation {
    // Drop order is declaration order, so the wgpu wrapper is dropped before
    // the Metal/IOSurface allocation it refers to.
    texture: wgpu::Texture,
    metal: AppleMetalTextureAllocation,
    descriptor: crate::Wgpu29TextureDescriptorPlan,
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl fmt::Debug for AppleWgpuTextureAllocation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppleWgpuTextureAllocation")
            .field("descriptor", &self.descriptor)
            .field("metal_lifecycle", &self.metal.lifecycle)
            .field("lifecycle", &self.lifecycle)
            .field("ownership", &self.ownership)
            .field("initialization", &self.initialization)
            .finish_non_exhaustive()
    }
}

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AppleWgpuWrapState {
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
}

/// Backend-private inspection snapshot for planning Apple GL write target
/// creation.
///
/// This contains no IOSurface, Metal, GL, or wgpu handles.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppleWgpuTextureInspection {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) format: TextureTimeFormat,
    pub(crate) lifecycle: ResourceLifecycle,
    pub(crate) ownership: ResourceOwnership,
    pub(crate) initialization: ResourceInitialization,
}

impl AppleWgpuTextureInspection {
    #[allow(dead_code)]
    pub(crate) const fn new(
        width: u32,
        height: u32,
        format: TextureTimeFormat,
        lifecycle: ResourceLifecycle,
        ownership: ResourceOwnership,
        initialization: ResourceInitialization,
    ) -> Self {
        Self {
            width,
            height,
            format,
            lifecycle,
            ownership,
            initialization,
        }
    }
}

/// Backend-private inspection snapshot for wgpu read lease creation.
///
/// This contains no IOSurface, Metal, GL, wgpu texture, or texture view handles.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AppleWgpuReadTextureInspection {
    pub(crate) lifecycle: ResourceLifecycle,
    pub(crate) ownership: ResourceOwnership,
    pub(crate) initialization: ResourceInitialization,
    pub(crate) descriptor_matches: bool,
    pub(crate) texture_usage_allows_binding: bool,
}

impl AppleWgpuReadTextureInspection {
    #[allow(dead_code)]
    pub(crate) const fn new(
        lifecycle: ResourceLifecycle,
        ownership: ResourceOwnership,
        initialization: ResourceInitialization,
        descriptor_matches: bool,
        texture_usage_allows_binding: bool,
    ) -> Self {
        Self {
            lifecycle,
            ownership,
            initialization,
            descriptor_matches,
            texture_usage_allows_binding,
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
impl AppleWgpuTextureAllocation {
    pub(crate) fn gl_write_target_inspection(&self) -> AppleWgpuTextureInspection {
        AppleWgpuTextureInspection {
            width: self.descriptor.size.width,
            height: self.descriptor.size.height,
            format: map_apple_pixel_format_to_texturetime(self.metal.descriptor.pixel_format),
            lifecycle: self.lifecycle,
            ownership: self.ownership,
            initialization: self.initialization,
        }
    }

    pub(crate) fn read_texture_inspection(&self) -> AppleWgpuReadTextureInspection {
        AppleWgpuReadTextureInspection {
            lifecycle: self.lifecycle,
            ownership: self.ownership,
            initialization: self.initialization,
            descriptor_matches: plan_private_sampled_texture_view_descriptor(&self.descriptor)
                .is_ok(),
            texture_usage_allows_binding: texture_usage_allows_binding(&self.descriptor),
        }
    }
}

#[cfg(target_os = "macos")]
impl AppleWgpuTextureAllocation {
    pub(crate) fn iosurface_for_cgl_binding(&self) -> &objc2_io_surface::IOSurfaceRef {
        self.metal.iosurface.surface.as_ref()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MetalDriver {
    _planned: PlannedMetalIoSurface,
}

pub(crate) const fn driver() -> MetalDriver {
    MetalDriver {
        _planned: PlannedMetalIoSurface,
    }
}

fn platform_is_planned(platform: PlatformKind) -> bool {
    matches!(platform, PlatformKind::MacOS | PlatformKind::IOS)
}

pub(crate) fn map_apple_pixel_format(format: TextureTimeFormat) -> AppleMetalPixelFormat {
    match format {
        TextureTimeFormat::Rgba8Unorm => AppleMetalPixelFormat::Rgba8Unorm,
        TextureTimeFormat::Bgra8Unorm => AppleMetalPixelFormat::Bgra8Unorm,
    }
}

pub(crate) fn map_iosurface_pixel_format_code(
    pixel_format: AppleMetalPixelFormat,
) -> AppleIoSurfacePixelFormatCode {
    match pixel_format {
        AppleMetalPixelFormat::Rgba8Unorm => AppleIoSurfacePixelFormatCode::Rgba8,
        AppleMetalPixelFormat::Bgra8Unorm => AppleIoSurfacePixelFormatCode::Bgra8,
    }
}

pub(crate) fn plan_apple_iosurface_descriptor(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleMetalIoSurfaceDescriptor, TextureTimeError> {
    if plan.interop.backend != BackendKind::Metal {
        return Err(TextureTimeError::BackendMismatch {
            expected: BackendKind::Metal,
            actual: plan.interop.backend,
        });
    }

    if plan.interop.path != InteropPath::MetalIoSurface {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: "Apple IOSurface descriptor planning requires MetalIoSurface",
        });
    }

    if !platform_is_planned(plan.interop.platform) {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: UNSUPPORTED_PLATFORM_REASON,
        });
    }

    if plan.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning requires texturetime-owned resources",
        });
    }

    if plan.lifecycle != ResourceLifecycle::Planned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning starts from Planned lifecycle",
        });
    }

    if plan.texture.dimension != wgpu::TextureDimension::D2 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires D2 textures",
        });
    }

    if plan.texture.mip_level_count != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires one mip level",
        });
    }

    if plan.texture.sample_count != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires sample_count = 1",
        });
    }

    if plan.texture.size.depth_or_array_layers != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires one array layer",
        });
    }

    if plan.synchronization != plan_synchronization(InteropPath::MetalIoSurface) {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning requires Metal synchronization plan",
        });
    }

    if plan.synchronization.supports_cpu_fallback {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface planning must not enable CPU fallback",
        });
    }

    Ok(AppleMetalIoSurfaceDescriptor {
        width: plan.texture.size.width,
        height: plan.texture.size.height,
        pixel_format: map_apple_pixel_format(plan.descriptor.format),
        storage_mode: AppleMetalStorageMode::Shared,
        usages: AppleMetalTextureUsages::for_phase_11_initialization(),
        plane: 0,
    })
}

fn validate_apple_iosurface_descriptor(
    desc: &AppleMetalIoSurfaceDescriptor,
) -> Result<(), TextureTimeError> {
    if desc.width == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "IOSurface width must be greater than zero",
        });
    }

    if desc.height == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "IOSurface height must be greater than zero",
        });
    }

    if desc.plane != 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 8 IOSurface allocation requires plane 0",
        });
    }

    if desc.storage_mode != AppleMetalStorageMode::Shared {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 8 IOSurface allocation requires shared storage",
        });
    }

    if !desc.usages.shader_read {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Apple IOSurface planning requires shader-read Metal usage",
        });
    }

    if !desc.usages.render_target {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 11 Metal initialization requires render-target Metal usage",
        });
    }

    Ok(())
}

pub(crate) fn plan_iosurface_properties(
    desc: &AppleMetalIoSurfaceDescriptor,
) -> Result<AppleIoSurfacePropertiesPlan, TextureTimeError> {
    validate_apple_iosurface_descriptor(desc)?;

    let width = usize::try_from(desc.width).map_err(|_| TextureTimeError::InvalidDescriptor {
        reason: "IOSurface width does not fit usize",
    })?;
    let bytes_per_row = width
        .checked_mul(4)
        .ok_or(TextureTimeError::InvalidDescriptor {
            reason: "IOSurface bytes_per_row overflow",
        })?;

    Ok(AppleIoSurfacePropertiesPlan {
        width: desc.width,
        height: desc.height,
        bytes_per_element: 4,
        bytes_per_row,
        pixel_format: map_iosurface_pixel_format_code(desc.pixel_format),
    })
}

pub(crate) fn plan_metal_texture_descriptor(
    desc: &AppleMetalIoSurfaceDescriptor,
) -> Result<AppleMetalTextureDescriptorPlan, TextureTimeError> {
    validate_apple_iosurface_descriptor(desc)?;

    let plan = AppleMetalTextureDescriptorPlan {
        width: desc.width,
        height: desc.height,
        pixel_format: desc.pixel_format,
        storage_mode: desc.storage_mode,
        usages: desc.usages,
        texture_type: AppleMetalTextureType::D2,
        mipmap_level_count: 1,
        sample_count: 1,
        array_length: 1,
    };

    validate_metal_texture_descriptor_plan(&plan)?;

    Ok(plan)
}

fn validate_metal_texture_descriptor_plan(
    plan: &AppleMetalTextureDescriptorPlan,
) -> Result<(), TextureTimeError> {
    if plan.width == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Metal texture width must be greater than zero",
        });
    }

    if plan.height == 0 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Metal texture height must be greater than zero",
        });
    }

    if plan.texture_type != AppleMetalTextureType::D2 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 9 Metal texture planning requires D2 textures",
        });
    }

    if plan.mipmap_level_count != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 9 Metal texture planning requires one mip level",
        });
    }

    if plan.sample_count != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 9 Metal texture planning requires sample_count = 1",
        });
    }

    if plan.array_length != 1 {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 9 Metal texture planning requires array_length = 1",
        });
    }

    if !plan.usages.shader_read {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Metal texture planning requires shader-read usage",
        });
    }

    if !plan.usages.render_target {
        return Err(TextureTimeError::InvalidDescriptor {
            reason: "Phase 11 Metal render pass clear requires render-target usage",
        });
    }

    Ok(())
}

#[allow(dead_code)]
pub(crate) fn texture_usage_allows_binding(
    descriptor: &crate::Wgpu29TextureDescriptorPlan,
) -> bool {
    descriptor
        .usage
        .contains(wgpu::TextureUsages::TEXTURE_BINDING)
}

#[allow(dead_code)]
pub(crate) fn plan_private_sampled_texture_view_descriptor(
    descriptor: &crate::Wgpu29TextureDescriptorPlan,
) -> Result<Wgpu29TextureViewDescriptorPlan, TextureTimeError> {
    if descriptor.dimension != wgpu::TextureDimension::D2 {
        return Err(TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "private wgpu read view requires a D2 texture",
        });
    }

    if descriptor.size.depth_or_array_layers != 1 {
        return Err(TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "private wgpu read view requires one array layer",
        });
    }

    if descriptor.mip_level_count != 1 {
        return Err(TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "private wgpu read view requires one mip level",
        });
    }

    if descriptor.sample_count != 1 {
        return Err(TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "private wgpu read view requires sample_count = 1",
        });
    }

    if !texture_usage_allows_binding(descriptor) {
        return Err(TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "private wgpu read view requires TEXTURE_BINDING usage",
        });
    }

    if descriptor.usage != wgpu::TextureUsages::TEXTURE_BINDING {
        return Err(TextureTimeError::WgpuTextureViewCreationFailed {
            backend: BackendKind::Metal,
            reason: "Phase 17 private wgpu read view requires TEXTURE_BINDING-only usage",
        });
    }

    Ok(Wgpu29TextureViewDescriptorPlan {
        format: descriptor.format,
        dimension: wgpu::TextureViewDimension::D2,
        base_mip_level: 0,
        mip_level_count: Some(1),
        base_array_layer: 0,
        array_layer_count: Some(1),
    })
}

#[allow(dead_code)]
pub(crate) fn validate_private_sampled_texture_view_state(
    lifecycle: ResourceLifecycle,
    ownership: ResourceOwnership,
    initialization: ResourceInitialization,
    descriptor: &crate::Wgpu29TextureDescriptorPlan,
) -> Result<(), TextureTimeError> {
    if lifecycle != ResourceLifecycle::WrappedForWgpu {
        return Err(TextureTimeError::InvalidWgpuReadLeaseState {
            backend: BackendKind::Metal,
            lifecycle,
            initialization,
            sync_state: texturetime_core::CrossApiSyncState::Clean,
        });
    }

    if ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::WgpuReadLeaseUnavailable {
            backend: BackendKind::Metal,
            reason: "private wgpu read lease requires texturetime-owned resources",
        });
    }

    if initialization != ResourceInitialization::Initialized {
        return Err(TextureTimeError::InvalidWgpuReadLeaseState {
            backend: BackendKind::Metal,
            lifecycle,
            initialization,
            sync_state: texturetime_core::CrossApiSyncState::Clean,
        });
    }

    let _view = plan_private_sampled_texture_view_descriptor(descriptor)?;

    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) fn create_private_sampled_texture_view(
    allocation: &AppleWgpuTextureAllocation,
) -> Result<wgpu::TextureView, TextureTimeError> {
    validate_private_sampled_texture_view_state(
        allocation.lifecycle,
        allocation.ownership,
        allocation.initialization,
        &allocation.descriptor,
    )?;
    let view_plan = plan_private_sampled_texture_view_descriptor(&allocation.descriptor)?;
    let descriptor = view_plan.as_wgpu_descriptor(None);

    Ok(allocation.texture.create_view(&descriptor))
}

fn verify_iosurface_allocation_for_metal(
    allocation: &AppleIoSurfaceAllocation,
) -> Result<(), TextureTimeError> {
    if allocation.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Metal texture creation requires texturetime-owned IOSurface allocation",
        });
    }

    if allocation.lifecycle != ResourceLifecycle::AllocatedNative {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Metal texture creation requires AllocatedNative IOSurface lifecycle",
        });
    }

    Ok(())
}

#[allow(dead_code)]
pub(crate) const fn lifecycle_after_metal_texture_wrap() -> ResourceLifecycle {
    ResourceLifecycle::WrappedForMetal
}

#[allow(dead_code)]
fn map_apple_pixel_format_to_wgpu(format: AppleMetalPixelFormat) -> wgpu::TextureFormat {
    match format {
        AppleMetalPixelFormat::Rgba8Unorm => wgpu::TextureFormat::Rgba8Unorm,
        AppleMetalPixelFormat::Bgra8Unorm => wgpu::TextureFormat::Bgra8Unorm,
    }
}

#[allow(dead_code)]
fn map_apple_pixel_format_to_texturetime(format: AppleMetalPixelFormat) -> TextureTimeFormat {
    match format {
        AppleMetalPixelFormat::Rgba8Unorm => TextureTimeFormat::Rgba8Unorm,
        AppleMetalPixelFormat::Bgra8Unorm => TextureTimeFormat::Bgra8Unorm,
    }
}

#[allow(dead_code)]
pub(crate) fn validate_apple_wgpu_descriptor_consistency(
    allocation: &AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
) -> Result<(), TextureTimeError> {
    if plan.interop.backend != BackendKind::Metal {
        return Err(TextureTimeError::BackendMismatch {
            expected: BackendKind::Metal,
            actual: plan.interop.backend,
        });
    }

    if plan.interop.path != InteropPath::MetalIoSurface {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: "Apple wgpu wrap preflight requires MetalIoSurface",
        });
    }

    if allocation.lifecycle != ResourceLifecycle::WrappedForMetal {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple Metal allocation must be WrappedForMetal before wgpu preflight",
        });
    }

    if allocation.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrap preflight requires texturetime-owned resources",
        });
    }

    if plan.texture.size.width != allocation.texture_descriptor.width {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu width does not match Metal texture descriptor",
        });
    }

    if plan.texture.size.height != allocation.texture_descriptor.height {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu height does not match Metal texture descriptor",
        });
    }

    if plan.texture.size.depth_or_array_layers != 1 {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu depth_or_array_layers must be 1",
        });
    }

    if plan.texture.mip_level_count != allocation.texture_descriptor.mipmap_level_count {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu mip level count does not match Metal texture descriptor",
        });
    }

    if plan.texture.sample_count != allocation.texture_descriptor.sample_count {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu sample count does not match Metal texture descriptor",
        });
    }

    if plan.texture.dimension != wgpu::TextureDimension::D2 {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu texture dimension must be D2",
        });
    }

    if plan.texture.format
        != map_apple_pixel_format_to_wgpu(allocation.texture_descriptor.pixel_format)
    {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu format does not match Metal texture descriptor",
        });
    }

    if !plan
        .texture
        .usage
        .contains(wgpu::TextureUsages::TEXTURE_BINDING)
    {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "wgpu usage must include TEXTURE_BINDING",
        });
    }

    if plan.texture.usage != wgpu::TextureUsages::TEXTURE_BINDING {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "Phase 12 wgpu usage must remain TEXTURE_BINDING only",
        });
    }

    Ok(())
}

fn validate_stored_metal_texture_descriptor_consistency(
    allocation: &AppleMetalTextureAllocation,
) -> Result<(), TextureTimeError> {
    if allocation.descriptor.width != allocation.texture_descriptor.width {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "stored IOSurface width does not match Metal texture descriptor",
        });
    }

    if allocation.descriptor.height != allocation.texture_descriptor.height {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "stored IOSurface height does not match Metal texture descriptor",
        });
    }

    if allocation.descriptor.pixel_format != allocation.texture_descriptor.pixel_format {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "stored IOSurface format does not match Metal texture descriptor",
        });
    }

    if allocation.descriptor.storage_mode != allocation.texture_descriptor.storage_mode {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "stored IOSurface storage mode does not match Metal texture descriptor",
        });
    }

    if allocation.descriptor.usages != allocation.texture_descriptor.usages {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "stored IOSurface usages do not match Metal texture descriptor",
        });
    }

    if allocation.descriptor.plane != 0 {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "stored IOSurface plane must be 0",
        });
    }

    Ok(())
}

fn validate_apple_metal_initialization_request(
    allocation: &AppleMetalTextureAllocation,
    config: AppleMetalInitializationConfig,
) -> Result<(), TextureTimeError> {
    if config.strategy != InitializationStrategy::MetalRenderPassClear {
        return Err(TextureTimeError::InvalidInitialization {
            backend: BackendKind::Metal,
            reason: "Phase 11 only implements MetalRenderPassClear initialization",
        });
    }

    config.clear_color.validate(BackendKind::Metal)?;

    if allocation.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::InvalidInitialization {
            backend: BackendKind::Metal,
            reason: "Apple Metal initialization requires texturetime-owned resources",
        });
    }

    if allocation.lifecycle != ResourceLifecycle::WrappedForMetal {
        return Err(TextureTimeError::InvalidInitialization {
            backend: BackendKind::Metal,
            reason: "Apple Metal initialization requires WrappedForMetal lifecycle",
        });
    }

    if allocation.initialization != ResourceInitialization::Uninitialized {
        return Err(TextureTimeError::InvalidInitialization {
            backend: BackendKind::Metal,
            reason: "Apple Metal initialization requires Uninitialized state",
        });
    }

    validate_stored_metal_texture_descriptor_consistency(allocation)?;
    validate_metal_texture_descriptor_plan(&allocation.texture_descriptor)?;

    if !allocation.texture_descriptor.usages.render_target {
        return Err(TextureTimeError::InvalidInitialization {
            backend: BackendKind::Metal,
            reason: "Metal render pass clear requires render-target usage",
        });
    }

    Ok(())
}

#[allow(dead_code)]
fn record_apple_metal_initialization_complete(allocation: &mut AppleMetalTextureAllocation) {
    allocation.initialization = ResourceInitialization::Initialized;
}

#[allow(dead_code)]
fn validate_apple_wgpu_wrapping_preconditions(
    allocation: &AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
) -> Result<(), TextureTimeError> {
    if allocation.ownership != ResourceOwnership::TextureTimeOwned {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping requires texturetime-owned resources",
        });
    }

    if allocation.lifecycle != ResourceLifecycle::WrappedForMetal {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping requires WrappedForMetal lifecycle",
        });
    }

    if allocation.initialization != ResourceInitialization::Initialized {
        return Err(TextureTimeError::UninitializedResource {
            backend: BackendKind::Metal,
            resource: "MTLTexture",
        });
    }

    if plan.interop.backend != BackendKind::Metal {
        return Err(TextureTimeError::BackendMismatch {
            expected: BackendKind::Metal,
            actual: plan.interop.backend,
        });
    }

    if plan.interop.path != InteropPath::MetalIoSurface {
        return Err(TextureTimeError::InteropPlanUnavailable {
            backend: plan.interop.backend,
            platform: plan.interop.platform,
            reason: "Apple wgpu wrapping requires MetalIoSurface",
        });
    }

    validate_apple_wgpu_descriptor_consistency(allocation, plan)?;

    let expected_synchronization = plan_synchronization(InteropPath::MetalIoSurface);
    if plan.synchronization != expected_synchronization {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping requires Metal synchronization plan",
        });
    }

    if plan.synchronization.supports_cpu_fallback {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping must not enable CPU fallback",
        });
    }

    Ok(())
}

#[allow(dead_code)]
fn validate_apple_wgpu_wrap_readiness_report(
    report: &WgpuWrapReadinessReport,
) -> Result<(), TextureTimeError> {
    if report.supports_cpu_fallback {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping must not enable CPU fallback",
        });
    }

    if !report.descriptor_matches {
        return Err(TextureTimeError::DescriptorMismatch {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping readiness requires descriptor consistency",
        });
    }

    if !report.device_identity_confirmed {
        return Err(TextureTimeError::DeviceIdentityUnconfirmed {
            backend: BackendKind::Metal,
        });
    }

    if !report.synchronization_planned {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping readiness requires planned synchronization",
        });
    }

    if report.initialization != ResourceInitialization::Initialized {
        return Err(TextureTimeError::UninitializedResource {
            backend: BackendKind::Metal,
            resource: "MTLTexture",
        });
    }

    if report.lifecycle != ResourceLifecycle::WrappedForMetal {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping readiness requires WrappedForMetal lifecycle",
        });
    }

    if report.readiness != WgpuWrapReadiness::Ready {
        return Err(TextureTimeError::WgpuWrapPreflightFailed {
            backend: BackendKind::Metal,
            reason: "Apple wgpu wrapping requires Ready preflight",
        });
    }

    Ok(())
}

#[allow(dead_code)]
fn apple_wgpu_wrap_success_state() -> AppleWgpuWrapState {
    AppleWgpuWrapState {
        lifecycle: ResourceLifecycle::WrappedForWgpu,
        ownership: ResourceOwnership::TextureTimeOwned,
        initialization: ResourceInitialization::Initialized,
    }
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn preflight_apple_wgpu_wrapping(
    adapter: &crate::Wgpu29Adapter<'_>,
    allocation: &AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
) -> Result<WgpuWrapReadinessReport, TextureTimeError> {
    validate_apple_wgpu_wrapping_preconditions(allocation, plan)?;
    let report = evaluate_apple_wgpu_wrap_readiness(adapter, allocation, plan);
    validate_apple_wgpu_wrap_readiness_report(&report)?;

    Ok(report)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn create_hal_metal_texture_from_allocation(
    allocation: &AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
) -> Result<wgpu_hal::metal::Texture, TextureTimeError> {
    validate_apple_wgpu_wrapping_preconditions(allocation, plan)?;

    let copy_size =
        wgpu_hal::CopyExtent::map_extent_to_copy_size(&plan.texture.size, plan.texture.dimension);

    // SAFETY: The retained MTLTexture is cloned from the crate-private
    // AppleMetalTextureAllocation, which already validated descriptor
    // consistency against `plan`. The metadata passed to wgpu-hal comes from
    // that same plan: D2, one layer, one mip level, matching format, and copy
    // extent. The cloned retained object remains private to the HAL texture.
    let texture = unsafe {
        wgpu_hal::metal::Device::texture_from_raw(
            allocation.texture.clone(),
            plan.texture.format,
            apple::map_mtl_texture_type(allocation.texture_descriptor.texture_type),
            plan.texture.size.depth_or_array_layers,
            plan.texture.mip_level_count,
            copy_size,
        )
    };

    Ok(texture)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) fn wrap_initialized_apple_metal_texture_with_wgpu(
    adapter: &crate::Wgpu29Adapter<'_>,
    allocation: AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleWgpuTextureAllocation, TextureTimeError> {
    let _readiness = preflight_apple_wgpu_wrapping(adapter, &allocation, plan)?;
    let hal_texture = create_hal_metal_texture_from_allocation(&allocation, plan)?;
    let descriptor = plan
        .texture
        .as_wgpu_descriptor(plan.descriptor.label.as_deref());

    // SAFETY:
    // - The Metal texture was created from the texturetime-owned IOSurface.
    // - The Metal texture was created from the same internal Metal device as
    //   `adapter.device`.
    // - Descriptor consistency was validated against the wgpu
    //   TextureDescriptor.
    // - The texture contents were initialized by Phase 11 Metal render pass
    //   clear.
    // - The IOSurface and MTLTexture are retained by
    //   AppleMetalTextureAllocation.
    // - AppleMetalTextureAllocation is stored inside AppleWgpuTextureAllocation
    //   and outlives the wgpu::Texture wrapper.
    // - CPU fallback is not used.
    let texture = unsafe {
        adapter
            .device()
            .create_texture_from_hal::<wgpu::hal::api::Metal>(hal_texture, &descriptor)
    };
    let state = apple_wgpu_wrap_success_state();

    Ok(AppleWgpuTextureAllocation {
        texture,
        metal: allocation,
        descriptor: plan.texture.clone(),
        lifecycle: state.lifecycle,
        ownership: state.ownership,
        initialization: state.initialization,
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) fn confirm_apple_metal_device_identity(
    adapter: &crate::Wgpu29Adapter<'_>,
    allocation: &AppleMetalTextureAllocation,
) -> Result<(), TextureTimeError> {
    with_metal_hal_device(adapter, |device| {
        let actual = apple::device_identity(device.raw_device());
        if actual == allocation.device_identity {
            Ok(())
        } else {
            Err(TextureTimeError::DeviceIdentityUnconfirmed {
                backend: BackendKind::Metal,
            })
        }
    })
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[allow(dead_code)]
pub(crate) fn confirm_apple_metal_device_identity(
    _adapter: &crate::Wgpu29Adapter<'_>,
    _allocation: &AppleMetalTextureAllocation,
) -> Result<(), TextureTimeError> {
    Err(TextureTimeError::DeviceIdentityUnconfirmed {
        backend: BackendKind::Metal,
    })
}

#[allow(dead_code)]
pub(crate) fn evaluate_apple_wgpu_wrap_readiness(
    adapter: &crate::Wgpu29Adapter<'_>,
    allocation: &AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
) -> WgpuWrapReadinessReport {
    let device_identity_confirmed =
        confirm_apple_metal_device_identity(adapter, allocation).is_ok();

    evaluate_apple_wgpu_wrap_readiness_from_preflight(allocation, plan, device_identity_confirmed)
}

#[allow(dead_code)]
fn evaluate_apple_wgpu_wrap_readiness_from_preflight(
    allocation: &AppleMetalTextureAllocation,
    plan: &crate::Wgpu29BuildPlan,
    device_identity_confirmed: bool,
) -> WgpuWrapReadinessReport {
    let descriptor_matches = validate_apple_wgpu_descriptor_consistency(allocation, plan).is_ok();
    let synchronization_planned = plan.synchronization
        == plan_synchronization(InteropPath::MetalIoSurface)
        && !plan.synchronization.supports_cpu_fallback;
    let ready = descriptor_matches
        && device_identity_confirmed
        && synchronization_planned
        && allocation.initialization == ResourceInitialization::Initialized
        && allocation.lifecycle == ResourceLifecycle::WrappedForMetal;
    let readiness = if ready {
        WgpuWrapReadiness::Ready
    } else {
        WgpuWrapReadiness::NotReady
    };

    WgpuWrapReadinessReport::new(
        readiness,
        BackendKind::Metal,
        allocation.lifecycle,
        allocation.initialization,
        descriptor_matches,
        device_identity_confirmed,
        synchronization_planned,
    )
}

pub(crate) fn describe_apple_metal_recipe(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleMetalConstructionRecipe, TextureTimeError> {
    let descriptor = plan_apple_iosurface_descriptor(plan)?;

    Ok(AppleMetalConstructionRecipe {
        descriptor,
        steps: vec![
            AppleMetalConstructionStep::AllocateIoSurface,
            AppleMetalConstructionStep::CreateMetalTextureFromIoSurface,
            AppleMetalConstructionStep::ValidateWgpuWrappingPreflight,
            AppleMetalConstructionStep::InitializeGpuResourceContents,
            AppleMetalConstructionStep::CreateHalMetalTexture,
            AppleMetalConstructionStep::WrapWithWgpuTexture,
            AppleMetalConstructionStep::CreateGlWriteTarget,
            AppleMetalConstructionStep::EstablishSynchronization,
        ],
        owns_resources: false,
        supports_cpu_fallback: false,
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) fn allocate_iosurface_for_plan(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleIoSurfaceAllocation, TextureTimeError> {
    let recipe = describe_apple_metal_recipe(plan)?;
    let descriptor = plan_apple_iosurface_descriptor(plan)?;
    if recipe.descriptor != descriptor {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface recipe descriptor changed during allocation planning",
        });
    }

    validate_apple_iosurface_descriptor(&descriptor)?;
    let properties = apple::build_iosurface_properties(&descriptor)?;
    let surface = apple::allocate_iosurface(&properties)?;

    Ok(AppleIoSurfaceAllocation {
        surface,
        descriptor,
        lifecycle: ResourceLifecycle::AllocatedNative,
        ownership: ResourceOwnership::TextureTimeOwned,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[allow(dead_code)]
pub(crate) fn allocate_iosurface_for_plan(
    plan: &crate::Wgpu29BuildPlan,
) -> Result<AppleIoSurfaceAllocation, TextureTimeError> {
    let recipe = describe_apple_metal_recipe(plan)?;
    let descriptor = plan_apple_iosurface_descriptor(plan)?;
    if recipe.descriptor != descriptor {
        return Err(TextureTimeError::UnsafeInvariantViolation {
            invariant: "Apple IOSurface recipe descriptor changed during allocation planning",
        });
    }

    validate_apple_iosurface_descriptor(&descriptor)?;
    let _properties = plan_iosurface_properties(&descriptor)?;

    Err(TextureTimeError::UnsupportedPlatform {
        reason: "IOSurface allocation requires target_os = \"macos\" or target_os = \"ios\"",
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) fn create_metal_texture_for_iosurface(
    adapter: &crate::Wgpu29Adapter<'_>,
    allocation: AppleIoSurfaceAllocation,
) -> Result<AppleMetalTextureAllocation, TextureTimeError> {
    verify_iosurface_allocation_for_metal(&allocation)?;
    let descriptor = allocation.descriptor.clone();
    let texture_descriptor = plan_metal_texture_descriptor(&descriptor)?;
    let metal_descriptor = apple::create_mtl_texture_descriptor(&texture_descriptor)?;

    let (texture, device_identity) = with_metal_hal_device(adapter, |device| {
        let device_identity = apple::device_identity(device.raw_device());
        let texture = apple::create_iosurface_backed_metal_texture(
            device.raw_device(),
            &metal_descriptor,
            &allocation.surface,
            descriptor.plane,
        )?;

        Ok((texture, device_identity))
    })?;

    Ok(AppleMetalTextureAllocation {
        texture,
        iosurface: allocation,
        descriptor,
        texture_descriptor,
        device_identity,
        lifecycle: lifecycle_after_metal_texture_wrap(),
        ownership: ResourceOwnership::TextureTimeOwned,
        initialization: ResourceInitialization::Uninitialized,
    })
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[allow(dead_code)]
pub(crate) fn create_metal_texture_for_iosurface(
    _adapter: &crate::Wgpu29Adapter<'_>,
    allocation: AppleIoSurfaceAllocation,
) -> Result<AppleMetalTextureAllocation, TextureTimeError> {
    verify_iosurface_allocation_for_metal(&allocation)?;
    let _texture_descriptor = plan_metal_texture_descriptor(&allocation.descriptor)?;

    Err(TextureTimeError::UnsupportedPlatform {
        reason: "Metal texture creation requires target_os = \"macos\" or target_os = \"ios\"",
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
#[allow(dead_code)]
pub(crate) fn initialize_apple_metal_texture_with_clear(
    adapter: &crate::Wgpu29Adapter<'_>,
    allocation: &mut AppleMetalTextureAllocation,
    config: AppleMetalInitializationConfig,
) -> Result<(), TextureTimeError> {
    validate_apple_metal_initialization_request(allocation, config)?;
    confirm_apple_metal_device_identity(adapter, allocation)?;

    with_metal_hal_device(adapter, |device| {
        apple::initialize_metal_texture_with_render_pass_clear(
            device.raw_device(),
            allocation.texture.as_ref(),
            config.clear_color,
        )
    })?;

    record_apple_metal_initialization_complete(allocation);

    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "ios")))]
#[allow(dead_code)]
pub(crate) fn initialize_apple_metal_texture_with_clear(
    _adapter: &crate::Wgpu29Adapter<'_>,
    allocation: &mut AppleMetalTextureAllocation,
    config: AppleMetalInitializationConfig,
) -> Result<(), TextureTimeError> {
    validate_apple_metal_initialization_request(allocation, config)?;

    Err(TextureTimeError::UnsupportedPlatform {
        reason: "Metal render pass clear initialization requires target_os = \"macos\" or target_os = \"ios\"",
    })
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn with_metal_hal_device<R>(
    adapter: &crate::Wgpu29Adapter<'_>,
    f: impl FnOnce(&wgpu_hal::metal::Device) -> Result<R, TextureTimeError>,
) -> Result<R, TextureTimeError> {
    if adapter.backend_kind() != BackendKind::Metal {
        return Err(TextureTimeError::BackendMismatch {
            expected: BackendKind::Metal,
            actual: adapter.backend_kind(),
        });
    }

    // SAFETY: The HAL guard is borrowed from the same wgpu::Device carried by
    // this adapter. The guard is used only within this function call to access
    // the matching MTLDevice for IOSurface-backed texture creation, and it is
    // never stored in a struct or lifetime-extended beyond the call.
    let hal = unsafe { adapter.device().as_hal::<wgpu::hal::api::Metal>() }.ok_or(
        TextureTimeError::HalAccessUnavailable {
            backend: BackendKind::Metal,
        },
    )?;

    f(&hal)
}

impl BackendDriver for MetalDriver {
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Metal
    }

    fn interop_path(&self) -> InteropPath {
        InteropPath::MetalIoSurface
    }

    fn validate_build_plan(&self, plan: &crate::Wgpu29BuildPlan) -> Result<(), TextureTimeError> {
        super::validate_common_build_plan(
            self,
            plan,
            platform_is_planned,
            UNSUPPORTED_PLATFORM_REASON,
        )
    }

    fn describe_native_construction(
        &self,
        plan: &crate::Wgpu29BuildPlan,
    ) -> Result<NativeConstructionPlan, TextureTimeError> {
        self.validate_build_plan(plan)?;
        let _recipe = describe_apple_metal_recipe(plan)?;

        Ok(super::native_plan_from_validated(self, plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HalAccessReport, Wgpu29BuildPlan, Wgpu29TextureDescriptorPlan};
    use std::path::Path;
    use texturetime_core::{
        plan_synchronization, AccessState, InteropPlan, SharedTextureDescriptor, TextureTimeUsage,
    };

    fn descriptor(format: TextureTimeFormat) -> SharedTextureDescriptor {
        SharedTextureDescriptor::new(
            64,
            32,
            format,
            TextureTimeUsage::RenderedByGlThenSampledByWgpu,
        )
    }

    fn build_plan(
        backend: BackendKind,
        platform: PlatformKind,
        path: InteropPath,
        format: TextureTimeFormat,
    ) -> Wgpu29BuildPlan {
        Wgpu29BuildPlan {
            descriptor: descriptor(format),
            interop: InteropPlan::new(backend, platform, path, false),
            texture: Wgpu29TextureDescriptorPlan {
                size: wgpu::Extent3d {
                    width: 64,
                    height: 32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: crate::map_texture_format(format),
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
            },
            hal: HalAccessReport {
                backend,
                available: true,
            },
            ownership: ResourceOwnership::TextureTimeOwned,
            lifecycle: ResourceLifecycle::Planned,
            synchronization: plan_synchronization(path),
            access_state: AccessState::Idle,
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn metal_texture_allocation_for_test(plan: &Wgpu29BuildPlan) -> AppleMetalTextureAllocation {
        let descriptor = plan_apple_iosurface_descriptor(plan).unwrap();
        let texture_descriptor = plan_metal_texture_descriptor(&descriptor).unwrap();

        AppleMetalTextureAllocation {
            iosurface: AppleIoSurfaceAllocation {
                descriptor: descriptor.clone(),
                lifecycle: ResourceLifecycle::AllocatedNative,
                ownership: ResourceOwnership::TextureTimeOwned,
            },
            descriptor,
            texture_descriptor,
            device_identity: AppleMetalDeviceIdentity::for_test(1),
            lifecycle: ResourceLifecycle::WrappedForMetal,
            ownership: ResourceOwnership::TextureTimeOwned,
            initialization: ResourceInitialization::Uninitialized,
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn initialized_metal_texture_allocation_for_test(
        plan: &Wgpu29BuildPlan,
    ) -> AppleMetalTextureAllocation {
        let mut allocation = metal_texture_allocation_for_test(plan);
        record_apple_metal_initialization_complete(&mut allocation);
        allocation
    }

    #[test]
    fn platform_filter_matches_metal_target_cfg_plan() {
        assert!(platform_is_planned(PlatformKind::MacOS));
        assert!(platform_is_planned(PlatformKind::IOS));
        assert!(!platform_is_planned(PlatformKind::Linux));
        assert!(!platform_is_planned(PlatformKind::Windows));
        assert!(!platform_is_planned(PlatformKind::Android));
    }

    #[test]
    fn marker_is_only_a_planned_path_token() {
        assert_eq!(PlannedMetalIoSurface, PlannedMetalIoSurface);
    }

    #[test]
    fn maps_rgba8_unorm_to_apple_pixel_format() {
        assert_eq!(
            map_apple_pixel_format(TextureTimeFormat::Rgba8Unorm),
            AppleMetalPixelFormat::Rgba8Unorm
        );
    }

    #[test]
    fn maps_bgra8_unorm_to_apple_pixel_format() {
        assert_eq!(
            map_apple_pixel_format(TextureTimeFormat::Bgra8Unorm),
            AppleMetalPixelFormat::Bgra8Unorm
        );
    }

    #[test]
    fn maps_apple_pixel_format_to_iosurface_code() {
        assert_eq!(
            map_iosurface_pixel_format_code(AppleMetalPixelFormat::Rgba8Unorm),
            AppleIoSurfacePixelFormatCode::Rgba8
        );
        assert_eq!(
            map_iosurface_pixel_format_code(AppleMetalPixelFormat::Bgra8Unorm),
            AppleIoSurfacePixelFormatCode::Bgra8
        );
    }

    #[test]
    fn metal_build_plan_produces_apple_iosurface_descriptor() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );

        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        assert_eq!(descriptor.width, 64);
        assert_eq!(descriptor.height, 32);
        assert_eq!(descriptor.pixel_format, AppleMetalPixelFormat::Bgra8Unorm);
        assert_eq!(descriptor.storage_mode, AppleMetalStorageMode::Shared);
        assert!(descriptor.usages.shader_read);
        assert!(descriptor.usages.render_target);
        assert_eq!(descriptor.plane, 0);
    }

    #[test]
    fn apple_metal_texture_usage_includes_shader_read_and_render_target() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();
        let texture = plan_metal_texture_descriptor(&descriptor).unwrap();

        assert!(texture.usages.shader_read);
        assert!(texture.usages.render_target);
    }

    #[test]
    fn wgpu_descriptor_usage_remains_texture_binding_only() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        assert_eq!(plan.texture.usage, wgpu::TextureUsages::TEXTURE_BINDING);
        assert!(!plan
            .texture
            .usage
            .contains(wgpu::TextureUsages::RENDER_ATTACHMENT));
    }

    #[test]
    fn private_texture_view_descriptor_plan_is_whole_2d_texture() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let view = plan_private_sampled_texture_view_descriptor(&plan.texture).unwrap();

        assert_eq!(view.format, wgpu::TextureFormat::Rgba8Unorm);
        assert_eq!(view.dimension, wgpu::TextureViewDimension::D2);
        assert_eq!(view.base_mip_level, 0);
        assert_eq!(view.mip_level_count, Some(1));
        assert_eq!(view.base_array_layer, 0);
        assert_eq!(view.array_layer_count, Some(1));

        let descriptor = view.as_wgpu_descriptor(None);
        assert_eq!(descriptor.format, Some(wgpu::TextureFormat::Rgba8Unorm));
        assert_eq!(descriptor.dimension, Some(wgpu::TextureViewDimension::D2));
        assert_eq!(descriptor.usage, None);
        assert_eq!(descriptor.aspect, wgpu::TextureAspect::All);
    }

    #[test]
    fn private_texture_view_requires_texture_binding_only_usage() {
        let mut plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        assert!(texture_usage_allows_binding(&plan.texture));

        plan.texture.usage = wgpu::TextureUsages::COPY_SRC;
        let missing_binding =
            plan_private_sampled_texture_view_descriptor(&plan.texture).unwrap_err();
        assert!(matches!(
            missing_binding,
            TextureTimeError::WgpuTextureViewCreationFailed {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("TEXTURE_BINDING")
        ));

        plan.texture.usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let extra_usage = plan_private_sampled_texture_view_descriptor(&plan.texture).unwrap_err();
        assert!(matches!(
            extra_usage,
            TextureTimeError::WgpuTextureViewCreationFailed {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("TEXTURE_BINDING-only")
        ));
    }

    #[test]
    fn private_texture_view_state_requires_wrapped_wgpu_initialized_owned() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        validate_private_sampled_texture_view_state(
            ResourceLifecycle::WrappedForWgpu,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            &plan.texture,
        )
        .unwrap();

        let wrong_lifecycle = validate_private_sampled_texture_view_state(
            ResourceLifecycle::WrappedForMetal,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Initialized,
            &plan.texture,
        )
        .unwrap_err();
        let uninitialized = validate_private_sampled_texture_view_state(
            ResourceLifecycle::WrappedForWgpu,
            ResourceOwnership::TextureTimeOwned,
            ResourceInitialization::Uninitialized,
            &plan.texture,
        )
        .unwrap_err();
        let wrong_ownership = validate_private_sampled_texture_view_state(
            ResourceLifecycle::WrappedForWgpu,
            ResourceOwnership::BorrowedFromGl,
            ResourceInitialization::Initialized,
            &plan.texture,
        )
        .unwrap_err();

        assert!(matches!(
            wrong_lifecycle,
            TextureTimeError::InvalidWgpuReadLeaseState {
                backend: BackendKind::Metal,
                lifecycle: ResourceLifecycle::WrappedForMetal,
                ..
            }
        ));
        assert!(matches!(
            uninitialized,
            TextureTimeError::InvalidWgpuReadLeaseState {
                backend: BackendKind::Metal,
                initialization: ResourceInitialization::Uninitialized,
                ..
            }
        ));
        assert!(matches!(
            wrong_ownership,
            TextureTimeError::WgpuReadLeaseUnavailable {
                backend: BackendKind::Metal,
                ..
            }
        ));
    }

    #[test]
    fn descriptor_to_iosurface_properties_plan_is_explicit() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let properties = plan_iosurface_properties(&descriptor).unwrap();

        assert_eq!(properties.width, 64);
        assert_eq!(properties.height, 32);
        assert_eq!(properties.bytes_per_element, 4);
        assert_eq!(properties.bytes_per_row, 64 * 4);
        assert_eq!(
            properties.pixel_format,
            AppleIoSurfacePixelFormatCode::Rgba8
        );
    }

    #[test]
    fn iosurface_properties_bytes_per_row_covers_width() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::IOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let properties = plan_iosurface_properties(&descriptor).unwrap();

        assert_eq!(properties.bytes_per_element, 4);
        assert!(properties.bytes_per_row >= descriptor.width as usize * 4);
        assert_eq!(
            properties.pixel_format,
            AppleIoSurfacePixelFormatCode::Bgra8
        );
    }

    #[test]
    fn metal_texture_descriptor_plan_from_iosurface_descriptor_is_explicit() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let texture = plan_metal_texture_descriptor(&descriptor).unwrap();

        assert_eq!(texture.width, descriptor.width);
        assert_eq!(texture.height, descriptor.height);
        assert_eq!(texture.pixel_format, descriptor.pixel_format);
        assert_eq!(texture.storage_mode, AppleMetalStorageMode::Shared);
        assert_eq!(texture.usages, descriptor.usages);
    }

    #[test]
    fn metal_texture_descriptor_plan_uses_fixed_phase_9_shape() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::IOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let texture = plan_metal_texture_descriptor(&descriptor).unwrap();

        assert_eq!(descriptor.plane, 0);
        assert_eq!(texture.texture_type, AppleMetalTextureType::D2);
        assert_eq!(texture.mipmap_level_count, 1);
        assert_eq!(texture.sample_count, 1);
        assert_eq!(texture.array_length, 1);
    }

    #[test]
    fn metal_texture_descriptor_preserves_pixel_format_consistency() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );
        let descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();

        let texture = plan_metal_texture_descriptor(&descriptor).unwrap();

        assert_eq!(descriptor.pixel_format, AppleMetalPixelFormat::Bgra8Unorm);
        assert_eq!(texture.pixel_format, AppleMetalPixelFormat::Bgra8Unorm);
    }

    #[test]
    fn non_zero_iosurface_plane_fails_metal_texture_descriptor_planning() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let mut descriptor = plan_apple_iosurface_descriptor(&plan).unwrap();
        descriptor.plane = 1;

        let error = plan_metal_texture_descriptor(&descriptor).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidDescriptor { reason }
                if reason.contains("plane 0")
        ));
    }

    #[test]
    fn lifecycle_transition_to_wrapped_for_metal_is_explicit() {
        assert_eq!(
            lifecycle_after_metal_texture_wrap(),
            ResourceLifecycle::WrappedForMetal
        );
    }

    #[test]
    fn non_metal_plan_is_rejected_before_metal_texture_descriptor_planning() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = describe_apple_metal_recipe(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::BackendMismatch {
                expected: BackendKind::Metal,
                actual: BackendKind::Vulkan
            }
        ));
    }

    #[test]
    fn non_metal_backend_fails_apple_descriptor_planning() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = plan_apple_iosurface_descriptor(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::BackendMismatch {
                expected: BackendKind::Metal,
                actual: BackendKind::Vulkan
            }
        ));
    }

    #[test]
    fn non_metal_iosurface_path_fails_apple_descriptor_planning() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::VulkanExternalMemoryFd,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = plan_apple_iosurface_descriptor(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InteropPlanUnavailable {
                backend: BackendKind::Metal,
                ..
            }
        ));
    }

    #[test]
    fn recipe_steps_are_in_required_order() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::IOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let recipe = describe_apple_metal_recipe(&plan).unwrap();

        assert_eq!(
            recipe.steps,
            vec![
                AppleMetalConstructionStep::AllocateIoSurface,
                AppleMetalConstructionStep::CreateMetalTextureFromIoSurface,
                AppleMetalConstructionStep::ValidateWgpuWrappingPreflight,
                AppleMetalConstructionStep::InitializeGpuResourceContents,
                AppleMetalConstructionStep::CreateHalMetalTexture,
                AppleMetalConstructionStep::WrapWithWgpuTexture,
                AppleMetalConstructionStep::CreateGlWriteTarget,
                AppleMetalConstructionStep::EstablishSynchronization,
            ]
        );
    }

    #[test]
    fn allocation_recipe_still_starts_with_iosurface_allocation() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let recipe = describe_apple_metal_recipe(&plan).unwrap();

        assert_eq!(
            recipe.steps.first(),
            Some(&AppleMetalConstructionStep::AllocateIoSurface)
        );
    }

    #[test]
    fn recipe_is_planning_only_and_preserves_no_cpu_fallback() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let recipe = describe_apple_metal_recipe(&plan).unwrap();

        assert_eq!(
            recipe.descriptor.pixel_format,
            AppleMetalPixelFormat::Rgba8Unorm
        );
        assert!(!recipe.owns_resources);
        assert!(!recipe.supports_cpu_fallback);
    }

    #[test]
    fn non_metal_plan_is_rejected_before_allocation() {
        let plan = build_plan(
            BackendKind::Vulkan,
            PlatformKind::Linux,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = describe_apple_metal_recipe(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::BackendMismatch {
                expected: BackendKind::Metal,
                actual: BackendKind::Vulkan
            }
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn non_apple_iosurface_allocation_stub_returns_unsupported_platform() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let error = allocate_iosurface_for_plan(&plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::UnsupportedPlatform { .. }
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn new_metal_texture_allocation_is_uninitialized() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );

        let allocation = metal_texture_allocation_for_test(&plan);

        assert_eq!(
            allocation.initialization,
            ResourceInitialization::Uninitialized
        );
        assert_eq!(allocation.lifecycle, ResourceLifecycle::WrappedForMetal);
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn initialization_transition_changes_state_to_initialized() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let mut allocation = metal_texture_allocation_for_test(&plan);
        let config = AppleMetalInitializationConfig::default();

        validate_apple_metal_initialization_request(&allocation, config).unwrap();
        record_apple_metal_initialization_complete(&mut allocation);

        assert_eq!(
            allocation.initialization,
            ResourceInitialization::Initialized
        );
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn initialization_cannot_run_twice() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let mut allocation = metal_texture_allocation_for_test(&plan);
        let config = AppleMetalInitializationConfig::default();

        record_apple_metal_initialization_complete(&mut allocation);
        let error = validate_apple_metal_initialization_request(&allocation, config).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidInitialization {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("Uninitialized")
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn initialization_fails_if_lifecycle_is_not_wrapped_for_metal() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let mut allocation = metal_texture_allocation_for_test(&plan);
        allocation.lifecycle = ResourceLifecycle::AllocatedNative;
        let config = AppleMetalInitializationConfig::default();

        let error = validate_apple_metal_initialization_request(&allocation, config).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidInitialization {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("WrappedForMetal")
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn initialization_rejects_future_strategy_for_phase_11() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);
        let config = AppleMetalInitializationConfig {
            strategy: InitializationStrategy::ExternalProducerFullWrite,
            clear_color: ClearColor::default(),
        };

        let error = validate_apple_metal_initialization_request(&allocation, config).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::InvalidInitialization {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("MetalRenderPassClear")
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn descriptor_consistency_passes_for_matching_metal_plan() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);

        validate_apple_wgpu_descriptor_consistency(&allocation, &plan).unwrap();
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn descriptor_consistency_fails_for_mismatched_width() {
        let mut plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);
        plan.texture.size.width += 1;

        let error = validate_apple_wgpu_descriptor_consistency(&allocation, &plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::DescriptorMismatch {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("width")
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn descriptor_consistency_fails_for_mismatched_format() {
        let mut plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);
        plan.texture.format = wgpu::TextureFormat::Bgra8Unorm;

        let error = validate_apple_wgpu_descriptor_consistency(&allocation, &plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::DescriptorMismatch {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("format")
        ));
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn device_identity_preflight_failure_produces_not_ready_report() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);

        let report = evaluate_apple_wgpu_wrap_readiness_from_preflight(&allocation, &plan, false);

        assert_eq!(report.readiness, WgpuWrapReadiness::NotReady);
        assert!(!report.device_identity_confirmed);
        assert!(report.descriptor_matches);
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn readiness_is_not_ready_when_uninitialized() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);

        let report = evaluate_apple_wgpu_wrap_readiness_from_preflight(&allocation, &plan, true);

        assert_eq!(report.initialization, ResourceInitialization::Uninitialized);
        assert_eq!(report.readiness, WgpuWrapReadiness::NotReady);
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn readiness_can_become_ready_after_initialization_without_cpu_fallback() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let mut allocation = metal_texture_allocation_for_test(&plan);
        record_apple_metal_initialization_complete(&mut allocation);

        let report = evaluate_apple_wgpu_wrap_readiness_from_preflight(&allocation, &plan, true);

        assert_eq!(report.readiness, WgpuWrapReadiness::Ready);
        assert!(!report.supports_cpu_fallback);
    }

    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    #[test]
    fn readiness_report_always_disables_cpu_fallback() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);

        for identity in [false, true] {
            let report =
                evaluate_apple_wgpu_wrap_readiness_from_preflight(&allocation, &plan, identity);

            assert!(!report.supports_cpu_fallback);
        }
    }

    #[test]
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn wrapping_refuses_uninitialized_allocation() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = metal_texture_allocation_for_test(&plan);

        let error = validate_apple_wgpu_wrapping_preconditions(&allocation, &plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::UninitializedResource {
                backend: BackendKind::Metal,
                resource: "MTLTexture"
            }
        ));
    }

    #[test]
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn wrapping_refuses_wrong_lifecycle() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let mut allocation = initialized_metal_texture_allocation_for_test(&plan);
        allocation.lifecycle = ResourceLifecycle::AllocatedNative;

        let error = validate_apple_wgpu_wrapping_preconditions(&allocation, &plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::WgpuWrapPreflightFailed {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("WrappedForMetal")
        ));
    }

    #[test]
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn wrapping_refuses_descriptor_mismatch() {
        let mut plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = initialized_metal_texture_allocation_for_test(&plan);
        plan.texture.size.width += 1;

        let error = validate_apple_wgpu_wrapping_preconditions(&allocation, &plan).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::DescriptorMismatch {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("width")
        ));
    }

    #[test]
    #[cfg(not(any(target_os = "macos", target_os = "ios")))]
    fn wrapping_refuses_device_identity_failure() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Rgba8Unorm,
        );
        let allocation = initialized_metal_texture_allocation_for_test(&plan);
        let report = evaluate_apple_wgpu_wrap_readiness_from_preflight(&allocation, &plan, false);

        let error = validate_apple_wgpu_wrap_readiness_report(&report).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::DeviceIdentityUnconfirmed {
                backend: BackendKind::Metal
            }
        ));
    }

    #[test]
    fn readiness_must_be_ready_before_wrapping_proceeds() {
        let report = WgpuWrapReadinessReport::new(
            WgpuWrapReadiness::NotReady,
            BackendKind::Metal,
            ResourceLifecycle::WrappedForMetal,
            ResourceInitialization::Initialized,
            true,
            true,
            true,
        );

        let error = validate_apple_wgpu_wrap_readiness_report(&report).unwrap_err();

        assert!(matches!(
            error,
            TextureTimeError::WgpuWrapPreflightFailed {
                backend: BackendKind::Metal,
                reason
            } if reason.contains("Ready")
        ));
        assert!(!report.supports_cpu_fallback);
    }

    #[test]
    fn successful_simulated_wrapping_plan_transitions_to_wrapped_for_wgpu() {
        let state = apple_wgpu_wrap_success_state();

        assert_eq!(state.lifecycle, ResourceLifecycle::WrappedForWgpu);
        assert_eq!(state.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(state.initialization, ResourceInitialization::Initialized);
    }

    #[test]
    fn source_guardrails_match_phase_12_boundaries() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let create_from_hal = ["create_texture_from", "_hal"].concat();
        let view_creation_token = ["create", "_view"].concat();
        let forbidden = [
            ["copy_texture", "_to_buffer"].concat(),
            ["copy_texture", "_to_texture"].concat(),
            ["copy_buffer", "_to_texture"].concat(),
            ["glRead", "Pixels"].concat(),
            ["map", "_async"].concat(),
            ["create_bind", "_group"].concat(),
            ["create_bind", "_group_layout"].concat(),
            ["create", "_sampler"].concat(),
            ["create_render", "_pipeline"].concat(),
            ["create_command", "_encoder"].concat(),
            ["Queue::", "submit"].concat(),
            ["from_gl", "_texture"].concat(),
            ["import_gl", "_texture"].concat(),
            ["pub struct ", "GlTextureId"].concat(),
            ["Device::create", "_texture"].concat(),
        ];

        for relative in [
            "src/lib.rs",
            "src/backend/mod.rs",
            "src/backend/apple_gl.rs",
            "src/backend/metal.rs",
            "src/backend/vulkan.rs",
            "src/backend/dx12.rs",
        ] {
            let source = std::fs::read_to_string(manifest_dir.join(relative)).unwrap();

            for forbidden in &forbidden {
                assert!(
                    !source.contains(forbidden),
                    "{relative} contains forbidden Phase 12 path {forbidden}"
                );
            }
        }

        let metal_source = std::fs::read_to_string(manifest_dir.join("src/backend/metal.rs"))
            .expect("metal backend source must be readable");
        let occurrences: Vec<_> = metal_source.match_indices(&create_from_hal).collect();
        assert_eq!(
            occurrences.len(),
            1,
            "{create_from_hal} must appear exactly once in the Apple backend source"
        );

        let function_start = metal_source
            .find("pub(crate) fn wrap_initialized_apple_metal_texture_with_wgpu")
            .expect("Phase 12 wrapping function must exist");
        let function_end = metal_source[function_start..]
            .find("\n}\n\n#[cfg(any(target_os = \"macos\", target_os = \"ios\"))]\npub(crate) fn confirm_apple_metal_device_identity")
            .map(|offset| function_start + offset)
            .expect("Phase 12 wrapping function end marker must exist");
        let occurrence = occurrences[0].0;
        assert!(
            (function_start..function_end).contains(&occurrence),
            "{create_from_hal} must stay inside the private Apple wrapping function"
        );

        let view_occurrences: Vec<_> = metal_source.match_indices(&view_creation_token).collect();
        assert_eq!(
            view_occurrences.len(),
            1,
            "{view_creation_token} must appear exactly once in the Apple backend source"
        );

        let view_function_start = metal_source
            .find("pub(crate) fn create_private_sampled_texture_view")
            .expect("Phase 17 private sampled texture view helper must exist");
        let view_function_end = metal_source[view_function_start..]
            .find("\n}\n\nfn verify_iosurface_allocation_for_metal")
            .map(|offset| view_function_start + offset)
            .expect("Phase 17 private sampled texture view helper end marker must exist");
        let view_occurrence = view_occurrences[0].0;
        assert!(
            (view_function_start..view_function_end).contains(&view_occurrence),
            "{view_creation_token} must stay inside the private Apple sampled view helper"
        );
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[test]
    #[ignore = "requires Apple IOSurface runtime"]
    fn allocates_iosurface_for_valid_metal_plan() {
        let plan = build_plan(
            BackendKind::Metal,
            PlatformKind::MacOS,
            InteropPath::MetalIoSurface,
            TextureTimeFormat::Bgra8Unorm,
        );

        let allocation = allocate_iosurface_for_plan(&plan).unwrap();

        assert_eq!(allocation.lifecycle, ResourceLifecycle::AllocatedNative);
        assert_eq!(allocation.ownership, ResourceOwnership::TextureTimeOwned);
        assert_eq!(allocation.descriptor.width, 64);
        assert_eq!(allocation.descriptor.height, 32);
    }

    #[test]
    fn apple_dependencies_are_target_specific_in_manifest() {
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let manifest = std::fs::read_to_string(manifest_path).unwrap();
        let normal_dependency_section = manifest
            .split("[target.'cfg(any(target_os = \"macos\", target_os = \"ios\"))'.dependencies]")
            .next()
            .unwrap();

        assert!(manifest.contains(
            "[target.'cfg(any(target_os = \"macos\", target_os = \"ios\"))'.dependencies]"
        ));
        for crate_name in [
            "objc2",
            "objc2-core-foundation",
            "objc2-metal",
            "objc2-io-surface",
        ] {
            assert!(manifest.contains(crate_name));
            assert!(!normal_dependency_section.contains(crate_name));
        }

        assert!(!manifest
            .lines()
            .any(|line| line.trim_start().starts_with("io_surface")));
        assert!(!manifest
            .lines()
            .any(|line| line.trim_start().starts_with("io-surface =")));
        assert!(!manifest
            .lines()
            .any(|line| line.trim_start().starts_with("metal =")));
    }

    #[test]
    fn public_api_does_not_expose_apple_raw_handles() {
        let crate_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs");
        let facade_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../texturetime/src/lib.rs");
        let public_sources = [
            std::fs::read_to_string(crate_root).unwrap(),
            std::fs::read_to_string(facade_root).unwrap(),
        ];

        for source in public_sources {
            for forbidden in [
                "IOSurfaceRef",
                "IOSurfaceID",
                "CFTypeRef",
                "CFDictionaryRef",
                "MTLTexture",
                "MTLDevice",
                "MTLTextureDescriptor",
                "mach_port_t",
                "raw_iosurface",
                "raw_mtl_texture",
                "metal_device",
                "AppleMetalTextureAllocation",
                "AppleWgpuTextureAllocation",
                "wrap_initialized_apple_metal_texture_with_wgpu",
            ] {
                assert!(!source.contains(forbidden));
            }
        }
    }

    #[test]
    fn public_facade_exposes_no_wgpu_texture_accessor() {
        let facade_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../texturetime/src/lib.rs");
        let source = std::fs::read_to_string(facade_root).unwrap();

        for forbidden in [
            ["wgpu", "::Texture"].concat(),
            ["wgpu", "_texture"].concat(),
            ["pub fn ", "texture", "(&self)"].concat(),
        ] {
            assert!(!source.contains(&forbidden));
        }
    }

    #[test]
    fn facade_builder_still_returns_not_implemented() {
        let facade_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../texturetime/src/lib.rs");
        let source = std::fs::read_to_string(facade_root).unwrap();

        assert!(source.contains("TextureTimeError::NotImplemented"));
        assert!(source.contains("backend interop construction"));
    }
}
