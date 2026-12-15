//! Placeholder backend for platforms Rec does not record on yet.
//!
//! Rec releases macOS first, then Windows (Windows Graphics Capture + Media
//! Foundation), then Linux (PipeWire via the ScreenCast portal). Until then the
//! rest of the app builds and runs here, and recording reports
//! [`CaptureError::Unsupported`].

use crate::{
    CaptureError, Device, DisplayInfo, Permission, RecordRequest, RecordingSummary, Result,
};

pub fn permission_status() -> Permission {
    Permission::NotRequired
}

pub fn request_permission() -> bool {
    true
}

pub fn displays() -> Vec<DisplayInfo> {
    Vec::new()
}

pub fn device_permission(_device: Device) -> Permission {
    Permission::NotRequired
}

pub fn request_device_access(_device: Device) -> Result<()> {
    Ok(())
}

pub struct Recording;

impl Recording {
    pub fn start(_request: RecordRequest) -> Result<Recording> {
        Err(CaptureError::Unsupported)
    }

    pub fn set_microphone(&mut self, _on: bool) -> Result<()> {
        Err(CaptureError::Unsupported)
    }

    pub fn microphone_on(&self) -> bool {
        false
    }

    pub fn stop(self) -> Result<RecordingSummary> {
        Err(CaptureError::Unsupported)
    }

    pub fn cancel(self) {}
}
