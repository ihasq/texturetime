# Apple wgpu Wrapping Preflight

Apple wgpu wrapping preflight:

Phase 10 does not call create_texture_from_hal.
Phase 10 does not create wgpu::Texture.
Phase 10 defines the safety proof required before wrapping.

Phase 11 initializes the IOSurface-backed Metal texture with a Metal render
pass clear.
It still does not create wgpu::Texture.
It still does not call create_texture_from_hal.
It still does not create a GL write target.
It still does not implement per-frame GPU synchronization.

Phase 12 wraps the initialized IOSurface-backed Metal texture as a private
wgpu::Texture.
It still does not create a GL write target.
It still does not implement per-frame GL/wgpu GPU synchronization.
It still does not expose a public SharedTexture.

Required proof:

1. The MTLTexture was created from the texturetime-owned IOSurface.
2. The MTLTexture was created using the same internal Metal device as the wgpu::Device.
3. The wgpu TextureDescriptor matches the MTLTexture descriptor.
4. The resource contents are initialized before wgpu observes the texture.
5. The IOSurface and MTLTexture outlive the future wgpu::Texture wrapper.
6. GL writes and wgpu reads are ordered by CPU access state and future GPU synchronization.

## Initialization Strategy

The resource must not be exposed to wgpu until it is initialized.

Implemented:

- Metal-side render pass clear

Future:

- GL producer writes the full texture before wgpu wrapping
- explicit backend construction initialization variants

CPU readback or CPU staging fallback is not allowed.

Phase 11 uses a backend-private Metal render pass clear as a one-time
initialization write. The Apple Metal texture descriptor has render-target
usage internally for this clear, but the public wgpu descriptor remains
sample-only with `TEXTURE_BINDING`.

The blocking wait is used only to prove that the initialization clear has
completed before the resource may be considered initialized. It is not a CPU
readback fallback and must not become a per-frame synchronization path.

Wrap-ready is not SharedTexture-ready. `WgpuWrapReadiness::Ready` only means a
later phase may attempt wgpu wrapping preflight; it does not mean GL wrapping,
per-frame GPU synchronization, or public `SharedTexture` construction exists.

## Phase 12 Private Wrapping

Phase 12 performs private Apple backend wrapping only after
`WgpuWrapReadiness::Ready` has been confirmed. The backend creates a
wgpu-hal Metal texture wrapper from the retained IOSurface-backed MTLTexture,
then calls `wgpu::Device::create_texture_from_hal` inside the private Apple
backend wrapping function.

The public wgpu descriptor is still produced from `Wgpu29TextureDescriptorPlan`
and remains sample-only with `TEXTURE_BINDING`. Internal Metal render-target
usage exists only for the Phase 11 initialization clear.

Safety proof checklist before `create_texture_from_hal`:

- the Metal texture was created from the texturetime-owned IOSurface
- the Metal texture was created from the same internal Metal device as the supplied wgpu::Device
- descriptor consistency was validated against the wgpu TextureDescriptor
- the texture contents were initialized by the Phase 11 Metal render pass clear
- the IOSurface and MTLTexture are retained by backend-private allocation wrappers
- the backend-private Metal allocation is stored inside the backend-private wgpu wrapper so it outlives the wgpu::Texture
- CPU fallback is not used

`WrappedForWgpu` is not `Ready`. Phase 12 still lacks the GL write target and
the per-frame GPU synchronization needed for a usable cross-API shared texture.

Phase 14 GL write target creation is described in [apple-gl.md](apple-gl.md).
That phase creates a private macOS GL texture and framebuffer only; it does not
perform producer writes, expose GL ids, or implement per-frame synchronization.

## Phase 17 Private Read Lease

Phase 17 creates a private wgpu read lease and TextureView for the Apple
backend.

A read lease may be created only when:

- GL producer writes have been synchronized
- CrossApiSyncState is Clean
- AccessTracker grants WgpuReading access
- the private wgpu texture has TEXTURE_BINDING usage

The lease and TextureView are private backend implementation details.
No public wgpu::Texture or wgpu::TextureView accessor exists yet.

Creating a TextureView does not sample the texture.
Bind group creation, render pass integration, and public compositor integration
are future phases.

Phase 17 creates only a whole 2D sampled view over the private texture. It does
not add subresource selection, view format reinterpretation, storage texture
views, bind groups, samplers, command encoders, or queue submission.

## Phase 18 Private Sampled Binding Package

Phase 18 creates a private sampled bind group package from the private wgpu
read lease.

The package contains:

- a private read lease
- a private TextureView
- a private Sampler
- a private BindGroupLayout
- a private BindGroup

It does not create a render pipeline.
It does not start a render pass.
It does not submit commands.
It does not expose any wgpu objects publicly.

The sampled binding package keeps the wgpu read lease alive. Therefore, GL
writes cannot overlap with the package lifetime because AccessTracker remains
in WgpuReading state.

The Phase 18 sampler plan is private and defaults to nearest / nearest with
clamp-to-edge addressing. The bind group layout is private and uses fixed
bindings: sampled texture at binding 0 and sampler at binding 1. Shader,
pipeline layout, render pass, and compositor integration are future phases.

## Phase 19 Private Sampled Render Pipeline Package

Phase 19 creates a private wgpu render pipeline package for sampling the
private texture.

The package contains:

- private ShaderModule
- private PipelineLayout
- private RenderPipeline

It does not create a command encoder.
It does not begin a render pass.
It does not issue draw calls.
It does not submit GPU work.
It does not expose any wgpu objects publicly.

The shader contract matches the Phase 18 sampled binding package: group 0
binding 0 is the sampled texture and group 0 binding 1 is the sampler.
The vertex stage uses a fullscreen triangle generated from vertex_index, so no
vertex buffer is created in this phase.

Pipeline creation is not rendering. Render pass execution, draw calls, queue
submission, surface presentation, and public compositor integration remain
future phases.

## Phase 20 Private Render Pass Encoding

Phase 20 encodes a private render pass that samples the private texture into a
caller-provided output TextureView.

The render pass:

- uses the private sampled bind group package
- uses the private sampled render pipeline package
- draws a fullscreen triangle
- stores into the output attachment

It does not create a command encoder.
It does not submit the command buffer.
It does not present a surface.
It does not expose any wgpu objects publicly.

The output view is caller-provided.
Phase 20 does not own or create the final presentation target.

Render pass encoding only records commands into the caller-provided encoder.
It does not execute the command buffer; queue submission remains a future
compositor integration phase.

## Phase 21 Private Command Submission and Completion

Phase 21 creates a private command encoder, encodes the private sampled render
pass, finishes the command buffer, submits it to a caller-provided Queue, and
blocks until the submission completes.

This is a correctness-first blocking submission path.
It is not CPU readback.
It is not an optimized asynchronous frame protocol.
It does not acquire or present a surface texture.
It does not expose any wgpu objects publicly.

During submission, the resource enters WgpuReadPendingGlSync.
Only after Device::poll confirms completion may the backend return the state to
Clean.

## Phase 22 Private Apple Frame Orchestration

Phase 22 orchestrates the private Apple frame pipeline over existing backend
pieces.

The private pipeline:

1. blits from the current GL_READ_FRAMEBUFFER into the private GL target
2. synchronizes GL writes for wgpu reads
3. creates a private sampled binding package
4. creates a private sampling pipeline package
5. submits a private sampled render pass into a caller-provided output view
6. waits for completion

It does not acquire a surface texture.
It does not present.
It does not expose any wgpu or GL objects publicly.

This is correctness-first and not optimized.
Pipeline and binding package caching are future work.

## Phase 23 Private Surface Frame Present

Phase 23 connects the private Apple frame pipeline to a caller-provided,
already-configured wgpu Surface.

The private helper:

1. acquires the current SurfaceTexture
2. creates a private output TextureView
3. runs the private Apple frame pipeline into that view
4. waits for submission completion through the existing private pipeline
5. presents the SurfaceTexture

It does not create a Surface.
It does not configure a Surface.
It does not create or own a window.
It does not expose SurfaceTexture or wgpu objects publicly.

If frame pipeline execution fails after surface acquisition, the frame is not
presented. The acquired SurfaceTexture is dropped without present, and the
resource state follows the private frame pipeline failure semantics.

## Phase 24 Private Apple Resource Construction

Phase 24 orchestrates private construction of the Apple resource chain.

The intended construction pipeline:

1. plans and validates the Metal / IOSurface path
2. allocates IOSurface
3. creates IOSurface-backed Metal texture
4. initializes it with a Metal clear
5. wraps it privately as wgpu::Texture
6. creates the private macOS GL write target

It does not render a frame.
It does not acquire or present a surface.
It does not expose any wgpu, GL, Metal, or IOSurface handles publicly.

Construction success would mean the private resource chain is ready for a
future private frame pipeline. It is still not a public SharedTexture API.

Phase 24 fixed the state model, readiness model, config, outcome, failure
semantics, and guardrails. Phase 25 resolves the ownership model described in
`docs/adr/0008-apple-resource-chain-ownership.md`.

## Phase 25 Owned Apple Resource Chain

Phase 25 resolves the Apple resource-chain ownership issue by making the GL
target own the private wgpu/Metal/IOSurface backing chain.

This removes the self-referential construction blocker without unsafe lifetime
extension.

The private construction pipeline can now return an owning
`AppleGlWriteTargetAllocation`. That target keeps the backing private
`wgpu::Texture`, Metal texture, and IOSurface alive for as long as the GL target
exists. Read leases borrow the owning GL target, and sampled binding packages
keep those leases alive.

This is still backend-private plumbing. It does not render a frame, acquire or
present a surface, or expose any wgpu, GL, Metal, or IOSurface handles publicly.

## Phase 26 Experimental macOS Apple Public Facade

Phase 26 exposes a narrow experimental macOS-only facade over the private Apple
path.

The public type owns the private Apple GL target and an AccessTracker. It
constructs the private resource chain through the Phase 24/25 construction
pipeline and presents frames through the Phase 23 private surface frame helper.

It does not expose IOSurface, MTLTexture, GL object ids, wgpu textures, texture
views, bind groups, or render pipelines. The caller still owns and configures
the wgpu Surface, owns the Queue, and binds the intended GL source to
GL_READ_FRAMEBUFFER before calling the frame method.

This is not the final cross-platform SharedTextureBuilder API.
