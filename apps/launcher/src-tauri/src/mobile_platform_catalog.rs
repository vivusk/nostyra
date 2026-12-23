//! Desktop tests exercise the Android mapping.
#[cfg(target_os = "android")]
pub use system_catalog::android_core as mobile_core;
#[cfg(any(target_os = "android", all(not(mobile), test)))]
pub use system_catalog::ANDROID_SYSTEMS as MOBILE_SYSTEMS;
#[cfg(not(target_os = "ios"))]
pub use system_catalog::{android_core_id as mobile_core_id, plays_on_android as plays_on_mobile};
#[cfg(target_os = "ios")]
pub use system_catalog::{
    ios_core as mobile_core, ios_core_id as mobile_core_id, plays_on_ios as plays_on_mobile,
    IOS_SYSTEMS as MOBILE_SYSTEMS,
};
