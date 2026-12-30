use crate::encoder::color::{ColorSpace, Nv12Frame};
use crate::encoder::gpu_encoder::MfEncoderCore;
use crate::encoder::FrameEncoder;
use anyhow::Result;
use std::any::Any;

pub struct IntelHardwareEncoder {
    inner: MfEncoderCore,
}

impl IntelHardwareEncoder {
    pub fn new(
        width: u32,
        height: u32,
        fps: u32,
        bitrate_bps: u32,
        color_space: ColorSpace,
    ) -> Result<Self> {
        let inner = MfEncoderCore::new_filtered(width, height, fps, bitrate_bps, color_space, |name| {
            let lower = name.to_lowercase();
            lower.contains("intel") || lower.contains("quicksync") || lower.contains("qsv")
        })?;
        Ok(Self { inner })
    }
}

impl FrameEncoder for IntelHardwareEncoder {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>> {
        self.inner.encode(frame, force_idr)
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
