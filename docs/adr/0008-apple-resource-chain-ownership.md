# ADR 0008: Apple Resource Chain Ownership

## Status

Deferred for Phase 24.

## Context

Current resource ownership graph:

- `AppleIoSurfaceAllocation` owns the retained IOSurface.
- `AppleMetalTextureAllocation` owns the Metal texture and IOSurface allocation.
- `AppleWgpuTextureAllocation` owns the private `wgpu::Texture` wrapper and Metal allocation.
- `AppleGlWriteTargetAllocation<'a, 'gl>` borrows `AppleWgpuTextureAllocation` and borrows `GleamGlContext<'gl>`.

This graph is safe while callers create the wgpu allocation first and then create a GL target that borrows it.

## Decision

Phase 24 does not return a single owned aggregate containing both `AppleWgpuTextureAllocation` and an `AppleGlWriteTargetAllocation` that borrows it.

That shape would be self-referential:

```rust
struct Bad {
    wgpu: AppleWgpuTextureAllocation,
    gl: AppleGlWriteTargetAllocation<'_>,
}
```

Returning that safely would require redesigning ownership so the GL target does not borrow a field inside the same owner, or making construction a staged API where the caller owns the wgpu allocation before borrowing it for GL target creation.

Phase 24 therefore fixes the backend-neutral construction state model, readiness model, config, outcome, failure semantics, and documentation, but the all-in-one returned resource chain is ADR-deferred.

## Proposed Non-Self-Referential Model

A later phase should choose one of these designs:

- Keep construction staged: return `AppleWgpuTextureAllocation`, then create `AppleGlWriteTargetAllocation<'_, 'gl>` from a caller-owned borrow.
- Change `AppleGlWriteTargetAllocation` to own the wgpu allocation and store the GL objects beside it, removing the internal borrow.
- Introduce a dedicated owner with explicit drop order and no self-borrowing fields.

The later design must keep raw IOSurface, Metal, GL, and wgpu handles private.

## Safety Constraints

Phase 24 must not use unsafe lifetime extension to force the aggregate:

- no `std::mem::transmute`
- no `Box::leak`
- no `static mut`
- no static borrowed owner cache
- no `Pin` workaround that hides a self-reference without a sound ownership proof

## Public API

This ADR does not make `SharedTexture` public or implemented.

The public facade still exposes no IOSurface, Metal, GL, wgpu texture, texture view, surface, or queue handles.
