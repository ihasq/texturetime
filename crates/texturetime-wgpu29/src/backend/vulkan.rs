//! Private Vulkan / external-memory-fd construction boundary.

use texturetime_core::{BackendKind, InteropPath, PlatformKind, TextureTimeError};

use super::{BackendDriver, NativeConstructionPlan};

const UNSUPPORTED_PLATFORM_REASON: &str =
    "Vulkan external-memory-fd construction is planned only for target_os = \"linux\" or target_os = \"android\"";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PlannedVulkanExternalMemoryFd;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct VulkanDriver {
    _planned: PlannedVulkanExternalMemoryFd,
}

pub(crate) const fn driver() -> VulkanDriver {
    VulkanDriver {
        _planned: PlannedVulkanExternalMemoryFd,
    }
}

fn platform_is_planned(platform: PlatformKind) -> bool {
    matches!(platform, PlatformKind::Linux | PlatformKind::Android)
}

impl BackendDriver for VulkanDriver {
    fn backend_kind(&self) -> BackendKind {
        BackendKind::Vulkan
    }

    fn interop_path(&self) -> InteropPath {
        InteropPath::VulkanExternalMemoryFd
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
    fn platform_filter_matches_vulkan_target_cfg_plan() {
        assert!(platform_is_planned(PlatformKind::Linux));
        assert!(platform_is_planned(PlatformKind::Android));
        assert!(!platform_is_planned(PlatformKind::Windows));
        assert!(!platform_is_planned(PlatformKind::MacOS));
        assert!(!platform_is_planned(PlatformKind::IOS));
    }

    #[test]
    fn marker_is_only_a_planned_path_token() {
        assert_eq!(PlannedVulkanExternalMemoryFd, PlannedVulkanExternalMemoryFd);
    }
}
