//! [`crate::CloudStorageProvider`] implementations: the user-visible Local folder
//! provider, Google Drive and, for tests, the in-memory fake.

#[cfg(any(test, feature = "test-support"))]
pub mod fake_cloud_provider;
#[cfg(any(test, feature = "test-support"))]
mod fake_cloud_provider_ops;
#[cfg(not(target_arch = "wasm32"))]
pub mod google_drive_account;
#[cfg(not(target_arch = "wasm32"))]
mod google_drive_downloads;
#[cfg(not(target_arch = "wasm32"))]
mod google_drive_errors;
#[cfg(not(target_arch = "wasm32"))]
mod google_drive_path_ids;
#[cfg(not(target_arch = "wasm32"))]
pub mod google_drive_provider;
#[cfg(not(target_arch = "wasm32"))]
mod google_drive_requests;
#[cfg(not(target_arch = "wasm32"))]
mod google_drive_resumable_upload;
#[cfg(not(target_arch = "wasm32"))]
mod google_drive_uploads;
pub mod local_folder_provider;

#[cfg(test)]
mod google_drive_error_tests;
#[cfg(test)]
mod google_drive_executor_tests;
#[cfg(test)]
mod google_drive_fake_server;
#[cfg(test)]
mod google_drive_fake_server_store;
#[cfg(test)]
mod google_drive_live_test;
#[cfg(test)]
mod google_drive_provider_tests;
#[cfg(test)]
mod google_drive_test_support;
#[cfg(test)]
mod google_drive_transfer_tests;
#[cfg(test)]
mod google_drive_upload_tests;

#[cfg(not(target_arch = "wasm32"))]
pub mod document_folder_provider;
#[cfg(not(target_arch = "wasm32"))]
mod document_folder_scratch;
#[cfg(not(target_arch = "wasm32"))]
mod document_folder_write_intent;
#[cfg(not(target_arch = "wasm32"))]
pub mod document_tree;
#[cfg(any(test, feature = "test-support"))]
pub mod fs_document_tree;
#[cfg(not(target_arch = "wasm32"))]
pub mod timed_provider;
