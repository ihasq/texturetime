# Architecture

texturetime builds shared GPU targets for GL producers and wgpu consumers.
It is not an arbitrary existing GL texture importer.

```text
GL producer
   |
   | GPU blit / render
   v
texturetime-owned shared target
   |
   | backend-specific wrapping
   v
wgpu::Texture
   |
   v
wgpu final compositor / surface present
```

The crate is wgpu-first: final presentation is expected to happen through wgpu.
GPU blits or renders may still happen on the producer side; CPU readback does
not.

Phase 1 defines the public contract and pure Rust types. Native backend interop,
raw handles, GL function pointers, and wgpu-hal integration are intentionally
left for later phases.

## Phase 2 dependency graph

```text
texturetime-core
  ^
  |- texturetime
  |- texturetime-wgpu29
  `- texturetime-gleam
```

The versioned wgpu adapter owns all references to wgpu and wgpu-hal types.
The core crate remains independent from wgpu, wgpu-hal, and GL crates.

texturetime does not create its own Vulkan, Metal, D3D12, EGL, or GL device.
It uses the device or wrapper supplied by the importing application and keeps
backend-specific integration inside adapter crates.

## Backend support plan

```text
Vulkan: planned via external memory fd
Android Vulkan: planned via external memory fd
Metal: planned via IOSurface
Dx12: planned via D3D11/D3D12 shared handle
OpenGL wgpu backend: not supported
WebGPU/WebGL: not supported
```

## Phase 3 planning flow

```text
wgpu::Device
  |
  v
Wgpu29Adapter
  |
  v
BackendKind detection
  |
  v
PlatformKind detection
  |
  v
InteropPlan selection
  |
  v
HAL access probe
  |
  v
NotImplemented for actual resource construction
```

A successful HAL access probe does not mean texture sharing is implemented.
It only means the versioned adapter can reach the matching internal wgpu-hal device.

## Phase 4 dry-run flow

```text
SharedTextureDescriptor
  |
  v
validate()
  |
  v
BackendKind + PlatformKind
  |
  v
InteropPlan
  |
  v
TextureTimeFormat / Usage mapping
  |
  v
Wgpu29TextureDescriptorPlan
  |
  v
HAL access probe
  |
  v
Wgpu29BuildPlan
```

Wgpu29BuildPlan does not own GPU resources.
A successful Wgpu29BuildPlan does not mean shared texture construction is implemented.

SharedTextureBuilder remains a future façade for actual construction.
In Phase 4, versioned adapter crates expose dry-run planning APIs.
Future construction can use those plans before entering backend-specific native
resource creation.

## Phase 5 ownership and access flow

```text
Wgpu29BuildPlan
  |
  v
ResourceOwnership = TextureTimeOwned
ResourceLifecycle = Planned
SynchronizationPlan selected
AccessState = Idle
  |
  v
begin_gl_write() -> GlWritePermit
  |
  v
drop GlWritePermit -> Idle
  |
  v
begin_wgpu_read() -> WgpuReadPermit
  |
  v
drop WgpuReadPermit -> Idle
```

Phase 5 defines lifecycle and access-state contracts only.
It does not create a usable SharedTexture.

AccessTracker models CPU-side API access ordering. It does not create fences,
semaphores, command buffers, native handles, GL objects, or wgpu resources.

Backend implementation boundaries are described in
[backend-contract.md](backend-contract.md).
The Apple Metal / IOSurface recipe scaffold is described in
[apple-metal.md](apple-metal.md).
Apple wgpu wrapping preflight is described in
[apple-wgpu-wrap.md](apple-wgpu-wrap.md).
Apple GL write target planning and private macOS target creation are described in
[apple-gl.md](apple-gl.md).

## Phase 6 backend contract flow

```text
Wgpu29BuildPlan
  |
  v
private backend selector
  |
  v
private NativeConstructionPlan
  |
  v
public NativeConstructionPlanDescription
  |
  v
NotImplemented for actual native construction
```

NativeConstructionPlanDescription is not a resource.
It only describes which backend-specific construction path would be used later.

A construction description is not runtime capability proof.
Runtime extension probing is a later phase.

## Phase 7 Apple Metal / IOSurface recipe flow

```text
Wgpu29BuildPlan
  |
  v
AppleMetalIoSurfaceDescriptor
  |
  v
AppleMetalConstructionRecipe
  |
  v
NotImplemented for IOSurface allocation, Metal texture creation, GL wrapping,
and wgpu wrapping
```

The Phase 7 Apple recipe is scaffolded and planned only.
It does not allocate IOSurfaces, create MTLTextures, call GL APIs, or wrap
textures with wgpu. Phase 8 allocation happens through a separate
backend-private owner.

## Phase 8 Apple IOSurface allocation flow

```text
Wgpu29BuildPlan
  |
  v
AppleMetalConstructionRecipe
  |
  v
AppleMetalIoSurfaceDescriptor
  |
  v
IOSurface creation properties
  |
  v
private AppleIoSurfaceAllocation
  |
  v
NotImplemented for Metal texture creation, GL wrapping, wgpu wrapping, and GPU synchronization
```

AppleIoSurfaceAllocation is a backend-private owner for the allocated
IOSurface. It is not exposed through the public API and is not a usable
SharedTexture.

## Phase 9 Apple IOSurface-backed Metal texture flow

```text
private AppleIoSurfaceAllocation
  |
  v
AppleMetalTextureDescriptorPlan
  |
  v
MTLTextureDescriptor
  |
  v
private AppleMetalTextureAllocation
  |
  v
NotImplemented for wgpu wrapping, GL wrapping, and GPU synchronization
```

AppleMetalTextureAllocation is a backend-private owner for an IOSurface-backed
Metal texture view. It is not exposed through the public API and is not a usable
SharedTexture.

## Phase 10 Apple wgpu wrapping preflight flow

```text
private AppleMetalTextureAllocation
  |
  v
descriptor consistency check
  |
  v
Metal device identity check
  |
  v
ResourceInitialization check
  |
  v
WgpuWrapReadinessReport = NotReady until initialized
  |
  v
NotImplemented for create_texture_from_hal and wgpu::Texture creation
```

The preflight report is not a wgpu texture creation step. It only records the
proof that future wrapping must satisfy.

## Phase 11 Apple Metal initialization flow

```text
private AppleMetalTextureAllocation = Uninitialized
  |
  v
validate MetalRenderPassClear config
  |
  v
temporary Metal command queue / command buffer / render encoder
  |
  v
render pass clear + store
  |
  v
wait until initialization command buffer completes
  |
  v
ResourceInitialization = Initialized
```

The temporary Metal command objects are not stored. This initialization step is
not per-frame synchronization and does not create wgpu::Texture or GL objects.

## Phase 12 Apple private wgpu wrapping flow

```text
private AppleMetalTextureAllocation = Initialized
  |
  v
validate WgpuWrapReadiness::Ready
  |
  v
create private wgpu-hal Metal texture wrapper
  |
  v
create private wgpu::Texture via create_texture_from_hal
  |
  v
private AppleWgpuTextureAllocation = WrappedForWgpu
  |
  v
NotImplemented for GL wrapping, per-frame GPU synchronization, and public SharedTexture construction
```

AppleWgpuTextureAllocation is backend-private. It keeps the Metal/IOSurface
allocation alive longer than the private wgpu::Texture wrapper and does not
expose wgpu::Texture or Apple native handles through the public API.

WrappedForWgpu is not Ready. The resource still needs a GL write target and
cross-API GPU synchronization before it can become a usable SharedTexture.

## Phase 14 Apple GL write target flow

```text
private AppleWgpuTextureAllocation = WrappedForWgpu
  |
  v
crate-private inspection snapshot
  |
  v
AppleGlWriteTargetRecipe
  |
  v
optional texturetime-gleam current-context evidence
  |
  v
GlWriteTargetReadinessReport
  |
  v
private macOS CGL target creation
  |
  v
NotImplemented for GL producer write/blit API and per-frame GPU synchronization
```

Phase 14 creates private macOS GL texture and framebuffer object names and binds
the texture to the retained IOSurface through CGLTexImageIOSurface2D. It does
not expose GL object ids publicly, does not perform producer writes or blits,
and does not implement per-frame GL/wgpu synchronization. iOS OpenGL ES
IOSurface binding is still deferred.

## Phase 15 macOS GL producer blit flow

```text
private AppleGlWriteTargetAllocation = WrappedForGl
  |
  v
AccessTracker::begin_gl_write()
  |
  v
current GL_READ_FRAMEBUFFER as source
  |
  v
private target FBO as GL_DRAW_FRAMEBUFFER
  |
  v
color-only full-surface glBlitFramebuffer
  |
  v
CrossApiSyncState = GlWritePendingWgpuSync
  |
  v
NotImplemented for per-frame GPU synchronization and public SharedTexture construction
```

Phase 15 does not accept a source framebuffer id. The GL producer must bind the
desired source to GL_READ_FRAMEBUFFER before the private blit operation. A
successful blit does not make wgpu reads safe; it only records that a future
backend synchronization step is required.

## Phase 16 macOS GL-to-wgpu sync flow

```text
private AppleGlWriteTargetAllocation = GlWritePendingWgpuSync
  |
  v
validate AccessTracker::state() == Idle
  |
  v
glFenceSync
  |
  v
glClientWaitSync with GL_SYNC_FLUSH_COMMANDS_BIT
  |
  v
glDeleteSync
  |
  v
CrossApiSyncState = Clean
  |
  v
NotImplemented for public wgpu read access and public SharedTexture construction
```

Phase 16 is a blocking correctness-first GL-to-wgpu synchronization barrier.
It does not use glFinish, does not perform CPU readback, and does not expose the
private wgpu::Texture publicly. Timeout or wait failure leaves the resource in
GlWritePendingWgpuSync.

## Phase 17 private wgpu read lease flow

```text
private AppleGlWriteTargetAllocation = Clean
  |
  v
validate private AppleWgpuTextureAllocation = WrappedForWgpu + Initialized
  |
  v
validate texture usage includes TEXTURE_BINDING
  |
  v
AccessTracker::begin_wgpu_read()
  |
  v
private wgpu::Texture::create_view
  |
  v
private AppleWgpuReadLease holding WgpuReadPermit + TextureView
  |
  v
drop lease -> AccessTracker returns to Idle
  |
  v
NotImplemented for bind groups, render passes, sampling integration, and public SharedTexture construction
```

Phase 17 creates a backend-private whole-texture TextureView only while the
resource is Clean and CPU-side access state allows WgpuReading. It does not
create bind groups, samplers, command encoders, render passes, or public
texture/view accessors.

## Phase 18 private sampled binding package flow

```text
private AppleGlWriteTargetAllocation = Clean
  |
  v
private AppleWgpuReadLease holding WgpuReadPermit + TextureView
  |
  v
private BindGroupLayout plan: texture binding 0, sampler binding 1
  |
  v
private Sampler plan: nearest / nearest, clamp-to-edge
  |
  v
private wgpu::Device::create_bind_group_layout
  |
  v
private wgpu::Device::create_sampler
  |
  v
private wgpu::Device::create_bind_group
  |
  v
private AppleWgpuSampledBindingPackage holding read lease + binding objects
  |
  v
drop package -> drop read lease -> AccessTracker returns to Idle
  |
  v
NotImplemented for render pipelines, render passes, queue submission, and public SharedTexture construction
```

Phase 18 creates only a backend-private sampled binding package. It does not
create shader modules, pipeline layouts, render pipelines, command encoders,
render passes, queue submissions, or public wgpu object accessors.

## Phase 19 private sampled render pipeline package flow

```text
private sampled BindGroupLayout from Phase 18
  |
  v
private WGSL shader contract:
  group 0 binding 0 = sampled texture
  group 0 binding 1 = sampler
  |
  v
private wgpu::Device::create_shader_module
  |
  v
private PipelineLayout plan: sampled bind group index 0
  |
  v
private wgpu::Device::create_pipeline_layout
  |
  v
private RenderPipeline plan:
  fullscreen triangle, no vertex buffer, no depth/stencil, replace color output
  |
  v
private wgpu::Device::create_render_pipeline
  |
  v
private AppleWgpuSamplingPipelinePackage
  |
  v
NotImplemented for command encoders, render passes, draw calls, queue submission, and public SharedTexture construction
```

Phase 19 creates only a backend-private sampled render pipeline package. It
does not begin a render pass, issue draw calls, submit GPU work, present a
surface, or expose shader modules, pipeline layouts, render pipelines, bind
groups, texture views, or textures through the public API.

## Phase 20 private sampled render pass encoding flow

```text
private AppleWgpuSampledBindingPackage holding WgpuReadPermit
  |
  v
private AppleWgpuSamplingPipelinePackage
  |
  v
caller-provided wgpu::CommandEncoder
  |
  v
caller-provided output wgpu::TextureView
  |
  v
private begin_render_pass with Load / Store output policy
  |
  v
set private sampled render pipeline
  |
  v
set private sampled bind group at group 0
  |
  v
draw fullscreen triangle: vertices 0..3, instances 0..1
  |
  v
NotImplemented for command encoder creation, queue submission, surface presentation, and public SharedTexture construction
```

Phase 20 records only backend-private render pass commands into caller-owned
wgpu objects. It does not create a command encoder, submit a queue, present a
surface, read back data, or expose render pass, pipeline, bind group, texture
view, or texture handles through the public API.

## Phase 21 private command submission flow

```text
private AppleWgpuSampledBindingPackage holding WgpuReadPermit
  |
  v
private AppleWgpuSamplingPipelinePackage
  |
  v
caller-provided output wgpu::TextureView
  |
  v
caller-provided wgpu::Queue
  |
  v
create private command encoder
  |
  v
encode private sampled render pass
  |
  v
finish command buffer and mark WgpuReadPendingGlSync
  |
  v
submit to caller-provided queue
  |
  v
Device::poll(PollType::Wait) with finite timeout
  |
  v
Clean after completion, or WgpuReadPendingGlSync on timeout/failure
```

Phase 21 submits only backend-private commands to a caller-provided queue and
waits for completion with a blocking Device::poll path. It does not acquire a
surface texture, present, read back data, or expose queue, command buffer,
pipeline, bind group, texture view, or texture handles through the public API.

## Phase 22 private Apple frame orchestration flow

```text
caller-bound GL_READ_FRAMEBUFFER
  |
  v
private GL producer blit helper
  |
  v
GlWritePendingWgpuSync
  |
  v
private GL-to-wgpu synchronization helper
  |
  v
Clean
  |
  v
private sampled binding package helper
  |
  v
private sampling pipeline package helper
  |
  v
private command submission helper with caller-provided Queue and output view
  |
  v
Clean after completion, or pending sync state on timeout/failure
```

Phase 22 composes existing backend-private helpers for one macOS Apple frame.
It does not introduce new GL, CGL, Metal, wgpu, or wgpu-hal primitive calls. It
also does not cache binding or pipeline packages; that is future optimization
work with separate invalidation rules.
