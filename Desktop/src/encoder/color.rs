#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorSpace {
    Bt601Limited,
    Bt709Limited,
    Bt601Full,
    Bt709Full,
}

impl ColorSpace {
    pub fn is_full_range(self) -> bool {
        matches!(self, Self::Bt601Full | Self::Bt709Full)
    }

    pub fn is_bt709(self) -> bool {
        matches!(self, Self::Bt709Limited | Self::Bt709Full)
    }
}

#[derive(Clone, Debug)]
pub struct Nv12Frame {
    pub width: u32,
    pub height: u32,
    pub y_stride: usize,
    pub uv_stride: usize,
    pub data: Vec<u8>,
}

pub fn bgra_to_nv12(
    bgra: &[u8],
    src_row_pitch: usize,
    width: u32,
    height: u32,
    space: ColorSpace,
) -> Nv12Frame {
    let w = width as usize;
    let h = height as usize;
    let y_stride = w;
    let uv_stride = if w % 2 == 0 { w } else { w + 1 };
    let uv_height = h / 2;
    let y_size = y_stride * h;
    let mut data = vec![0u8; y_size + uv_stride * uv_height];

    if w == 0 || h == 0 || src_row_pitch < w * 4 {
        return Nv12Frame { width, height, y_stride, uv_stride, data };
    }

    let required_src = src_row_pitch.saturating_mul(h.saturating_sub(1)) + w * 4;
    if bgra.len() < required_src {
        return Nv12Frame { width, height, y_stride, uv_stride, data };
    }

    let (kr, kb) = if space.is_bt709() { (0.2126_f32, 0.0722_f32) } else { (0.299_f32, 0.114_f32) };
    let kg = 1.0_f32 - kr - kb;
    let u_scale = 0.436_f32 / (1.0_f32 - kb);
    let v_scale = 0.615_f32 / (1.0_f32 - kr);
    let full_range = space.is_full_range();

    for y in 0..h {
        let row = &bgra[y * src_row_pitch..];
        let y_row = &mut data[y * y_stride..(y + 1) * y_stride];
        for x in 0..w {
            let b = row[x * 4] as f32 / 255.0;
            let g = row[x * 4 + 1] as f32 / 255.0;
            let r = row[x * 4 + 2] as f32 / 255.0;
            let y_luma = kr * r + kg * g + kb * b;
            let y_val = if full_range {
                (y_luma * 255.0).clamp(0.0, 255.0)
            } else {
                (y_luma * 219.0 + 16.0).clamp(16.0, 235.0)
            };
            y_row[x] = y_val as u8;
        }
    }

    for y in (0..h.saturating_sub(1)).step_by(2) {
        let row0 = &bgra[y * src_row_pitch..];
        let row1 = &bgra[(y + 1) * src_row_pitch..];
        let uv_row = &mut data[y_size + (y / 2) * uv_stride..y_size + (y / 2 + 1) * uv_stride];
        for x in (0..w.saturating_sub(1)).step_by(2) {
            let mut r_sum = 0.0_f32;
            let mut g_sum = 0.0_f32;
            let mut b_sum = 0.0_f32;
            for row in [row0, row1] {
                for px in [x, x + 1] {
                    b_sum += row[px * 4] as f32 / 255.0;
                    g_sum += row[px * 4 + 1] as f32 / 255.0;
                    r_sum += row[px * 4 + 2] as f32 / 255.0;
                }
            }
            let r = r_sum * 0.25;
            let g = g_sum * 0.25;
            let b = b_sum * 0.25;
            let y_luma = kr * r + kg * g + kb * b;
            let (u, v) = if full_range {
                (
                    (((b - y_luma) * u_scale) * 127.5 + 128.0).clamp(0.0, 255.0),
                    (((r - y_luma) * v_scale) * 127.5 + 128.0).clamp(0.0, 255.0),
                )
            } else {
                (
                    (((b - y_luma) * u_scale) * 112.0 + 128.0).clamp(16.0, 240.0),
                    (((r - y_luma) * v_scale) * 112.0 + 128.0).clamp(16.0, 240.0),
                )
            };
            uv_row[x] = u as u8;
            if x + 1 < uv_row.len() {
                uv_row[x + 1] = v as u8;
            }
        }
    }

    Nv12Frame { width, height, y_stride, uv_stride, data }
}
