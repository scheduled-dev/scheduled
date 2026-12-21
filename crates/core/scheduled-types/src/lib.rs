//! Values shared across Scheduled runtimes.

use std::num::NonZeroU64;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct WorkspaceId(pub NonZeroU64);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct PrincipalId(pub NonZeroU64);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct DeviceId(pub NonZeroU64);

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Epoch(pub NonZeroU64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Authority {
    pub workspace: WorkspaceId,
    pub principal: PrincipalId,
    pub device: DeviceId,
    pub membership_epoch: Epoch,
    pub device_epoch: Epoch,
}
