//! Private DX12 / D3D11-D3D12 shared-handle construction boundary.

use texturetime_core::{BackendKind, InteropPath, PlatformKind, TextureTimeError};

use super::{BackendDriver, NativeConstructionPlan};

const UNSUPPORTED_PLATFORM_REASON: &str =
    "DX12 shared-handle construction is planned only for target_os = \"windows\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedDx12D3D11SharedHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dx12Driver {
    _planned: PlannedDx12D3D11SharedHandle,
}

pub(crate) const fn driver() -> Dx12Driver {
    Dx12Driver {
        _planned: PlannedDx12D3D11SharedHandle,
    }
}

fn platform_is_planned(platform: PlatformKind) -> bool {
    matches!(platform, PlatformKind::Windows)
}

impl BackendDriver for Dx12Driver {
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Dx12
    }

    fn interop_path(&self) -> InteropPath {
        InteropPath::Dx12D3D11SharedHandle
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

        Ok(super::native_plan_from_validated(self, plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_filter_matches_dx12_target_cfg_plan() {
        assert!(platform_is_planned(PlatformKind::Windows));
        assert!(!platform_is_planned(PlatformKind::Linux));
        assert!(!platform_is_planned(PlatformKind::Android));
        assert!(!platform_is_planned(PlatformKind::MacOS));
        assert!(!platform_is_planned(PlatformKind::IOS));
    }

    #[test]
    fn marker_is_only_a_planned_path_token() {
        assert_eq!(PlannedDx12D3D11SharedHandle, PlannedDx12D3D11SharedHandle);
    }
}
