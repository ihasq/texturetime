# ADR 0008: Apple Resource Chain Ownership

## Status

Accepted in Phase 25.

## Context

Phase 24 found that the previous Apple GL target model could not safely return a
single constructed private resource chain. The old graph was:

- `AppleIoSurfaceAllocation` owned the retained IOSurface.
- `AppleMetalTextureAllocation` owned the Metal texture and IOSurface allocation.
- `AppleWgpuTextureAllocation` owned the private `wgpu::Texture` wrapper and Metal allocation.
- `AppleGlWriteTargetAllocation<'a, 'gl>` borrowed `AppleWgpuTextureAllocation` and borrowed `GleamGlContext<'gl>`.

An aggregate that owned `AppleWgpuTextureAllocation` and also contained an
`AppleGlWriteTargetAllocation` borrowing that same field would have been
self-referential.

## Decision

Phase 25 adopts an owning GL target model.

Resource ownership chain:

```text
AppleGlWriteTargetAllocation
  owns AppleWgpuTextureAllocation
    owns wgpu::Texture
    owns AppleMetalTextureAllocation
      owns MTLTexture
      owns AppleIoSurfaceAllocation
        owns IOSurface
```

Important ownership rules:

- GL target no longer borrows `AppleWgpuTextureAllocation`.
- GL target owns the backing wgpu/Metal/IOSurface chain by value.
- Read leases borrow the owning GL target.
- Binding packages borrow read leases.
- Frame orchestration borrows the owning GL target mutably.
- No self-referential struct is required.
- No unsafe lifetime extension is required.

## Drop Order

`AppleGlWriteTargetAllocation` owns the GL object names and the backing resource
chain. During `Drop`, it deletes the GL framebuffer and texture first while the
backing IOSurface/Metal/wgpu chain is still alive. After the `Drop` body
returns, normal Rust field drop order releases the private `wgpu::Texture`,
Metal texture, and IOSurface owners.

The `GleamGlContext` borrow remains part of the target lifetime. It represents
the current-context contract required for GL object deletion.

## Safety Constraints

The accepted model must not use unsafe lifetime extension:

- no `std::mem::transmute`
- no `Box::leak`
- no `static mut`
- no static borrowed owner cache
- no `OnceCell<&'static ...>` owner cache
- no `Pin` workaround that hides a self-reference without a sound ownership proof
- no raw pointer owner/borrower back-reference

The design keeps raw IOSurface, Metal, GL, and wgpu handles private.

## Public API

This ADR does not make `SharedTexture` public or implemented.

The public facade still exposes no IOSurface, Metal, GL, wgpu texture, texture
view, surface, or queue handles.
