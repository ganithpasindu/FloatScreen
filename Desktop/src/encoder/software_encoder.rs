use crate::encoder::color::{ColorSpace, Nv12Frame};
use crate::encoder::{align_up_16, FrameEncoder};
use anyhow::{Context, Result};
use openh264::encoder::{Encoder as OpenH264Encoder, EncoderConfig as SwEncoderConfig};
use openh264::formats::YUVSource;
use openh264::OpenH264API;
use std::any::Any;
use yuvutils_rs::{
    bgra_to_yuv420, BufferStoreMut, YuvConversionMode, YuvPlanarImageMut, YuvRange,
    YuvStandardMatrix,
};

struct I420Source {
    y: Vec<u8>,
    u: Vec<u8>,
    v: Vec<u8>,
    width: usize,
    height: usize,
}

impl YUVSource for I420Source {
    fn dimensions(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.width, (self.width + 1) / 2, (self.width + 1) / 2)
    }

    fn y(&self) -> &[u8] {
        &self.y
    }

    fn u(&self) -> &[u8] {
        &self.u
    }

    fn v(&self) -> &[u8] {
        &self.v
    }
}

pub struct OpenH264SoftwareEncoder {
    encoder: OpenH264Encoder,
    width: u32,
    height: u32,
    color_space: ColorSpace,
}

impl OpenH264SoftwareEncoder {
    pub fn new(
        width: u32,
        height: u32,
        _fps: u32,
        bitrate_bps: u32,
        color_space: ColorSpace,
    ) -> Result<Self> {
        let w = align_up_16(width.max(16));
        let h = align_up_16(height.max(16));
        let api = OpenH264API::from_source();
        let cfg = SwEncoderConfig::new().set_bitrate_bps(bitrate_bps.max(250_000));
        let encoder = OpenH264Encoder::with_api_config(api, cfg)
            .context("OpenH264 encoder initialization failed")?;
        Ok(Self {
            encoder,
            width: w,
            height: h,
            color_space,
        })
    }

    pub fn encode_bgra(
        &mut self,
        bgra: &[u8],
        src_row_pitch: usize,
        src_width: u32,
        src_height: u32,
        force_idr: bool,
    ) -> Result<Vec<u8>> {
        if force_idr {
            self.encoder.force_intra_frame();
        }

        let dst_w = self.width as usize;
        let dst_h = self.height as usize;
        let copy_w = (src_width as usize).min(dst_w);
        let copy_h = (src_height as usize).min(dst_h);

        let y_stride = dst_w;
        let uv_stride = (dst_w + 1) / 2;
        let uv_h = (dst_h + 1) / 2;

        let y_pad = if self.color_space.is_full_range() { 0 } else { 16 };
        let mut y = vec![y_pad; y_stride * dst_h];
        let mut u = vec![128u8; uv_stride * uv_h];
        let mut v = vec![128u8; uv_stride * uv_h];

        if copy_w > 0 && copy_h > 0 && src_row_pitch >= copy_w * 4 {
            let required_src =
                src_row_pitch.saturating_mul(copy_h.saturating_sub(1)) + copy_w * 4;
            if bgra.len() >= required_src {
                let mut src_y = vec![y_pad; copy_w * copy_h];
                let src_uv_stride = (copy_w + 1) / 2;
                let src_uv_h = (copy_h + 1) / 2;
                let mut src_u = vec![128u8; src_uv_stride * src_uv_h];
                let mut src_v = vec![128u8; src_uv_stride * src_uv_h];

                let mut planar = YuvPlanarImageMut {
                    y_plane: BufferStoreMut::Borrowed(&mut src_y),
                    y_stride: copy_w as u32,
                    u_plane: BufferStoreMut::Borrowed(&mut src_u),
                    u_stride: src_uv_stride as u32,
                    v_plane: BufferStoreMut::Borrowed(&mut src_v),
                    v_stride: src_uv_stride as u32,
                    width: copy_w as u32,
                    height: copy_h as u32,
                };

                let range = if self.color_space.is_full_range() {
                    YuvRange::Full
                } else {
                    YuvRange::Limited
                };
                let matrix = if self.color_space.is_bt709() {
                    YuvStandardMatrix::Bt709
                } else {
                    YuvStandardMatrix::Bt601
                };

                let _ = bgra_to_yuv420(
                    &mut planar,
                    bgra,
                    src_row_pitch as u32,
                    range,
                    matrix,
                    YuvConversionMode::Balanced,
                );

                for row in 0..copy_h {
                    let s = row * copy_w;
                    let d = row * y_stride;
                    y[d..d + copy_w].copy_from_slice(&src_y[s..s + copy_w]);
                }

                let copy_uv_h = (copy_h + 1) / 2;
                for row in 0..copy_uv_h {
                    let s = row * src_uv_stride;
                    let d = row * uv_stride;
                    u[d..d + src_uv_stride].copy_from_slice(&src_u[s..s + src_uv_stride]);
                    v[d..d + src_uv_stride].copy_from_slice(&src_v[s..s + src_uv_stride]);
                }
            }
        }

        let src = I420Source {
            y,
            u,
            v,
            width: dst_w,
            height: dst_h,
        };
        let bitstream = self
            .encoder
            .encode(&src)
            .context("OpenH264 encode failed")?;
        Ok(bitstream.to_vec())
    }
}

impl FrameEncoder for OpenH264SoftwareEncoder {
    fn encode(&mut self, frame: &Nv12Frame, force_idr: bool) -> Result<Vec<u8>> {
        if force_idr {
            self.encoder.force_intra_frame();
        }

        let y_src = &frame.data;
        let frame_w = frame.width as usize;
        let frame_h = frame.height as usize;
        let y_stride = frame.y_stride.max(1);
        let uv_stride = frame.uv_stride.max(1);

        let dst_w = self.width as usize;
        let dst_h = self.height as usize;
        let src_h = frame_h.min(dst_h);
        let uv_offset = y_stride.saturating_mul(frame_h);

        let dst_y_stride = dst_w;
        let dst_uv_stride = (dst_w + 1) / 2;
        let uv_h = (dst_h + 1) / 2;

        let y_pad = if self.color_space.is_full_range() { 0 } else { 16 };
        let mut y = vec![y_pad; dst_y_stride * dst_h];
        let mut u = vec![128u8; dst_uv_stride * uv_h];
        let mut v = vec![128u8; dst_uv_stride * uv_h];

        let copy_y_w = frame_w.min(dst_y_stride).min(y_stride);
        for row in 0..src_h {
            let src_start = row * y_stride;
            let dst_start = row * dst_y_stride;
            if src_start + copy_y_w <= y_src.len() {
                y[dst_start..dst_start + copy_y_w]
                    .copy_from_slice(&y_src[src_start..src_start + copy_y_w]);
            }
        }

        let uv_rows = ((src_h + 1) / 2).min(uv_h);
        let uv_cols = ((frame_w + 1) / 2).min(dst_uv_stride);
        for row in 0..uv_rows {
            let src_start = uv_offset.saturating_add(row * uv_stride);
            let dst_start = row * dst_uv_stride;
            for col in 0..uv_cols {
                let idx = src_start + col * 2;
                if idx + 1 < y_src.len() && (col * 2 + 1) < uv_stride {
                    u[dst_start + col] = y_src[idx];
                    v[dst_start + col] = y_src[idx + 1];
                }
            }
        }

        let src = I420Source {
            y,
            u,
            v,
            width: dst_w,
            height: dst_h,
        };
        let bitstream = self
            .encoder
            .encode(&src)
            .context("OpenH264 encode failed")?;
        Ok(bitstream.to_vec())
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}
