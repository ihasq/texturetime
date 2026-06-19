//! Private Metal / IOSurface construction boundary.

use texturetime_core::{BackendKind, InteropPath, PlatformKind, TextureTimeError};

use super::{BackendDriver, NativeConstructionPlan};

const UNSUPPORTED_PLATFORM_REASON: &str =
    "Metal IOSurface construction is planned only for target_os = \"macos\" or target_os = \"ios\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedMetalIoSurface;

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

        Ok(super::native_plan_from_validated(self, plan))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
